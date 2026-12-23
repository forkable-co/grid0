//! grid0's live-session and patch-channel types.
//!
//! The warm per-`(tenant, workbook)` session cache and the per-workbook patch
//! broadcast are the shared [`zero_live`] plumbing (forkable-co/0-libs), here
//! specialised over grid0's engine context ([`WorkbookCtx`]) and patch
//! ([`Patch`]). grid0 keeps the app-side halves: the [`crate::store::WorkbookStore`]
//! seam + save-on-write (in [`crate::routes::session`]), authz/RLS, and the SSE
//! transport layered over the channel.
//!
//! This was grid0's own `live.rs` until the model was lifted to `0-libs`
//! (forkable-co/0-libs#20) so grid0 and word0 converge instead of forking.

use crate::commands::WorkbookCtx;
use serde::{Deserialize, Serialize};

/// A live session handle: the shared, warm [`WorkbookCtx`] and the
/// `workbooks.version` it is synced to. The session/channel key is
/// `(tenant_id, workbook_id)` (`zero_live::Key`); its `tenant_id` keeps a session
/// or a broadcast from ever crossing a tenant boundary.
pub type Handle = zero_live::Handle<WorkbookCtx>;

/// Warm per-`(tenant, workbook)` editing sessions (ADR 0005, Phase 1): reads are
/// O(viewport) off an already-parsed engine and multi-step edits compound, with
/// save-on-write (owned by `routes::session`) and an idle sweeper bounding memory.
pub type LiveStore = zero_live::LiveStore<WorkbookCtx>;

/// Per-`(tenant, workbook)` live patch channels (ADR 0005, Phase 2): a write
/// publishes the new version here and every watcher of that workbook (the
/// `…/session/events` SSE stream) re-reads its viewport.
pub type LiveChannels = zero_live::LiveChannels<Patch>;

/// A patch broadcast to every client watching a workbook: the authoritative
/// `version` the workbook reached after a write, and — when the write was a plain
/// cell edit — the `region` of cells that changed, so a watcher re-reads only the
/// affected cells within its viewport instead of its whole band. `region` is
/// `None` when the change cannot be pinned to cell rectangles (a structural edit, a
/// sheet's non-cell state, or an undo/redo): the watcher then re-reads its viewport
/// exactly as before — the conservative default that never under-reports.
#[derive(Clone, Debug)]
pub struct Patch {
    /// The `workbooks.version` the workbook reached with this write.
    pub version: i64,
    /// The cells this write changed, when they can be pinned precisely; else `None`.
    pub region: Option<ChangedRegion>,
}

/// The cells a write changed, grouped by sheet. Only emitted when no sheet was
/// added, removed or reordered and every changed sheet differs *only* in its cells
/// (so the cell diff is a complete account); otherwise the broadcast carries `None`
/// and watchers re-read their viewport. Serialized into the `version` SSE event and
/// (as `region`) into the `engine.execute` result it is derived from.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ChangedRegion {
    pub sheets: Vec<SheetRegion>,
}

/// One sheet's changed cells, as a small set of tight A1 rectangles (`ranges`) whose
/// union covers every changed cell. The server clusters the changed cells so that
/// disjoint edits (e.g. a recalc down a column plus a stray summary cell) are two
/// tight rectangles rather than one bounding box bridging them; a watcher re-reads
/// each rectangle (∩ its viewport). A superset is always safe — merging only grows
/// rectangles — so clustering never under-reports. `sheet` is the 0-based sheet index
/// a client reads by (valid because `region` is suppressed whenever sheets are
/// reordered).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SheetRegion {
    pub sheet: usize,
    pub ranges: Vec<String>,
}
