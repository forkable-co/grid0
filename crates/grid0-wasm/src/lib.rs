//! grid0's client-side engine, compiled to WebAssembly.
//!
//! This wraps the SAME headless `gridcraft_engine::Session` the server drives in
//! `crates/server/src/commands.rs`, exposing a wasm-bindgen [`Editor`] whose
//! `execute` / `read` mirror the server's `engine.execute` / `workbook.read`
//! shape-for-shape. The SPA applies an edit locally for instant feedback, then
//! sends the same command to the server to persist; identical engine + command
//! stream, so the two never diverge (ADR 0003).
//!
//! Phase 0 reimplements a minimal slice of the server's command bridge here; Phase
//! 1 factors that bridge into a crate shared by the server and this crate.

#![forbid(unsafe_code)]

use std::sync::Arc;

use gridcraft_engine::io;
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
    /// exactly as the server opens them (`format::read` → `WorkbookCtx::open`).
    #[wasm_bindgen(js_name = fromBytes)]
    pub fn from_bytes(format: &str, bytes: &[u8]) -> Result<Editor, JsError> {
        let name = format!("workbook.{}", normalize(format));
        let (wb, _warnings) =
            io::open_bytes(&name, bytes).map_err(|e| JsError::new(&format!("could not open workbook: {e}")))?;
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
        self.session.active().map(|d| Arc::as_ptr(&d.wb) as usize).unwrap_or(0) as f64
    }

    /// Run one engine command (same id/params the SPA sends the server) and return
    /// the honest outcome as JSON: `{ ok, changed, result, ui, message }` — the same
    /// shape as the server's `engine.execute`.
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

    /// A sheet's cells as a grid (`workbook.read` shape): display `values`, editable
    /// `inputs`, a parallel `styles` grid, and per-line `colWidths`/`rowHeights`
    /// (pixels) + sheet defaults — the exact JSON the SPA's grid renders.
    pub fn read(&mut self, params_json: &str) -> Result<String, JsError> {
        let params: Value = serde_json::from_str(params_json).unwrap_or_else(|_| json!({}));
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

        let display = self
            .session
            .execute_headless("sheet.read", Value::Object(display_params))
            .map_err(|e| JsError::new(&e.to_string()))?;
        let input = self
            .session
            .execute_headless("sheet.read", Value::Object(input_params))
            .map_err(|e| JsError::new(&e.to_string()))?;

        let range_str = display.get("range").and_then(Value::as_str).unwrap_or("A1");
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
                let got = self
                    .session
                    .execute_headless("cell.get", json!({ "cell": cell }))
                    .map_err(|e| JsError::new(&e.to_string()))?;
                srow.push(got.get("style").and_then(compact_style).unwrap_or(Value::Null));
            }
            styles.push(Value::Array(srow));
        }

        let n_rows = value_rows.len() as u32;
        let n_cols = value_rows.iter().filter_map(Value::as_array).map(Vec::len).max().unwrap_or(0) as u32;
        let sheet_name = display.get("sheet").and_then(Value::as_str);
        let (col_widths, row_heights, dcw, drh) = match self.session.active() {
            Some(doc) => {
                let wb = &doc.wb;
                let si = sheet_name.and_then(|n| wb.sheet_index(n)).unwrap_or_else(|| wb.active_sheet());
                match wb.sheet(si) {
                    Some(sh) => (
                        (col0..col0 + n_cols).map(|c| sh.col_width(c).round() as u32).collect::<Vec<u32>>(),
                        (row0..row0 + n_rows).map(|r| sh.row_height(r).round() as u32).collect::<Vec<u32>>(),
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
            "defaultColWidth": dcw,
            "defaultRowHeight": drh,
        })
        .to_string())
    }

    /// One cell's value/formula/display/style (`workbook.cell` / `cell.get`), for
    /// the ribbon's live state.
    pub fn cell(&mut self, params_json: &str) -> Result<String, JsError> {
        let params: Value = serde_json::from_str(params_json).unwrap_or_else(|_| json!({}));
        let out = self
            .session
            .execute_headless("cell.get", params)
            .map_err(|e| JsError::new(&e.to_string()))?;
        Ok(out.to_string())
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
        let f = normalize(format);
        let kind = io::FileKind::from_path(&format!("workbook.{f}"))
            .ok_or_else(|| JsError::new(&format!("unsupported format: {f}")))?;
        io::save_bytes_as(&wb, &format!("workbook.{f}"), kind).map_err(|e| JsError::new(&e.to_string()))
    }
}

impl Editor {
    fn wb_ptr(&self) -> usize {
        self.session.active().map(|d| Arc::as_ptr(&d.wb) as usize).unwrap_or(0)
    }
}

// ---- the minimal bridge helpers, mirrored from crates/server/src/commands.rs +
// format.rs (Phase 1 factors these into a shared crate). ----

fn normalize(ext: &str) -> String {
    let e = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    match e.as_str() {
        "xlsm" | "xltx" | "xltm" => "xlsx".to_string(),
        "htm" => "html".to_string(),
        "tab" => "tsv".to_string(),
        _ => e,
    }
}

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

fn is_blank(v: &Value) -> bool {
    matches!(v, Value::Null) || matches!(v, Value::String(s) if s.is_empty())
}

fn color_hex(c: &Value) -> Option<String> {
    c.get("Rgb").and_then(Value::as_u64).map(|n| format!("#{:06X}", n & 0xFF_FFFF))
}

fn compact_style(style: &Value) -> Option<Value> {
    let font = style.get("font");
    let fill = style.get("fill");
    let align = style.get("align");
    let get_bool = |o: Option<&Value>, k: &str| o.and_then(|v| v.get(k)).and_then(Value::as_bool).unwrap_or(false);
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


#[cfg(test)]
mod tests {
    use super::*;

    // The execute → read loop the SPA relies on: an edit applied locally is visible
    // in the next read, with no server. Runs natively (rlib) via `cargo test`.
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

    #[test]
    fn helpers_round_trip() {
        assert_eq!(col_label(0), "A");
        assert_eq!(col_label(26), "AA");
        assert_eq!(range_origin("C4"), (3, 2));
        assert_eq!(normalize(".XLSM"), "xlsx");
    }
}
