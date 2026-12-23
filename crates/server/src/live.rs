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
/// `version` the workbook reached after a write. The first cut carries only the
/// version — a watcher re-reads its own viewport off the warm session rather than
/// receiving the changed cells inline; a later slice can attach the changed region
/// once the engine surfaces it.
#[derive(Clone, Copy, Debug)]
pub struct Patch {
    /// The `workbooks.version` the workbook reached with this write.
    pub version: i64,
}
