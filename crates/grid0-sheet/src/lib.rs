//! Shared, engine-only sheet logic for grid0: the format gateway and the
//! `workbook.read` grid / cell read builders, used by both the server
//! (`crates/server/src/commands.rs`) and the client WASM engine
//! (`crates/grid0-wasm`) so the two share one source of truth (ADR 0003).
//!
//! Everything here operates on a `gridcraft_engine::Session` and plain JSON; it
//! pulls in only the engine + serde, so it builds for wasm32 as well as native.

#![forbid(unsafe_code)]

use gridcraft_engine::Session;
use serde_json::{json, Value};

pub mod format;

/// A sheet's cells as a grid, the shape the SPA renders: the **display** text
/// (`values`), the **input** (formula/raw value — `inputs`), a parallel compact
/// **styles** grid, and per-line `colWidths`/`rowHeights` (pixels) + the sheet
/// defaults. `params` may carry `sheet` and `range`. A non-writing read over the
/// engine's `sheet.read` + `cell.get`.
pub fn read_grid(session: &mut Session, params: &Value) -> Result<Value, String> {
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

    let display = session
        .execute_headless("sheet.read", Value::Object(display_params))
        .map_err(|e| e.to_string())?;
    let input = session
        .execute_headless("sheet.read", Value::Object(input_params))
        .map_err(|e| e.to_string())?;

    // A styles grid parallel to the display values — per-cell (`cell.get`), fetched
    // only for non-blank cells so a mostly-empty viewport costs a handful of reads.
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
            let got = session
                .execute_headless("cell.get", json!({ "cell": cell }))
                .map_err(|e| e.to_string())?;
            srow.push(got.get("style").and_then(compact_style).unwrap_or(Value::Null));
        }
        styles.push(Value::Array(srow));
    }

    // Per-line sizes for the window (pixels at 96 dpi — the model's unit, what
    // `home.columnWidth`/`home.rowHeight` take back). Indexed from the range origin.
    let n_rows = value_rows.len() as u32;
    let n_cols = value_rows.iter().filter_map(Value::as_array).map(Vec::len).max().unwrap_or(0) as u32;
    let sheet_name = display.get("sheet").and_then(Value::as_str);
    let (col_widths, row_heights, default_col_width, default_row_height) = match session.active() {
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
        "defaultColWidth": default_col_width,
        "defaultRowHeight": default_row_height,
    }))
}

/// One cell's value/formula/display/style (`cell.get`), for the ribbon's live
/// state. A non-writing read.
pub fn read_cell(session: &mut Session, params: Value) -> Result<Value, String> {
    session.execute_headless("cell.get", params).map_err(|e| e.to_string())
}

/// A sheet's scroll geometry, for the virtual grid (ADR 0004): the used extent
/// (`rows`/`cols` as counts), the pixel defaults, and only the lines whose size
/// DIFFERS from the default (`colWidths`/`rowHeights` as sparse index→px maps).
/// With these the client computes any line's pixel offset — and the total scroll
/// extent — without materialising the whole sheet. `params` may carry `sheet`.
/// A non-writing read.
pub fn read_sizes(session: &mut Session, params: &Value) -> Result<Value, String> {
    let sheet_name = params.get("sheet").and_then(Value::as_str);
    let doc = session.active().ok_or("no workbook open")?;
    let wb = &doc.wb;
    let si = sheet_name
        .and_then(|n| wb.sheet_index(n))
        .unwrap_or_else(|| wb.active_sheet());
    let sh = wb.sheet(si).ok_or("sheet not found")?;
    // Used extent (counts). A blank sheet has no used range → 0×0; the client then
    // falls back to a default viewport-filling extent.
    let (rows, cols) = match sh.used_range() {
        Some(r) => (r.end.row + 1, r.end.col + 1),
        None => (0, 0),
    };
    let dcw = sh.default_col_width.round() as u32;
    let drh = sh.default_row_height.round() as u32;
    // Sparse overrides: scan only the used extent (bounded), emitting lines that
    // differ from the default. A sheet with no resized lines sends empty maps.
    let mut col_over = serde_json::Map::new();
    for c in 0..cols {
        let w = sh.col_width(c).round() as u32;
        if w != dcw {
            col_over.insert(c.to_string(), json!(w));
        }
    }
    let mut row_over = serde_json::Map::new();
    for r in 0..rows {
        let h = sh.row_height(r).round() as u32;
        if h != drh {
            row_over.insert(r.to_string(), json!(h));
        }
    }
    Ok(json!({
        "rows": rows,
        "cols": cols,
        "defaultColWidth": dcw,
        "defaultRowHeight": drh,
        "colWidths": Value::Object(col_over),
        "rowHeights": Value::Object(row_over),
    }))
}

/// The 0-based `(row, col)` of an A1 range's top-left ("A1:H30", "Sheet1!B2", "C4").
pub fn range_origin(range: &str) -> (u32, u32) {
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

/// A column index (0 = A) as its A1 label.
pub fn col_label(mut n: u32) -> String {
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

fn is_blank(v: &Value) -> bool {
    matches!(v, Value::Null) || matches!(v, Value::String(s) if s.is_empty())
}

fn color_hex(c: &Value) -> Option<String> {
    c.get("Rgb").and_then(Value::as_u64).map(|n| format!("#{:06X}", n & 0xFF_FFFF))
}

/// A compact, CSS-ready style for one cell — or `None` when entirely default.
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

    #[test]
    fn a1_helpers_round_trip() {
        assert_eq!(col_label(0), "A");
        assert_eq!(col_label(26), "AA");
        assert_eq!(range_origin("A1:H30"), (0, 0));
        assert_eq!(range_origin("C4"), (3, 2));
        assert_eq!(range_origin("Sheet1!B2:D9"), (1, 1));
    }

    #[test]
    fn read_grid_carries_values_and_sizes() {
        let mut s = Session::new();
        s.new_workbook();
        s.execute("cell.set", json!({ "cell": "A1", "input": "42" })).unwrap();
        let g = read_grid(&mut s, &json!({ "range": "A1:B2" })).unwrap();
        assert_eq!(g["values"][0][0], json!("42"));
        assert_eq!(g["colWidths"].as_array().unwrap().len(), 2);
        assert!(g["defaultRowHeight"].as_u64().unwrap() > 0);
    }

    #[test]
    fn read_sizes_reports_extent_and_sparse_overrides() {
        let mut s = Session::new();
        s.new_workbook();
        // A value at D10 sets the used extent to 10 rows × 4 cols.
        s.execute("cell.set", json!({ "cell": "D10", "input": "x" })).unwrap();
        // Resize a row and a column away from the defaults (the engine applies
        // these to the active cell, A1 → index 0).
        s.execute("home.rowHeight", json!({ "points": 40 })).unwrap();
        s.execute("home.columnWidth", json!({ "chars": 30 })).unwrap();

        let z = read_sizes(&mut s, &json!({})).unwrap();
        assert_eq!(z["rows"], json!(10), "used extent rows");
        assert_eq!(z["cols"], json!(4), "used extent cols");
        let drh = z["defaultRowHeight"].as_u64().unwrap();
        assert!(drh > 0);
        // The sparse maps carry exactly the resized lines, keyed by 0-based index,
        // and the override differs from the default; unresized lines are omitted.
        let rows = z["rowHeights"].as_object().unwrap();
        assert_eq!(rows.len(), 1, "one resized row");
        let (idx, h) = rows.iter().next().unwrap();
        assert!(h.as_u64().unwrap() != drh, "override differs from default");
        assert!(idx.parse::<u32>().unwrap() < 10, "override within the extent");
        assert_eq!(z["colWidths"].as_object().unwrap().len(), 1, "one resized col");
    }
}
