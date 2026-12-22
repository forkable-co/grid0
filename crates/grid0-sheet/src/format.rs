//! Workbook-format gateway: read/write a GridCraft [`Workbook`] in any of grid0's
//! supported file formats, so the server is the single place that knows how each
//! format maps to the engine's workbook model.
//!
//! Everything goes through the engine's `io` module (`gridcraft_engine::io`),
//! which GridCraft's desktop app uses for file open/save. The rest of the server
//! works only in terms of the model + a format string: upload imports once, a
//! command run edits the model, and downloads/exports serialise to whatever the
//! caller asks for.
//!
//! Import understands more formats than export: `.xls`, `.xlsb`, `.ods` and SYLK
//! are import-only upstream (the engine returns an error on save), so export is
//! restricted to the round-trippable set (`xlsx`, `csv`, `tsv`, `json`, `html`).

use gridcraft_engine::io::{self, FileKind};
use gridcraft_engine::model::Workbook;

/// The canonical storage/identity format when none is given.
pub const DEFAULT_FORMAT: &str = "xlsx";

/// Normalise a format/extension token: no leading dot, lower-case, common aliases
/// collapsed to the canonical token the engine and this module use.
pub fn normalize(ext: &str) -> String {
    let e = ext.trim().trim_start_matches('.').to_ascii_lowercase();
    match e.as_str() {
        "xlsm" | "xltx" | "xltm" => "xlsx".to_string(),
        "htm" => "html".to_string(),
        "tab" => "tsv".to_string(),
        _ => e,
    }
}

/// The [`FileKind`] a normalised format maps to, via the engine's own extension
/// detection; `None` if the engine does not recognise it.
fn file_kind(format: &str) -> Option<FileKind> {
    FileKind::from_path(&format!("workbook.{}", normalize(format)))
}

/// Whether grid0 can import a workbook in this format.
pub fn is_supported(ext: &str) -> bool {
    file_kind(ext).is_some()
}

/// Whether grid0 can export (save) to this format. A subset of the importable
/// formats — the engine saves only these.
pub fn is_exportable(ext: &str) -> bool {
    matches!(
        file_kind(ext),
        Some(FileKind::Xlsx | FileKind::Csv | FileKind::Tsv | FileKind::Json | FileKind::Html)
    )
}

/// The format a file name implies, normalised; `None` if it has no (supported)
/// extension.
pub fn detect_from_filename(name: &str) -> Option<String> {
    let ext = name.rsplit_once('.').map(|(_, e)| e)?;
    is_supported(ext).then(|| normalize(ext))
}

/// Parse `bytes` in `format` into the engine model. `Err` carries a short reason.
/// Open warnings (e.g. an unsupported feature degraded on import) are discarded
/// here; the workbook is still usable.
pub fn read(format: &str, bytes: &[u8]) -> Result<Workbook, String> {
    let name = format!("workbook.{}", normalize(format));
    io::open_bytes(&name, bytes)
        .map(|(wb, _warnings)| wb)
        .map_err(|e| format!("could not open workbook: {e}"))
}

/// Serialise `wb` to `format`. `Err` carries a short reason. Lossy formats (csv,
/// tsv, html) keep only the active sheet's values — that is the format's nature,
/// not an error.
pub fn write(format: &str, wb: &Workbook) -> Result<Vec<u8>, String> {
    let f = normalize(format);
    let kind = file_kind(&f).ok_or_else(|| format!("unsupported format: {f}"))?;
    io::save_bytes_as(wb, &format!("workbook.{f}"), kind).map_err(|e| e.to_string())
}

/// The MIME type to serve a given format's bytes as.
pub fn content_type(format: &str) -> &'static str {
    match normalize(format).as_str() {
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "xls" => "application/vnd.ms-excel",
        "xlsb" => "application/vnd.ms-excel.sheet.binary.macroEnabled.12",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        "csv" => "text/csv; charset=utf-8",
        "tsv" => "text/tab-separated-values; charset=utf-8",
        "html" => "text/html; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xlsx_is_default_and_supported() {
        assert!(is_supported("xlsx"));
        assert!(is_supported(".XLSX"));
        assert!(is_exportable("xlsx"));
        assert_eq!(normalize(".Xlsm"), "xlsx");
        assert_eq!(normalize("TAB"), "tsv");
    }

    #[test]
    fn detect_from_filename_reads_extension() {
        assert_eq!(detect_from_filename("data.csv").as_deref(), Some("csv"));
        assert_eq!(detect_from_filename("Book.XLSX").as_deref(), Some("xlsx"));
        assert_eq!(detect_from_filename("no-extension"), None);
        assert_eq!(detect_from_filename("archive.zip"), None);
    }

    #[test]
    fn import_only_formats_are_not_exportable() {
        // ODS/XLS/XLSB import upstream but do not save; export must refuse them so
        // a download never silently produces a file the engine can't actually write.
        assert!(is_supported("ods"));
        assert!(!is_exportable("ods"));
        assert!(!is_exportable("xls"));
    }

}
