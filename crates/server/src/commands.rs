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
use gridcraft_engine::{DocState, Session, Trust};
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
        let mut session = ctx.lock()?;
        session
            .execute_headless(&command, inner)
            .map_err(|e| CommandError::Failed(e.to_string()))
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
/// view. Returns both the **display** text (what the cell shows) and the **input**
/// (the formula string or raw value a user edits), over the sheet's used range (or
/// an explicit `range`). A non-writing read over the engine's `sheet.read`.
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
        Ok(json!({
            "range": display.get("range").cloned().unwrap_or(Value::Null),
            "sheet": display.get("sheet").cloned().unwrap_or(Value::Null),
            "values": display.get("values").cloned().unwrap_or_else(|| json!([])),
            "inputs": input.get("values").cloned().unwrap_or_else(|| json!([])),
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
