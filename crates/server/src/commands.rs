//! Workbook commands as a `zero-command` registry — the platform's moat.
//!
//! Every action goes through a registered, named command run against a headless
//! GridCraft engine [`Session`]. The same registry is drivable by HTTP today and
//! by a CLI or MCP/agent surface later, so all share one code path and one place
//! to gate writes. The HTTP layer (`routes/commands.rs`) loads the workbook,
//! authorizes, dispatches here, and persists the result.
//!
//! `engine.execute` bridges the engine's **entire** command catalog
//! (`Session::execute_headless`): rather than hand-wrapping each of GridCraft's
//! command modules, one command forwards a `{ command, params }` call to the
//! engine. `engine.commands` lists that catalog. `workbook.inspect`,
//! `workbook.html` and `workbook.pdf` are convenience **reads** over the same
//! session.

use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;
use gridcraft_engine::core::CellRef;
use gridcraft_engine::model::{CellStore, Sheet, Workbook};
use gridcraft_engine::{DocState, Session, Trust, UiRequest};
use serde_json::{Value, json};
use zero_command::{Command, CommandError, CommandMeta, Registry, Risk};

use crate::format;
use crate::live::{ChangedRegion, SheetRegion};

/// What a workbook command runs against: a headless engine session holding one
/// workbook, for one request.
pub struct WorkbookCtx {
    session: Mutex<Session>,
    /// The file format this workbook is stored as (`xlsx`, `csv`, …). Write-behind
    /// serialises back to it; see [`crate::format`].
    format: String,
}

impl WorkbookCtx {
    /// A session with a fresh blank workbook, stored as `format`.
    pub fn new_blank(format: &str) -> Self {
        let mut session = Session::new();
        session.new_workbook();
        Self {
            session: Mutex::new(session),
            format: format::normalize(format),
        }
    }

    /// A session wrapping an existing workbook (parsed from storage), stored as
    /// `format`. Opened as [`Trust::FromFile`] — it came from bytes, so scripts in
    /// it are not auto-trusted.
    pub fn open(format: &str, wb: Workbook, title: &str) -> Self {
        let mut session = Session::new();
        session.add_document(DocState::from_saved(
            wb,
            None,
            title.to_string(),
            Trust::FromFile,
        ));
        Self {
            session: Mutex::new(session),
            format: format::normalize(format),
        }
    }

    fn lock(&self) -> Result<MutexGuard<'_, Session>, CommandError> {
        self.session
            .lock()
            .map_err(|_| CommandError::Failed("session lock poisoned".into()))
    }

    /// Run one engine command and report an **honest** outcome: whether the engine
    /// accepted it (`ok`), whether the workbook actually changed (`changed`), and
    /// any UI the desktop app would have shown (`ui`, dropped here as we are
    /// headless). A command that only opened a dialog, toggled front-end-only view
    /// state, or errored therefore never looks like a successful edit — the ribbon
    /// and the persistence layer both key off `changed`, never off a bare `Ok`.
    ///
    /// An engine-level error (a disabled command, a bad parameter, a context the
    /// command needs — "select a cell in a table") is returned *in* the outcome
    /// (`ok: false` + `message`), not as a transport error, so the caller can show
    /// the engine's own guidance. Protocol misuse (an unknown/empty command, or a
    /// `file.*`/`ui.*`/`app.*` command) is still a hard [`CommandError`].
    pub fn run_engine(&self, command: &str, params: Value) -> Result<EngineOutcome, CommandError> {
        let mut session = self.lock()?;
        // Keep the pre-command workbook `Arc` so a cell-level change region can be
        // diffed out of it afterwards. The engine is copy-on-write, so this is a
        // cheap `Arc` clone that pins the old state while the command builds the new.
        let before_wb = session.active().map(|d| d.wb.clone());
        let r = session.execute(command, params);
        let ui: Vec<String> = session
            .take_ui_requests()
            .into_iter()
            .map(|q| match q {
                UiRequest::Dialog(name, _) => format!("dialog:{name}"),
                UiRequest::Message(_) => "message".into(),
                UiRequest::EditCell(_) => "editCell".into(),
                UiRequest::InsertName(_) => "insertName".into(),
                UiRequest::OpenUrl(_) => "openUrl".into(),
            })
            .collect();
        let after_wb = session.active().map(|d| d.wb.clone());
        // The guard `Session::execute_headless` applies: a command that succeeded
        // only by queuing a file open/save dialog (no path/bytes supplied) did
        // nothing here — surface it as bad params, not a silent success.
        if r.is_ok() && ui.iter().any(|u| u == "dialog:open" || u == "dialog:saveAs") {
            return Err(CommandError::BadParams(format!(
                "`{command}` needs an explicit path/bytes here (it would otherwise open a file dialog)"
            )));
        }
        // Copy-on-write: a mutating command swaps in a new workbook `Arc`, so a
        // changed pointer is the authoritative "the workbook changed" signal (the
        // same test the engine uses internally).
        let changed = matches!((&before_wb, &after_wb), (Some(b), Some(a)) if !Arc::ptr_eq(b, a));
        // The precise changed region, for watchers to re-read only affected cells;
        // `None` whenever it can't be pinned to cells (structural / non-cell edit).
        let region = match (changed, &before_wb, &after_wb) {
            (true, Some(b), Some(a)) => workbook_diff(b, a),
            _ => None,
        };
        Ok(match r {
            Ok(result) => EngineOutcome {
                result,
                ok: true,
                changed,
                region,
                ui,
                message: None,
            },
            Err(e) => EngineOutcome {
                result: Value::Null,
                ok: false,
                changed: false,
                region: None,
                ui,
                message: Some(e.to_string()),
            },
        })
    }

    /// The active workbook (a cheap `Arc` clone).
    pub fn workbook(&self) -> Result<Arc<Workbook>, CommandError> {
        let session = self.lock()?;
        session
            .active()
            .map(|d| d.wb.clone())
            .ok_or_else(|| CommandError::Failed("no workbook open".into()))
    }

    /// Serialise the current workbook to its stored format's bytes, so it can be
    /// persisted after a write (write-behind). Dispatches on [`WorkbookCtx::format`].
    pub fn serialize(&self) -> Result<Vec<u8>, CommandError> {
        let wb = self.workbook()?;
        format::write(&self.format, &wb).map_err(CommandError::Failed)
    }

    /// Number of sheets in the active workbook — the size signal stored alongside
    /// the bytes (see [`crate::store::WorkbookBody`]).
    pub fn sheet_count(&self) -> i32 {
        self.workbook().map(|wb| wb.sheets.len() as i32).unwrap_or(0)
    }
}

/// The honest result of running one engine command (see [`WorkbookCtx::run_engine`]).
pub struct EngineOutcome {
    /// The engine command's own JSON result (`Null` when it errored).
    pub result: Value,
    /// The engine accepted and ran the command without error.
    pub ok: bool,
    /// The workbook actually changed (so it is worth persisting + a new version).
    pub changed: bool,
    /// The cells this write changed, when they can be pinned precisely (a plain
    /// cell edit); `None` for a structural or non-cell change (watchers re-read
    /// their whole viewport then). Rides the broadcast so watchers re-read narrowly.
    pub region: Option<ChangedRegion>,
    /// UI the desktop app would have shown (e.g. `dialog:formatCells`), dropped
    /// here. A non-empty `ui` with `changed == false` means "needs the full app".
    pub ui: Vec<String>,
    /// The engine's own error/guidance text when `ok == false`.
    pub message: Option<String>,
}

impl EngineOutcome {
    /// As the JSON a client (SPA, agent) receives from `engine.execute`.
    fn to_json(&self, command: &str) -> Value {
        json!({
            "command": command,
            "ok": self.ok,
            "changed": self.changed,
            "region": self.region,
            "ui": self.ui,
            "result": self.result,
            "message": self.message,
        })
    }
}

/// The region a write changed: per-sheet bounding ranges of the changed cells, for
/// watchers to re-read only those cells instead of their whole viewport. Returns
/// `None` — meaning "re-read the viewport" — whenever the change can't be pinned to
/// cell rectangles: a sheet was added, removed or reordered, or a changed sheet
/// differs in non-cell state (merges, column widths, comments, charts, …). The
/// `None` fallback is deliberate: a watcher is never told a cell is unchanged when
/// its rendering actually moved.
fn workbook_diff(before: &Workbook, after: &Workbook) -> Option<ChangedRegion> {
    if before.sheets.len() != after.sheets.len() {
        return None; // a sheet was added or removed
    }
    let mut sheets = Vec::new();
    for (i, (b, a)) in before.sheets.iter().zip(after.sheets.iter()).enumerate() {
        if Arc::ptr_eq(b, a) {
            continue; // same `Arc` — this sheet is untouched
        }
        if b.uid.get() != a.uid.get() {
            return None; // sheets reordered/replaced — indices no longer line up
        }
        if !only_cells_differ(b, a) {
            return None; // non-cell state changed — re-read the viewport to be safe
        }
        let ranges = cluster_a1(&a.cells.diff(&b.cells));
        if !ranges.is_empty() {
            sheets.push(SheetRegion { sheet: i, ranges });
        }
    }
    // Changed overall, but nothing landed as a cell rectangle (e.g. only `Arc`
    // identity moved): fall back to a viewport re-read rather than claim "nothing".
    (!sheets.is_empty()).then_some(ChangedRegion { sheets })
}

/// True when two versions of a sheet differ *only* in their cells, so the cell diff
/// is a complete account of what changed. Compares every other field by clearing
/// the cells on clones of both: cheap, since the non-cell state is small and the
/// cell bands are `Arc`s the clone shares (and then drops). Any new `Sheet` field
/// is covered automatically — the derived `PartialEq` compares it.
fn only_cells_differ(before: &Sheet, after: &Sheet) -> bool {
    let mut b = before.clone();
    let mut a = after.clone();
    b.cells = CellStore::new();
    a.cells = CellStore::new();
    a == b
}

/// At most this many rectangles per sheet in a region. Beyond it the tightest pairs
/// are merged (a safe superset) so the payload and the watcher's re-read count stay
/// bounded no matter how many disjoint clusters an edit touches.
const MAX_RECTS_PER_SHEET: usize = 8;
/// Above this many seed runs the edit is too fragmented to cluster cheaply (greedy
/// merge is O(runs³)), so a single bounding box is emitted — the pre-refinement
/// behaviour, still a safe superset.
const MAX_SEED_RUNS: usize = 64;

/// A 0-based inclusive cell rectangle, the internal unit of region clustering.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct Rect {
    r0: u32,
    r1: u32,
    c0: u32,
    c1: u32,
}

impl Rect {
    fn cell(c: &CellRef) -> Self {
        Rect { r0: c.row, r1: c.row, c0: c.col, c1: c.col }
    }
    fn area(&self) -> u64 {
        u64::from(self.r1 - self.r0 + 1) * u64::from(self.c1 - self.c0 + 1)
    }
    fn union(&self, o: &Rect) -> Rect {
        Rect {
            r0: self.r0.min(o.r0),
            r1: self.r1.max(o.r1),
            c0: self.c0.min(o.c0),
            c1: self.c1.max(o.c1),
        }
    }
    /// `"B5"` for a single cell, else `"B5:C9"`.
    fn a1(&self) -> String {
        let top_left = CellRef::new(self.r0, self.c0).a1();
        if self.r0 == self.r1 && self.c0 == self.c1 {
            top_left
        } else {
            format!("{top_left}:{}", CellRef::new(self.r1, self.c1).a1())
        }
    }
}

/// The changed cells of one sheet as a small set of tight A1 rectangles whose union
/// covers them all (empty input → no rectangles). Disjoint edits stay separate
/// rectangles instead of one bounding box bridging them; a superset is always safe,
/// so this never under-reports. See [`vertical_runs`] / [`greedy_merge`].
fn cluster_a1(cells: &[CellRef]) -> Vec<String> {
    if cells.is_empty() {
        return Vec::new();
    }
    let runs = vertical_runs(cells);
    let rects = if runs.len() > MAX_SEED_RUNS {
        // Too fragmented to cluster cheaply: one bounding box (a safe superset).
        vec![runs.iter().fold(runs[0], |acc, r| acc.union(r))]
    } else {
        greedy_merge(runs, MAX_RECTS_PER_SHEET)
    };
    rects.iter().map(Rect::a1).collect()
}

/// Collapse changed cells into vertical runs — maximal same-column, consecutive-row
/// spans — as the seed rectangles for clustering (O(n log n)). A column-shaped edit
/// (a recalc down a formula column) collapses to one run; a contiguous block becomes
/// one run per column, which [`greedy_merge`] then stitches back for free.
fn vertical_runs(cells: &[CellRef]) -> Vec<Rect> {
    let mut sorted = cells.to_vec();
    sorted.sort_unstable_by(|a, b| a.col.cmp(&b.col).then(a.row.cmp(&b.row)));
    let mut runs: Vec<Rect> = Vec::new();
    for c in sorted {
        match runs.last_mut() {
            // Extend the current run down one row in the same column.
            Some(last) if last.c0 == c.col && c.row == last.r1 + 1 => last.r1 = c.row,
            // Defensive dedup: `diff` yields unique cells, but a repeat is a no-op.
            Some(last) if last.c0 == c.col && (last.r0..=last.r1).contains(&c.row) => {}
            _ => runs.push(Rect::cell(&c)),
        }
    }
    runs
}

/// Merge seed rectangles greedily — always the pair whose merged bounding box adds
/// the least empty area — until at most `max_rects` remain and the cheapest remaining
/// merge would waste space (bridge two genuinely separate clusters). Merging only
/// grows rectangles, so the result always covers every input cell. O(k³) in the seed
/// count `k`, which [`cluster_a1`] caps at [`MAX_SEED_RUNS`].
fn greedy_merge(mut rects: Vec<Rect>, max_rects: usize) -> Vec<Rect> {
    while rects.len() > 1 {
        // The pair with the least added area (merged area − the two areas; negative
        // when they overlap, zero when they abut — both strictly worth doing).
        let mut best: Option<(usize, usize, i64)> = None;
        for i in 0..rects.len() {
            for j in (i + 1)..rects.len() {
                let added = rects[i].union(&rects[j]).area() as i64
                    - rects[i].area() as i64
                    - rects[j].area() as i64;
                if best.is_none_or(|(_, _, b)| added < b) {
                    best = Some((i, j, added));
                }
            }
        }
        let (i, j, added) = best.expect("len >= 2 yields a pair");
        // Stop once within the cap and the cheapest merge would bridge a real gap.
        if rects.len() <= max_rects && added > 0 {
            break;
        }
        let merged = rects[i].union(&rects[j]);
        rects.swap_remove(j); // j > i, so index i is unaffected
        rects[i] = merged;
    }
    rects
}

/// Build the workbook-command registry.
pub fn registry() -> Registry<WorkbookCtx> {
    let mut r = Registry::new();
    r.register(Arc::new(EngineCommands));
    r.register(Arc::new(EngineExecute));
    r.register(Arc::new(WorkbookInspect));
    r.register(Arc::new(WorkbookRead));
    r.register(Arc::new(WorkbookCell));
    r.register(Arc::new(WorkbookSizes));
    r.register(Arc::new(WorkbookHtml));
    r.register(Arc::new(WorkbookPdf));
    r
}

/// Build a [`CommandMeta`] for this server's commands, filling the optional fields
/// (`description`, `param_schema`, `risk`, `scopes`) with neutral defaults.
fn cmd_meta(id: &str, summary: &str, params: &str, writes: bool) -> CommandMeta {
    CommandMeta {
        id: id.into(),
        summary: summary.into(),
        description: String::new(),
        params: params.into(),
        param_schema: Vec::new(),
        writes,
        risk: Risk::Safe,
        scopes: Vec::new(),
    }
}

/// `engine.commands` — list the GridCraft engine's full command catalog (id,
/// label, menu location, shortcut, params, and the engine's own live enabled
/// state). A React toolbar uses this for labels/shortcuts/enablement rather than
/// duplicating them. Shape mirrors the engine control-protocol's `engine.commands`.
struct EngineCommands;

#[async_trait]
impl Command<WorkbookCtx> for EngineCommands {
    fn meta(&self) -> CommandMeta {
        cmd_meta(
            "engine.commands",
            "List the GridCraft engine's command catalog (id, label, menu, shortcut, params, enabled).",
            "{}",
            false,
        )
    }

    async fn run(&self, ctx: &WorkbookCtx, _params: Value) -> Result<Value, CommandError> {
        let session = ctx.lock()?;
        let list: Vec<Value> = session
            .commands()
            .into_iter()
            .map(|c| serde_json::to_value(c).unwrap_or(Value::Null))
            .collect();
        Ok(Value::Array(list))
    }
}

/// `engine.execute` — run any engine command by id against the workbook. This is
/// the bridge to the whole catalog; it is treated as a write (gated by `edit`).
///
/// Returns an honest outcome object — `{ ok, changed, ui, result, message }` (see
/// [`EngineOutcome`]) — rather than a bare result, so a command that only opened a
/// dialog, toggled front-end-only state, or was refused by the engine for lack of
/// context never looks like a successful edit. The HTTP layer persists a new
/// version only when `changed` is true.
struct EngineExecute;

#[async_trait]
impl Command<WorkbookCtx> for EngineExecute {
    fn meta(&self) -> CommandMeta {
        cmd_meta(
            "engine.execute",
            "Run a GridCraft engine command by id against the workbook.",
            "{ command: string, params?: object }",
            true,
        )
    }

    async fn run(&self, ctx: &WorkbookCtx, params: Value) -> Result<Value, CommandError> {
        let command = params
            .get("command")
            .and_then(|v| v.as_str())
            .ok_or_else(|| CommandError::BadParams("`command` (string) is required".into()))?
            .to_string();
        // File, window and app commands aren't meaningful (or safe) in this
        // headless, no-filesystem path: workbooks come from the store, not disk,
        // and `ui.*` / `app.*` need a real window.
        if command.starts_with("file.")
            || command.starts_with("ui.")
            || command.starts_with("app.")
        {
            return Err(CommandError::BadParams(
                "file.*, ui.* and app.* commands are not available here".into(),
            ));
        }
        let inner = params
            .get("params")
            .cloned()
            .filter(|v| !v.is_null())
            .unwrap_or_else(|| json!({}));
        let outcome = ctx.run_engine(&command, inner)?;
        Ok(outcome.to_json(&command))
    }
}

/// `workbook.inspect` — the engine's read-model of the active workbook
/// (`document.inspect`): sheets, used ranges, the active selection and a sample of
/// cell values, for a UI to render the grid without a separate round-trip. A
/// non-writing read, so it needs no `edit` and bumps no version.
struct WorkbookInspect;

#[async_trait]
impl Command<WorkbookCtx> for WorkbookInspect {
    fn meta(&self) -> CommandMeta {
        cmd_meta(
            "workbook.inspect",
            "The engine's read-model of the active workbook (sheets, used ranges, selection).",
            "{}",
            false,
        )
    }

    async fn run(&self, ctx: &WorkbookCtx, _params: Value) -> Result<Value, CommandError> {
        let mut session = ctx.lock()?;
        session
            .execute_headless("document.inspect", json!({}))
            .map_err(|e| CommandError::Failed(e.to_string()))
    }
}


/// `workbook.read` — a sheet's cells as a rectangular grid, for the editable grid
/// view. Returns the **display** text (what the cell shows), the **input** (the
/// formula string or raw value a user edits), and a parallel **styles** grid
/// (compact per-cell styling, `null` where default) so the grid renders bold,
/// colour, fill, alignment, … — not just text. Styles are fetched only for
/// non-blank cells, keeping the payload small. A non-writing read over the
/// engine's `sheet.read` + `cell.get`.
struct WorkbookRead;

#[async_trait]
impl Command<WorkbookCtx> for WorkbookRead {
    fn meta(&self) -> CommandMeta {
        cmd_meta(
            "workbook.read",
            "A sheet's cells as a grid of display text + editable input (for the grid view).",
            "{ sheet?: number|string, range?: \"A1:D10\" }",
            false,
        )
    }

    async fn run(&self, ctx: &WorkbookCtx, params: Value) -> Result<Value, CommandError> {
        let mut session = ctx.lock()?;
        grid0_sheet::read_grid(&mut session, &params).map_err(CommandError::Failed)
    }
}

/// `workbook.cell` — one cell's value, formula, display text and resolved style
/// (`cell.get`), for the ribbon's live state (is Bold on? what number format?). A
/// non-writing read.
struct WorkbookCell;

#[async_trait]
impl Command<WorkbookCtx> for WorkbookCell {
    fn meta(&self) -> CommandMeta {
        cmd_meta(
            "workbook.cell",
            "One cell's value, formula, display text and style (for ribbon live state).",
            "{ cell?: \"A1\", sheet?: number|string }",
            false,
        )
    }

    async fn run(&self, ctx: &WorkbookCtx, params: Value) -> Result<Value, CommandError> {
        let mut session = ctx.lock()?;
        grid0_sheet::read_cell(&mut session, params).map_err(CommandError::Failed)
    }
}

/// `workbook.sizes` — a sheet's virtual-scroll geometry: used extent + the pixel
/// defaults + sparse per-line size overrides, so the grid can compute any line's
/// offset and the total scroll extent without reading the whole sheet (ADR 0004).
/// A non-writing read.
struct WorkbookSizes;

#[async_trait]
impl Command<WorkbookCtx> for WorkbookSizes {
    fn meta(&self) -> CommandMeta {
        cmd_meta(
            "workbook.sizes",
            "A sheet's used extent, size defaults and sparse line-size overrides (for the virtual grid).",
            "{ sheet?: number|string }",
            false,
        )
    }

    async fn run(&self, ctx: &WorkbookCtx, params: Value) -> Result<Value, CommandError> {
        let mut session = ctx.lock()?;
        grid0_sheet::read_sizes(&mut session, &params).map_err(CommandError::Failed)
    }
}

/// `workbook.html` — the active sheet rendered to an HTML table, for a simple
/// server-rendered grid view in the SPA before the interactive canvas lands. A
/// non-writing read over the format gateway's HTML export.
struct WorkbookHtml;

#[async_trait]
impl Command<WorkbookCtx> for WorkbookHtml {
    fn meta(&self) -> CommandMeta {
        cmd_meta(
            "workbook.html",
            "The active sheet rendered as an HTML table (for a server-rendered grid view).",
            "{}",
            false,
        )
    }

    async fn run(&self, ctx: &WorkbookCtx, _params: Value) -> Result<Value, CommandError> {
        let wb = ctx.workbook()?;
        let html = format::write("html", &wb).map_err(CommandError::Failed)?;
        let html = String::from_utf8(html)
            .map_err(|_| CommandError::Failed("HTML export was not valid UTF-8".into()))?;
        Ok(json!({ "html": html }))
    }
}

/// `workbook.pdf` — the whole workbook rendered to a PDF document, base64-encoded.
/// The headless mirror of GridCraft's File › Export › PDF: every sheet is drawn
/// (cells, charts, images, shapes), honouring each sheet's Page Setup, with no
/// window and no filesystem. A non-writing read. The HTTP download endpoint
/// (`GET /v1/workbooks/{id}/download?format=pdf`) serves the same bytes raw; this
/// gives agents and the CLI the base64 form, as the engine's own `exportPdf` does.
struct WorkbookPdf;

#[async_trait]
impl Command<WorkbookCtx> for WorkbookPdf {
    fn meta(&self) -> CommandMeta {
        cmd_meta(
            "workbook.pdf",
            "The whole workbook rendered to a PDF document (base64), honouring each sheet's Page Setup.",
            "{}",
            false,
        )
    }

    async fn run(&self, ctx: &WorkbookCtx, _params: Value) -> Result<Value, CommandError> {
        let session = ctx.lock()?;
        let doc = session
            .active()
            .ok_or_else(|| CommandError::Failed("no workbook open".into()))?;
        let bytes = crate::pdf::render(&doc.wb, &doc.display_title()).map_err(CommandError::Failed)?;
        let base64 = gridcraft_engine::io::base64_encode(&bytes);
        Ok(json!({ "base64": base64, "bytes": bytes.len() }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn engine_catalog_is_non_empty_and_carries_enabled_state() {
        // The catalog is the engine's command set; it must not be empty, and each
        // entry must carry the engine's own metadata (id + live enabled state),
        // which the toolbar greys buttons out from — not verifiable by inspection.
        let ctx = WorkbookCtx::new_blank("xlsx");
        let out = registry()
            .dispatch(&ctx, "engine.commands", json!({}), false)
            .await
            .expect("catalog");
        let items = out.as_array().expect("catalog is an array");
        assert!(
            items.len() > 10,
            "the engine exposes a substantial command catalog (got {})",
            items.len()
        );
        assert!(
            items[0].get("id").and_then(|v| v.as_str()).is_some(),
            "entry has an id"
        );
        assert!(
            items[0].get("enabled").and_then(|v| v.as_bool()).is_some(),
            "entry carries the engine's enabled-state"
        );
    }

    #[tokio::test]
    async fn file_ui_and_app_commands_are_refused() {
        // These need a real window / filesystem; the headless bridge must refuse
        // them with a clean BadParams rather than passing them to the engine.
        let ctx = WorkbookCtx::new_blank("xlsx");
        for cmd in ["file.save", "ui.dialog", "app.quit"] {
            let err = registry()
                .dispatch(&ctx, "engine.execute", json!({ "command": cmd }), true)
                .await
                .unwrap_err();
            assert!(
                matches!(err, CommandError::BadParams(_)),
                "{cmd} is refused as BadParams"
            );
        }
    }

    #[tokio::test]
    async fn engine_execute_needs_edit_scope() {
        // engine.execute can run any (possibly mutating) command, so it is
        // uniformly write-gated: dispatched without edit it is Denied.
        let ctx = WorkbookCtx::new_blank("xlsx");
        let err = registry()
            .dispatch(
                &ctx,
                "engine.execute",
                json!({ "command": "edit.undo" }),
                false,
            )
            .await
            .unwrap_err();
        assert!(matches!(err, CommandError::Denied));
    }

    #[tokio::test]
    async fn a_blank_workbook_serialises_to_an_xlsx_package() {
        // A fresh workbook must round-trip to real .xlsx bytes (a ZIP package,
        // magic "PK"), so create/export produce a file Excel can open — not
        // checkable by inspection.
        let ctx = WorkbookCtx::new_blank("xlsx");
        let bytes = ctx.serialize().expect("serialize xlsx");
        assert!(
            bytes.starts_with(b"PK"),
            "xlsx output is a ZIP package (PK magic)"
        );
        assert_eq!(ctx.sheet_count(), 1, "a blank workbook has one sheet");
    }

    #[tokio::test]
    async fn workbook_html_renders_the_active_sheet() {
        // The server-rendered grid view reads this; a blank workbook still yields
        // an HTML table, and the read runs without edit.
        let ctx = WorkbookCtx::new_blank("xlsx");
        let out = registry()
            .dispatch(&ctx, "workbook.html", json!({}), false)
            .await
            .expect("workbook.html runs without edit");
        let html = out["html"].as_str().expect("html string");
        assert!(
            html.to_ascii_lowercase().contains("<table") || html.contains("<"),
            "renders some HTML markup"
        );
    }

    #[tokio::test]
    async fn workbook_pdf_renders_a_pdf_document() {
        // The headless PDF export: a read (no edit) that returns a base64 PDF
        // document. Agents/CLI get the bytes this way; the download endpoint
        // serves the same bytes raw.
        let ctx = WorkbookCtx::new_blank("xlsx");
        let out = registry()
            .dispatch(&ctx, "workbook.pdf", json!({}), false)
            .await
            .expect("workbook.pdf runs without edit");
        let b64 = out["base64"].as_str().expect("base64 string");
        let bytes = gridcraft_engine::io::base64_decode(b64).expect("valid base64");
        assert!(bytes.starts_with(b"%PDF"), "decodes to a PDF document");
        assert_eq!(out["bytes"].as_u64(), Some(bytes.len() as u64), "byte count matches");
    }

    #[tokio::test]
    async fn set_values_recalculate_and_read_back() {
        // The usable core: writing a value and a formula via engine.execute must
        // recalculate, and workbook.read must return the recomputed display text
        // plus the editable inputs — the exact round-trip the SPA grid relies on.
        let ctx = WorkbookCtx::new_blank("xlsx");
        let reg = registry();
        reg.dispatch(
            &ctx,
            "engine.execute",
            json!({ "command": "cell.set", "params": { "cell": "A1", "input": "42" } }),
            true,
        )
        .await
        .expect("set A1");
        reg.dispatch(
            &ctx,
            "engine.execute",
            json!({ "command": "cell.set", "params": { "cell": "B1", "input": "=A1*2" } }),
            true,
        )
        .await
        .expect("set B1 formula");

        let out = reg
            .dispatch(&ctx, "workbook.read", json!({}), false)
            .await
            .expect("workbook.read runs without edit");
        let values = out["values"].as_array().expect("values grid");
        let inputs = out["inputs"].as_array().expect("inputs grid");
        // Display grid shows the recomputed B1 = 84.
        assert!(
            values.iter().flat_map(|r| r.as_array().unwrap()).any(|v| v == &json!("84")),
            "formula recalculated to 84: {out}"
        );
        // Input grid preserves the formula source for editing.
        assert!(
            inputs
                .iter()
                .flat_map(|r| r.as_array().unwrap())
                .any(|v| v == &json!("=A1*2")),
            "input grid keeps the formula source: {out}"
        );
    }

    #[tokio::test]
    async fn home_bold_applies_to_a_range_and_reads_back() {
        // The ribbon Home toolbar applies formatting to the selected cell via the
        // command's `range` param (no engine-selection sync). Bolding A1 must show
        // through `workbook.cell`'s style — the exact wire the toolbar relies on.
        let ctx = WorkbookCtx::new_blank("xlsx");
        let reg = registry();
        reg.dispatch(
            &ctx,
            "engine.execute",
            json!({ "command": "home.bold", "params": { "range": "A1", "on": true } }),
            true,
        )
        .await
        .expect("bold A1");
        let info = reg
            .dispatch(&ctx, "workbook.cell", json!({ "cell": "A1" }), false)
            .await
            .expect("workbook.cell runs without edit");
        assert_eq!(
            info["style"]["font"]["bold"],
            json!(true),
            "A1 is bold after home.bold {{range:A1}}: {info}"
        );
    }

    #[tokio::test]
    async fn a_cell_edit_reports_its_changed_region() {
        // A plain cell edit pins a precise region — a tight A1 rectangle covering the
        // changed cells — so a live watcher re-reads only that rectangle instead of
        // its whole viewport (ADR 0005 Phase 2 region-in-patch).
        let ctx = WorkbookCtx::new_blank("xlsx");
        let out = exec(&ctx, "cell.set", json!({ "sheet": 0, "cell": "B5", "input": "hi" })).await;
        assert_eq!(out["changed"], json!(true), "the edit changed the workbook: {out}");
        assert_eq!(
            out["region"]["sheets"][0]["sheet"],
            json!(0),
            "region names the edited sheet (index 0): {out}"
        );
        assert_eq!(
            out["region"]["sheets"][0]["ranges"],
            json!(["B5"]),
            "region is the single edited cell: {out}"
        );
    }

    #[tokio::test]
    async fn a_structural_change_reports_no_region() {
        // Adding a sheet shifts sheet indices, so no precise region is emitted:
        // `region` is null and a watcher re-reads its viewport, never misled into
        // thinking a cell is unchanged when the structure moved under it.
        let ctx = WorkbookCtx::new_blank("xlsx");
        let out = exec(&ctx, "home.insertSheet", json!({})).await;
        assert_eq!(out["changed"], json!(true), "inserting a sheet changed the workbook: {out}");
        assert_eq!(out["region"], json!(null), "a structural change pins no region: {out}");
    }

    // --- region clustering (`cluster_a1`) -----------------------------------------

    fn cells(refs: &[(u32, u32)]) -> Vec<CellRef> {
        refs.iter().map(|&(row, col)| CellRef::new(row, col)).collect()
    }

    #[test]
    fn cluster_empty_is_no_rectangles() {
        assert!(cluster_a1(&[]).is_empty());
    }

    #[test]
    fn cluster_single_cell_is_one_ref() {
        assert_eq!(cluster_a1(&cells(&[(4, 1)])), vec!["B5"]); // row 4, col 1 → B5
    }

    #[test]
    fn cluster_contiguous_block_is_one_tight_rect() {
        // A 3×3 block A1:C3 — seeded as 3 column runs, stitched back for free.
        let block: Vec<CellRef> =
            (0..3).flat_map(|r| (0..3).map(move |c| CellRef::new(r, c))).collect();
        assert_eq!(cluster_a1(&block), vec!["A1:C3"]);
    }

    #[test]
    fn cluster_column_run_stays_one_rect() {
        // A recalc down column A, A1:A1000 — one tight rectangle, not 1000 cells.
        let col: Vec<CellRef> = (0..1000).map(|r| CellRef::new(r, 0)).collect();
        assert_eq!(cluster_a1(&col), vec!["A1:A1000"]);
    }

    #[test]
    fn cluster_disjoint_edits_stay_separate_not_bridged() {
        // A tall column plus one far-away cell: two tight rectangles, never the
        // bounding box A1:F1000 that would bridge them.
        let mut c = cells(&[(0, 5)]); // F1
        c.extend((0..1000).map(|r| CellRef::new(r, 0))); // A1:A1000
        let mut got = cluster_a1(&c);
        got.sort();
        assert_eq!(got, vec!["A1:A1000", "F1"]);
    }

    #[test]
    fn cluster_adjacent_rects_abut_into_one() {
        // Two cells abutting across a column boundary merge for free (zero added area).
        assert_eq!(cluster_a1(&cells(&[(0, 0), (0, 1)])), vec!["A1:B1"]);
    }

    #[test]
    fn cluster_caps_rect_count_by_merging_tightest() {
        // More disjoint clusters than the cap: the result is capped, and its union
        // still covers every changed cell (a safe superset).
        let scattered: Vec<CellRef> =
            (0..MAX_RECTS_PER_SHEET as u32 + 4).map(|k| CellRef::new(k * 10, k * 10)).collect();
        let ranges = cluster_a1(&scattered);
        assert!(ranges.len() <= MAX_RECTS_PER_SHEET, "rect count is capped: {ranges:?}");
        assert!(covers(&ranges, &scattered), "the capped cover still holds every cell");
    }

    #[test]
    fn cluster_too_fragmented_falls_back_to_bounding_box() {
        // Past MAX_SEED_RUNS disjoint single cells: one bounding box, still covering.
        let many: Vec<CellRef> =
            (0..MAX_SEED_RUNS as u32 + 5).map(|k| CellRef::new(k, k)).collect();
        let ranges = cluster_a1(&many);
        assert_eq!(ranges.len(), 1, "fragmented edit collapses to one box: {ranges:?}");
        assert!(covers(&ranges, &many), "the bounding box still holds every cell");
    }

    /// Every cell falls inside at least one of the A1 rectangles — the cover invariant.
    fn covers(ranges: &[String], cells: &[CellRef]) -> bool {
        let rects: Vec<Rect> = ranges
            .iter()
            .map(|a1| {
                let (lo, hi) = a1.split_once(':').unwrap_or((a1, a1));
                let (a, b) = (CellRef::parse(lo).unwrap(), CellRef::parse(hi).unwrap());
                Rect { r0: a.row, r1: b.row, c0: a.col, c1: b.col }
            })
            .collect();
        cells.iter().all(|c| {
            rects.iter().any(|r| {
                (r.r0..=r.r1).contains(&c.row) && (r.c0..=r.c1).contains(&c.col)
            })
        })
    }

    /// Run an engine command through the bridge and return its honest outcome JSON.
    async fn exec(ctx: &WorkbookCtx, command: &str, params: Value) -> Value {
        registry()
            .dispatch(
                ctx,
                "engine.execute",
                json!({ "command": command, "params": params }),
                true,
            )
            .await
            .expect("engine.execute dispatch")
    }

    async fn seed(ctx: &WorkbookCtx) {
        for (c, v) in [("A1", "30"), ("A2", "10"), ("A3", "20"), ("B1", "5")] {
            exec(ctx, "cell.set", json!({ "cell": c, "input": v })).await;
        }
    }

    #[tokio::test]
    async fn an_edit_reports_ok_and_changed_with_no_pending_ui() {
        // The honest baseline: a real write says so (ok + changed), with no UI left
        // unserved. The HTTP layer persists a new version precisely on `changed`.
        let ctx = WorkbookCtx::new_blank("xlsx");
        let o = exec(&ctx, "cell.set", json!({ "cell": "A1", "input": "7" })).await;
        assert_eq!(o["ok"], json!(true));
        assert_eq!(o["changed"], json!(true), "a write changes the workbook: {o}");
        assert_eq!(o["ui"], json!([]), "a plain edit queues no UI: {o}");
    }

    #[tokio::test]
    async fn a_dialog_command_never_looks_like_a_successful_edit() {
        // honest-state: `home.formatCells` opens the Format Cells dialog in the
        // desktop app. Headless it changes NOTHING; it must report changed:false
        // and the dropped dialog, so the ribbon shows "needs the full app", not
        // success, and no spurious version is minted.
        let ctx = WorkbookCtx::new_blank("xlsx");
        let o = exec(&ctx, "home.formatCells", json!({ "range": "A1" })).await;
        assert_eq!(o["ok"], json!(true), "the command itself ran: {o}");
        assert_eq!(o["changed"], json!(false), "but changed nothing: {o}");
        assert!(
            o["ui"]
                .as_array()
                .unwrap()
                .iter()
                .any(|u| u == "dialog:formatCells"),
            "it reports the dialog it would have opened: {o}"
        );
    }

    #[tokio::test]
    async fn a_front_end_only_toggle_reports_no_change() {
        // `view.formulaBar` is app chrome: no workbook effect headless. It must not
        // masquerade as an edit (changed:false), so the SPA owns it locally.
        let ctx = WorkbookCtx::new_blank("xlsx");
        let o = exec(&ctx, "view.formulaBar", json!({})).await;
        assert_eq!(o["ok"], json!(true));
        assert_eq!(o["changed"], json!(false), "view chrome changes no cells: {o}");
    }

    #[tokio::test]
    async fn a_context_command_is_refused_with_the_engine_s_own_guidance() {
        // Contextual-tab commands (Table/PivotTable/Chart) need their object under
        // the selection. Without one the engine refuses with actionable guidance —
        // surfaced in the outcome (ok:false + message), never as a fake success.
        let ctx = WorkbookCtx::new_blank("xlsx");
        seed(&ctx).await;
        let o = exec(&ctx, "table.headerRow", json!({})).await;
        assert_eq!(o["ok"], json!(false), "refused without a table: {o}");
        assert_eq!(o["changed"], json!(false));
        assert!(
            o["message"].as_str().unwrap_or("").contains("table"),
            "message guides the user to select a table: {o}"
        );
    }

    #[tokio::test]
    async fn creating_a_table_is_a_real_change() {
        // The creator commands that make those objects DO work headlessly, so the
        // contextual tabs become reachable (across requests, once a cell inside the
        // new object is selected).
        let ctx = WorkbookCtx::new_blank("xlsx");
        seed(&ctx).await;
        let o = exec(&ctx, "insert.table", json!({ "range": "A1:A3" })).await;
        assert_eq!(o["ok"], json!(true));
        assert_eq!(o["changed"], json!(true), "insert.table changes the workbook: {o}");
    }

    #[tokio::test]
    async fn the_param_pickers_actually_apply() {
        // Each Home picker supplies the one parameter its engine command needs
        // (font name/size, font/fill colour, number format, row height, column
        // width); every one must land a real change — this is what makes the
        // dropped-dialog buttons genuinely usable in v0.
        let cases: &[(&str, Value)] = &[
            ("home.fontName", json!({ "range": "A1", "name": "Arial" })),
            ("home.fontSize", json!({ "range": "A1", "size": 18 })),
            ("home.fontColor", json!({ "range": "A1", "color": "#FF0000" })),
            ("home.fillColor", json!({ "range": "A1", "color": "#00FF00" })),
            ("home.numberFormat", json!({ "range": "A1", "format": "Currency" })),
            ("home.rowHeight", json!({ "range": "A1", "points": 30 })),
            ("home.columnWidth", json!({ "range": "A1", "chars": 20 })),
        ];
        for (cmd, params) in cases {
            let ctx = WorkbookCtx::new_blank("xlsx");
            exec(&ctx, "cell.set", json!({ "cell": "A1", "input": "100" })).await;
            let o = exec(&ctx, cmd, params.clone()).await;
            assert_eq!(o["ok"], json!(true), "{cmd} ran: {o}");
            assert_eq!(o["changed"], json!(true), "{cmd} applied a change: {o}");
        }
        // And the font name is actually stored, read back through the live state.
        let ctx = WorkbookCtx::new_blank("xlsx");
        exec(&ctx, "cell.set", json!({ "cell": "A1", "input": "x" })).await;
        exec(&ctx, "home.fontName", json!({ "range": "A1", "name": "Arial" })).await;
        let info = registry()
            .dispatch(&ctx, "workbook.cell", json!({ "cell": "A1" }), false)
            .await
            .expect("cell");
        assert_eq!(info["style"]["font"]["name"], json!("Arial"), "{info}");
    }

    #[tokio::test]
    async fn the_action_families_each_mutate_the_workbook() {
        // One representative per wired Home/Data action family: dispatched against a
        // range, each must actually change the workbook (changed:true) — the proof
        // that the whole ribbon runs real engine effects, not placeholders.
        let cases: &[(&str, Value)] = &[
            ("home.italic", json!({ "range": "A1:A3" })),
            ("home.strikethrough", json!({ "range": "A1:A3" })),
            ("home.alignCenter", json!({ "range": "A1:A3" })),
            ("home.alignTop", json!({ "range": "A1:A3" })),
            ("home.wrapText", json!({ "range": "A1:A3" })),
            ("home.mergeCells", json!({ "range": "A1:A3" })),
            ("home.increaseDecimal", json!({ "range": "A1:A3" })),
            ("home.accounting", json!({ "range": "A1:A3" })),
            ("edit.clearContents", json!({ "range": "A1:A3" })),
            ("edit.fillDown", json!({ "range": "A1:A3" })),
            ("home.insertRows", json!({ "range": "A2" })),
            ("home.insertColumns", json!({ "range": "A1" })),
            ("data.sortAscending", json!({ "range": "A1:A3" })),
        ];
        for (cmd, params) in cases {
            let ctx = WorkbookCtx::new_blank("xlsx");
            seed(&ctx).await;
            let o = exec(&ctx, cmd, params.clone()).await;
            assert_eq!(o["ok"], json!(true), "{cmd} ran: {o}");
            assert_eq!(o["changed"], json!(true), "{cmd} changed the workbook: {o}");
        }
    }

    // (A1 helper round-trips now live in the grid0-sheet crate, where the helpers
    // moved.)

    #[tokio::test]
    async fn the_grid_read_carries_per_cell_styles() {
        // The grid renders formatting, not just text: workbook.read returns a
        // `styles` grid parallel to the values — populated for styled cells, null
        // for plain ones — so Bold / colour / fill / align visibly take effect.
        let ctx = WorkbookCtx::new_blank("xlsx");
        let reg = registry();
        exec(&ctx, "cell.set", json!({ "cell": "A1", "input": "hi" })).await;
        exec(&ctx, "home.bold", json!({ "range": "A1", "on": true })).await;
        exec(&ctx, "home.fillColor", json!({ "range": "A1", "color": "#00FF00" })).await;
        exec(&ctx, "cell.set", json!({ "cell": "B1", "input": "plain" })).await;

        let out = reg
            .dispatch(&ctx, "workbook.read", json!({ "range": "A1:B1" }), false)
            .await
            .expect("read");
        let styles = out["styles"].as_array().expect("styles grid");
        let a1 = &styles[0][0];
        assert_eq!(a1["b"], json!(true), "A1 is bold in the styles grid: {out}");
        assert_eq!(a1["fill"], json!("#00FF00"), "A1 carries its fill colour: {out}");
        assert_eq!(styles[0][1], json!(null), "a plain cell has no style: {out}");
    }

    #[tokio::test]
    async fn the_grid_read_carries_line_sizes_and_reflects_a_resize() {
        // The grid renders real column widths / row heights and offers drag-to-resize:
        // workbook.read returns `colWidths`/`rowHeights` (pixels, aligned to the
        // window from A1) plus the sheet defaults. A `home.columnWidth` /
        // `home.rowHeight` set — the drag handles send pixels via `cols`/`rows` —
        // must show up in the next read.
        let ctx = WorkbookCtx::new_blank("xlsx");
        let reg = registry();

        let before = reg
            .dispatch(&ctx, "workbook.read", json!({ "range": "A1:C3" }), false)
            .await
            .expect("read");
        let dcw = before["defaultColWidth"].as_u64().expect("defaultColWidth");
        let drh = before["defaultRowHeight"].as_u64().expect("defaultRowHeight");
        assert!(dcw > 0 && drh > 0, "sheet defaults are positive: {before}");
        assert_eq!(before["colWidths"].as_array().unwrap().len(), 3, "a width per column: {before}");
        assert_eq!(before["rowHeights"].as_array().unwrap().len(), 3, "a height per row: {before}");
        assert_eq!(before["colWidths"][1], json!(dcw), "unresized column B is the default: {before}");

        exec(&ctx, "home.columnWidth", json!({ "cols": "B:B", "width": 140 })).await;
        exec(&ctx, "home.rowHeight", json!({ "rows": "2:2", "height": 44 })).await;

        let after = reg
            .dispatch(&ctx, "workbook.read", json!({ "range": "A1:C3" }), false)
            .await
            .expect("read");
        assert_eq!(after["colWidths"][1], json!(140), "column B picked up its new width: {after}");
        assert_eq!(after["colWidths"][0], json!(dcw), "column A is still the default: {after}");
        assert_eq!(after["rowHeights"][1], json!(44), "row 2 picked up its new height: {after}");
    }

    #[tokio::test]
    async fn every_ribbon_catalog_command_is_registered_in_the_engine() {
        // No-drift guard: the SPA's ribbon layout is generated from the engine's
        // `catalog::CATALOG`, so every non-skipped catalog id MUST resolve to a
        // live registered command. If the engine pin drops or renames one, this
        // fails instead of the ribbon silently sprouting a dead button.
        //
        // The documented skips are Excel features the headless engine does not
        // implement (docs/ribbon-parity.md). If this list drifts from the engine's
        // real gaps, the assertion below tells us.
        const SKIP: &[&str] = &[
            "insert.smartArt",
            "insert.screenshot",
            "insert.map",
            "insert.timeline",
            "insert.signatureLine",
            "insert.object",
            "data.fromWeb",
            "data.stocks",
            "data.geography",
            "data.relationships",
            "review.smartLookup",
            "review.translate",
            "review.showChanges",
            "data.analyzeData",
        ];
        let ctx = WorkbookCtx::new_blank("xlsx");
        let out = registry()
            .dispatch(&ctx, "engine.commands", json!({}), false)
            .await
            .expect("catalog");
        let registered: std::collections::HashSet<String> = out
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| c.get("id").and_then(|v| v.as_str()).map(String::from))
            .collect();

        let missing: Vec<&str> = gridcraft_engine::catalog::CATALOG
            .iter()
            .map(|(id, ..)| *id)
            .filter(|id| !SKIP.contains(id) && !registered.contains(*id))
            .collect();
        assert!(
            missing.is_empty(),
            "ribbon catalog ids with no registered engine command (pin drift, or stale skip list): {missing:?}"
        );
    }

    #[tokio::test]
    async fn home_percent_changes_the_display_text() {
        // A visibly-working Home control: 0.5 formatted as Percent shows "50%" in
        // the grid's display values (what the user sees change immediately).
        let ctx = WorkbookCtx::new_blank("xlsx");
        let reg = registry();
        reg.dispatch(
            &ctx,
            "engine.execute",
            json!({ "command": "cell.set", "params": { "cell": "A1", "input": "0.5" } }),
            true,
        )
        .await
        .expect("set A1");
        reg.dispatch(
            &ctx,
            "engine.execute",
            json!({ "command": "home.percent", "params": { "range": "A1" } }),
            true,
        )
        .await
        .expect("percent A1");
        let out = reg
            .dispatch(&ctx, "workbook.read", json!({ "range": "A1:A1" }), false)
            .await
            .expect("read");
        assert_eq!(
            out["values"][0][0],
            json!("50%"),
            "A1 displays as a percent: {out}"
        );
    }
}
