//! grid0's client-side engine, compiled to WebAssembly.
//!
//! This wraps the SAME headless `gridcraft_engine::Session` the server drives in
//! `crates/server/src/commands.rs`, exposing a wasm-bindgen [`Editor`] whose
//! `execute` / `read` mirror the server's `engine.execute` / `workbook.read`
//! shape-for-shape. The read/format logic is the shared `grid0-sheet` crate the
//! server also uses, so there is one source of truth (ADR 0003).

#![forbid(unsafe_code)]

use std::sync::Arc;

use gridcraft_engine::{DocState, Session, Trust};
use serde_json::{json, Value};
use wasm_bindgen::prelude::*;

/// A live editing session held in the browser: one workbook in a headless engine
/// session, driven by the same commands as the server.
#[wasm_bindgen]
pub struct Editor {
    session: Session,
}

#[wasm_bindgen]
impl Editor {
    /// Build an editor from stored workbook bytes in `format` (`xlsx`, `csv`, …),
    /// exactly as the server opens them (`grid0_sheet::format::read`).
    #[wasm_bindgen(js_name = fromBytes)]
    pub fn from_bytes(format: &str, bytes: &[u8]) -> Result<Editor, JsError> {
        let wb = grid0_sheet::format::read(format, bytes).map_err(|e| JsError::new(&e))?;
        let mut session = Session::new();
        session.add_document(DocState::from_saved(wb, None, "workbook".to_string(), Trust::FromFile));
        Ok(Editor { session })
    }

    /// Build an empty editor (a fresh blank workbook), for tests/new documents.
    #[wasm_bindgen(js_name = blank)]
    pub fn blank() -> Editor {
        let mut session = Session::new();
        session.new_workbook();
        Editor { session }
    }

    /// The active workbook's `Arc` identity, as a pointer value — the engine is
    /// copy-on-write, so a change of this value is the authoritative "the workbook
    /// changed" signal (the same test the server uses).
    #[wasm_bindgen(getter)]
    pub fn rev(&self) -> f64 {
        self.wb_ptr() as f64
    }

    /// Run one engine command (same id/params the SPA sends the server) and return
    /// the honest outcome as JSON: `{ ok, changed, result, message }` — the same
    /// signal the server keys persistence off.
    pub fn execute(&mut self, command: &str, params_json: &str) -> Result<String, JsError> {
        let params: Value = serde_json::from_str(params_json).unwrap_or_else(|_| json!({}));
        let before = self.wb_ptr();
        let r = self.session.execute(command, params);
        let after = self.wb_ptr();
        let changed = after != 0 && before != after;
        let out = match r {
            Ok(result) => json!({ "ok": true, "changed": changed, "result": result, "message": Value::Null }),
            Err(e) => json!({ "ok": false, "changed": false, "result": Value::Null, "message": e.to_string() }),
        };
        Ok(out.to_string())
    }

    /// A sheet's cells as a grid (`workbook.read` shape) — the shared builder, so
    /// it matches the server byte-for-byte.
    pub fn read(&mut self, params_json: &str) -> Result<String, JsError> {
        let params: Value = serde_json::from_str(params_json).unwrap_or_else(|_| json!({}));
        grid0_sheet::read_grid(&mut self.session, &params)
            .map(|v| v.to_string())
            .map_err(|e| JsError::new(&e))
    }

    /// A sheet's scroll geometry (`workbook.sizes`) — used extent + sparse line-
    /// size overrides, for the virtual grid. The shared builder, matching the
    /// server.
    pub fn sizes(&mut self, params_json: &str) -> Result<String, JsError> {
        let params: Value = serde_json::from_str(params_json).unwrap_or_else(|_| json!({}));
        grid0_sheet::read_sizes(&mut self.session, &params)
            .map(|v| v.to_string())
            .map_err(|e| JsError::new(&e))
    }

    /// One cell's value/formula/display/style (`workbook.cell`), for ribbon state.
    pub fn cell(&mut self, params_json: &str) -> Result<String, JsError> {
        let params: Value = serde_json::from_str(params_json).unwrap_or_else(|_| json!({}));
        grid0_sheet::read_cell(&mut self.session, params)
            .map(|v| v.to_string())
            .map_err(|e| JsError::new(&e))
    }

    /// The live engine command catalog (`engine.commands`) — each command's id +
    /// enabled state, which the ribbon lights buttons from.
    pub fn commands(&mut self) -> Result<String, JsError> {
        let out = self
            .session
            .execute_headless("engine.commands", json!({}))
            .map_err(|e| JsError::new(&e.to_string()))?;
        Ok(out.to_string())
    }

    /// Serialise the current workbook to `format` bytes (save / client-side export).
    pub fn serialize(&self, format: &str) -> Result<Vec<u8>, JsError> {
        let wb = self
            .session
            .active()
            .map(|d| d.wb.clone())
            .ok_or_else(|| JsError::new("no workbook open"))?;
        grid0_sheet::format::write(format, &wb).map_err(|e| JsError::new(&e))
    }
}

impl Editor {
    fn wb_ptr(&self) -> usize {
        self.session.active().map(|d| Arc::as_ptr(&d.wb) as usize).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn execute_then_read_sees_the_edit() {
        let mut ed = Editor::blank();
        let before = ed.rev();
        let out = ed.execute("cell.set", r#"{"cell":"A1","input":"42"}"#).ok().expect("execute");
        assert!(out.contains("\"changed\":true"), "a real edit reports changed: {out}");
        assert_ne!(ed.rev(), before, "the workbook Arc identity changed");

        let grid: Value = serde_json::from_str(&ed.read(r#"{"range":"A1:B2"}"#).ok().expect("read")).unwrap();
        assert_eq!(grid["values"][0][0], json!("42"), "A1 reads back the edit: {grid}");
        assert!(grid["colWidths"].as_array().unwrap().len() >= 1, "read carries line sizes: {grid}");
    }

    #[test]
    fn a_formula_recalculates_locally() {
        let mut ed = Editor::blank();
        ed.execute("cell.set", r#"{"cell":"A1","input":"6"}"#).ok().unwrap();
        ed.execute("cell.set", r#"{"cell":"A2","input":"=A1*7"}"#).ok().unwrap();
        let grid: Value = serde_json::from_str(&ed.read(r#"{"range":"A1:A2"}"#).ok().unwrap()).unwrap();
        assert_eq!(grid["values"][1][0], json!("42"), "formula recalculated client-side: {grid}");
        assert_eq!(grid["inputs"][1][0], json!("=A1*7"), "input keeps the formula: {grid}");
    }
}
