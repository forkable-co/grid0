//! Workbook-format gateway — the single place that maps a format string to the
//! engine's `io` codecs. The logic now lives in the shared `grid0-sheet` crate
//! (so the client WASM engine shares it, ADR 0003); this is a re-export so the
//! rest of the server keeps using `crate::format::…` unchanged.

pub use grid0_sheet::format::*;
