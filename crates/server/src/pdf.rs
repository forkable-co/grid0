//! Workbook → PDF rendering, server-side.
//!
//! Mirrors GridCraft's own PDF export (File › Export › PDF): the engine's `print`
//! module paginates each sheet like Excel and draws it — cells, text, borders,
//! charts, images, shapes and sparklines — into a PDF with `gridcraft-pdf`.
//!
//! PDF is an **export-only** format: it does not round-trip back into the workbook
//! model, so it lives here rather than in the [`crate::format`] gateway's io-codec
//! set (which is the importable/round-trippable set). Rendering is pure and
//! filesystem-free — no path is handed to the engine, so the `&Z` path header
//! renders empty and no linked image is read from disk.

use gridcraft_engine::cmd::print::{PrintOptions, layouts, render_pdf};
use gridcraft_engine::model::Workbook;

/// The MIME type PDF bytes are served as.
pub const CONTENT_TYPE: &str = "application/pdf";

/// Render the whole workbook to PDF bytes — every sheet, each honouring its own
/// Page Setup. `title` names the document (PDF metadata and the `&F` header field).
///
/// `Err` carries a short reason (e.g. a chart too large to draw within the engine's
/// budget); the bytes are a complete PDF 1.7 document on success.
pub fn render(wb: &Workbook, title: &str) -> Result<Vec<u8>, String> {
    let opts = PrintOptions {
        all_sheets: true,
        ranges: Vec::new(),
        fit_to_page: None,
    };
    let lays = layouts(wb, &opts);
    render_pdf(wb, &lays, title, "")
        .map(|pdf| pdf.bytes)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use gridcraft_engine::Session;

    /// A workbook rendered to PDF is a well-formed PDF document — it starts with
    /// the `%PDF` signature, ends with `%%EOF`, and is non-trivial in size. This
    /// is the whole point of the server-side export: turning the headless
    /// workbook into a shareable document with no window and no filesystem.
    #[test]
    fn renders_a_workbook_to_a_pdf_document() {
        let mut session = Session::new();
        session.new_workbook();
        let wb = session.active().expect("a workbook is open").wb.clone();

        let bytes = render(&wb, "Test").expect("render succeeds");
        assert!(bytes.starts_with(b"%PDF"), "has the PDF signature");
        assert!(
            bytes.windows(5).any(|w| w == b"%%EOF"),
            "is terminated with %%EOF"
        );
        assert!(bytes.len() > 400, "a real PDF, not a stub (got {} bytes)", bytes.len());
    }
}
