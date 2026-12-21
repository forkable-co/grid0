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
//! engine. `engine.commands` lists that catalog. `workbook.inspect` /
//! `workbook.html` are convenience **reads** over the same session.

use std::sync::{Arc, Mutex, MutexGuard};

use async_trait::async_trait;
use gridcraft_engine::model::Workbook;
use gridcraft_engine::{DocState, Session, Trust, UiRequest};
use serde_json::{Value, json};
use zero_command::{Command, CommandError, CommandMeta, Registry, Risk};

use crate::format;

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

    /// Identity of the active workbook's `Arc<Workbook>`, as a pointer value. The
    /// engine is copy-on-write: a command that mutates the workbook swaps in a new
    /// `Arc`, so a change of this value is the authoritative "the workbook changed"
    /// signal (the same test the engine uses internally).
    fn wb_ptr(session: &Session) -> usize {
        session
            .active()
            .map(|d| Arc::as_ptr(&d.wb) as usize)
            .unwrap_or(0)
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
        let before = Self::wb_ptr(&session);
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
        let after = Self::wb_ptr(&session);
        // The guard `Session::execute_headless` applies: a command that succeeded
        // only by queuing a file open/save dialog (no path/bytes supplied) did
        // nothing here — surface it as bad params, not a silent success.
        if r.is_ok() && ui.iter().any(|u| u == "dialog:open" || u == "dialog:saveAs") {
            return Err(CommandError::BadParams(format!(
                "`{command}` needs an explicit path/bytes here (it would otherwise open a file dialog)"
            )));
        }
        let changed = after != 0 && before != after;
        Ok(match r {
            Ok(result) => EngineOutcome {
                result,
                ok: true,
                changed,
                ui,
                message: None,
            },
            Err(e) => EngineOutcome {
                result: Value::Null,
                ok: false,
                changed: false,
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
            "ui": self.ui,
            "result": self.result,
            "message": self.message,
        })
    }
}

/// Build the workbook-command registry.
pub fn registry() -> Registry<WorkbookCtx> {
    let mut r = Registry::new();
    r.register(Arc::new(EngineCommands));
    r.register(Arc::new(EngineExecute));
    r.register(Arc::new(WorkbookInspect));
    r.register(Arc::new(WorkbookRead));
    r.register(Arc::new(WorkbookCell));
    r.register(Arc::new(WorkbookHtml));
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

/// Column label for a 0-based column index: 0→"A", 25→"Z", 26→"AA".
fn col_label(mut n: u32) -> String {
    let mut s = String::new();
    loop {
        s.insert(0, (b'A' + (n % 26) as u8) as char);
        if n < 26 {
            break;
        }
        n = n / 26 - 1;
    }
    s
}

/// The top-left cell of an A1 range ("A1:H30", "Sheet1!B2", "C4") as 0-based
/// `(row, col)`. Defaults to `A1` on anything unparseable.
fn range_origin(range: &str) -> (u32, u32) {
    let first = range.split(':').next().unwrap_or("A1");
    let first = first.rsplit('!').next().unwrap_or(first);
    let bytes = first.as_bytes();
    let mut col = 0u32;
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
        col = col * 26 + (bytes[i].to_ascii_uppercase() - b'A' + 1) as u32;
        i += 1;
    }
    let row: u32 = first[i..].parse().unwrap_or(1);
    (row.saturating_sub(1), col.saturating_sub(1))
}

/// A blank display/input cell (empty string or null) — carries no style worth fetching.
fn is_blank(v: &Value) -> bool {
    matches!(v, Value::Null) || matches!(v, Value::String(s) if s.is_empty())
}

/// Engine `Color` serde (`"Auto"` | `{Rgb}` | `{Theme}`) → a CSS hex string. Only
/// `Rgb` is resolved; `Theme` needs the workbook palette, so v0 renders it default.
fn color_hex(c: &Value) -> Option<String> {
    c.get("Rgb")
        .and_then(Value::as_u64)
        .map(|n| format!("#{:06X}", n & 0xFF_FFFF))
}

/// A compact, CSS-ready style for one cell — or `None` when the cell is entirely
/// default, so the grid payload only carries styles that actually differ.
fn compact_style(style: &Value) -> Option<Value> {
    let font = style.get("font");
    let fill = style.get("fill");
    let align = style.get("align");
    let get_bool = |o: Option<&Value>, k: &str| {
        o.and_then(|v| v.get(k)).and_then(Value::as_bool).unwrap_or(false)
    };
    let bold = get_bool(font, "bold");
    let italic = get_bool(font, "italic");
    let strike = get_bool(font, "strike");
    let underlined = font
        .and_then(|f| f.get("underline"))
        .and_then(Value::as_str)
        .is_some_and(|u| u != "None");
    let color = font.and_then(|f| f.get("color")).and_then(color_hex);
    let fill_color = fill
        .filter(|f| f.get("pattern").and_then(Value::as_str) == Some("Solid"))
        .and_then(|f| f.get("fg"))
        .and_then(color_hex);
    let h = align
        .and_then(|a| a.get("h"))
        .and_then(Value::as_str)
        .filter(|h| *h != "General")
        .map(|h| h.to_lowercase());
    let wrap = get_bool(align, "wrap");

    if !bold && !italic && !strike && !underlined && color.is_none() && fill_color.is_none() && h.is_none() && !wrap {
        return None;
    }
    let mut o = serde_json::Map::new();
    if bold {
        o.insert("b".into(), json!(true));
    }
    if italic {
        o.insert("i".into(), json!(true));
    }
    if strike {
        o.insert("s".into(), json!(true));
    }
    if underlined {
        o.insert("u".into(), json!(true));
    }
    if let Some(c) = color {
        o.insert("color".into(), json!(c));
    }
    if let Some(c) = fill_color {
        o.insert("fill".into(), json!(c));
    }
    if let Some(h) = h {
        o.insert("h".into(), json!(h));
    }
    if wrap {
        o.insert("wrap".into(), json!(true));
    }
    Some(Value::Object(o))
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
        // Pass through the caller's sheet/range, if any.
        let mut base = serde_json::Map::new();
        if let Some(s) = params.get("sheet") {
            base.insert("sheet".into(), s.clone());
        }
        if let Some(r) = params.get("range") {
            base.insert("range".into(), r.clone());
        }
        let mut display_params = base.clone();
        display_params.insert("formatted".into(), Value::Bool(true));
        let mut input_params = base;
        input_params.insert("formulas".into(), Value::Bool(true));

        let mut session = ctx.lock()?;
        let display = session
            .execute_headless("sheet.read", Value::Object(display_params))
            .map_err(|e| CommandError::Failed(e.to_string()))?;
        let input = session
            .execute_headless("sheet.read", Value::Object(input_params))
            .map_err(|e| CommandError::Failed(e.to_string()))?;

        // Build a styles grid parallel to the display values. Styles are per-cell
        // (`cell.get`); fetch only non-blank cells so a mostly-empty viewport costs
        // a handful of reads, not one per visible cell.
        let range_str = display
            .get("range")
            .and_then(Value::as_str)
            .unwrap_or("A1");
        let (row0, col0) = range_origin(range_str);
        let empty: Vec<Value> = Vec::new();
        let value_rows = display.get("values").and_then(Value::as_array).unwrap_or(&empty);
        let input_rows = input.get("values").and_then(Value::as_array);
        let mut styles: Vec<Value> = Vec::with_capacity(value_rows.len());
        for (r, row) in value_rows.iter().enumerate() {
            let cells = row.as_array().cloned().unwrap_or_default();
            let mut srow: Vec<Value> = Vec::with_capacity(cells.len());
            for (c, dv) in cells.iter().enumerate() {
                let input_blank = input_rows
                    .and_then(|ir| ir.get(r))
                    .and_then(Value::as_array)
                    .and_then(|rr| rr.get(c))
                    .is_none_or(is_blank);
                if is_blank(dv) && input_blank {
                    srow.push(Value::Null);
                    continue;
                }
                let cell = format!("{}{}", col_label(col0 + c as u32), row0 + r as u32 + 1);
                let got = session
                    .execute_headless("cell.get", json!({ "cell": cell }))
                    .map_err(|e| CommandError::Failed(e.to_string()))?;
                srow.push(
                    got.get("style")
                        .and_then(compact_style)
                        .unwrap_or(Value::Null),
                );
            }
            styles.push(Value::Array(srow));
        }

        // Per-line sizes for the returned window, so the grid renders real column
        // widths / row heights and can offer drag-to-resize. Pixels at 96 dpi — the
        // model's unit, and exactly what `home.columnWidth`/`home.rowHeight` take
        // back as `width`/`height`. Indexed from the range origin (the grid window
        // starts at A1, so `colWidths[c]` is column `c`).
        let n_rows = value_rows.len() as u32;
        let n_cols = value_rows
            .iter()
            .filter_map(Value::as_array)
            .map(Vec::len)
            .max()
            .unwrap_or(0) as u32;
        let sheet_name = display.get("sheet").and_then(Value::as_str);
        let (col_widths, row_heights, default_col_width, default_row_height) =
            match session.active() {
                Some(doc) => {
                    let wb = &doc.wb;
                    let si = sheet_name
                        .and_then(|n| wb.sheet_index(n))
                        .unwrap_or_else(|| wb.active_sheet());
                    match wb.sheet(si) {
                        Some(sh) => (
                            (col0..col0 + n_cols)
                                .map(|c| sh.col_width(c).round() as u32)
                                .collect::<Vec<u32>>(),
                            (row0..row0 + n_rows)
                                .map(|r| sh.row_height(r).round() as u32)
                                .collect::<Vec<u32>>(),
                            sh.default_col_width.round() as u32,
                            sh.default_row_height.round() as u32,
                        ),
                        None => (Vec::new(), Vec::new(), 0, 0),
                    }
                }
                None => (Vec::new(), Vec::new(), 0, 0),
            };

        Ok(json!({
            "range": display.get("range").cloned().unwrap_or(Value::Null),
            "sheet": display.get("sheet").cloned().unwrap_or(Value::Null),
            "values": display.get("values").cloned().unwrap_or_else(|| json!([])),
            "inputs": input.get("values").cloned().unwrap_or_else(|| json!([])),
            "styles": styles,
            "colWidths": col_widths,
            "rowHeights": row_heights,
            "defaultColWidth": default_col_width,
            "defaultRowHeight": default_row_height,
        }))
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
        session
            .execute_headless("cell.get", params)
            .map_err(|e| CommandError::Failed(e.to_string()))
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

    #[test]
    fn a1_helpers_round_trip() {
        assert_eq!(col_label(0), "A");
        assert_eq!(col_label(25), "Z");
        assert_eq!(col_label(26), "AA");
        assert_eq!(range_origin("A1:H30"), (0, 0));
        assert_eq!(range_origin("C4"), (3, 2));
        assert_eq!(range_origin("Sheet1!B2:D9"), (1, 1));
        assert_eq!(range_origin("A1"), (0, 0));
        assert_eq!(range_origin(""), (0, 0));
    }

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
