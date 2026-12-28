//! Pluggable workbook backing store (ADR 0001).
//!
//! The server operates on workbook *bytes* through this trait, never on a
//! concrete store. Today the only implementation is [`pg::PgStore`] — the
//! Postgres `bytea` rows that hold workbooks — but the trait is the seam that
//! cloud and local stores will implement: object storage (S3/Azure/MinIO),
//! SharePoint/OneDrive (Graph), Google Drive, Nextcloud (WebDAV), or a local file
//! handed in by the client.
//!
//! Authorization (can this user view it?) is the caller's responsibility, above
//! the store; the store enforces only tenant isolation (RLS).
//!
//! The trait grows `create`/`delete` and is a candidate to move to 0-libs
//! (`zero-docstore`) so every 0-suite app shares one store seam. `version` is an
//! `i64` while Postgres is the only store; it becomes an opaque `Rev` when a cloud
//! store needs to carry an ETag instead.

pub mod pg;

use async_trait::async_trait;
use uuid::Uuid;

use crate::error::Result;

/// A workbook's stored bytes plus the metadata byte consumers need.
pub struct StoredWorkbook {
    pub title: String,
    /// The gateway format id the bytes are in (`xlsx`, `csv`, …).
    pub format: String,
    pub bytes: Vec<u8>,
    /// Optimistic-concurrency version.
    pub version: i64,
    /// The file0 document this was opened from (content-plane origin), or `None`
    /// for a workbook created or imported directly in grid0. Lets the save path
    /// write back to file0 — see `crate::file0`.
    pub file0_id: Option<Uuid>,
}

/// New bytes to persist for a workbook, plus the metadata stored alongside them.
pub struct WorkbookBody<'a> {
    pub bytes: &'a [u8],
    /// Number of sheets in the workbook (a cheap size signal, the
    /// spreadsheet analogue of a word count).
    pub sheet_count: i32,
    /// The version to store. Becomes caller-opaque when `version` generalises to
    /// `Rev` and a cloud store assigns its own (ETag).
    pub version: i64,
}

/// Outcome of a guarded [`WorkbookStore::write`].
pub enum Written {
    /// Persisted; the new stored version.
    Ok(i64),
    /// The stored version no longer matched `expected` — another writer moved it
    /// first. Not an error: the caller resyncs (a stateless write returns 409).
    Conflict,
}

/// The most snapshots kept on a workbook's undo stack; older ones are dropped as
/// new edits arrive, so history is bounded (undo depth, like any editor).
pub const HISTORY_CAP: i64 = 50;

/// The pre-edit snapshot to push onto the undo stack when persisting an edit: the
/// bytes as they were, and the label of the command about to change them (so the
/// UI can name what an undo would reverse).
pub struct UndoSnapshot<'a> {
    pub bytes: &'a [u8],
    pub sheet_count: i32,
    pub label: &'a str,
}

/// Whether a workbook currently has anything to undo / redo (drives the buttons).
#[derive(Clone, Copy)]
pub struct HistoryFlags {
    pub can_undo: bool,
    pub can_redo: bool,
}

/// Outcome of an [`WorkbookStore::undo`] / [`WorkbookStore::redo`].
pub enum HistoryMove {
    /// A snapshot was restored: the new stored version, the label of the action
    /// moved, and the history flags afterwards.
    Ok {
        version: i64,
        label: String,
        flags: HistoryFlags,
    },
    /// The stack was empty — nothing to undo/redo. The unchanged version + flags.
    Empty { version: i64, flags: HistoryFlags },
    /// `expected` no longer matched the stored version (a concurrent write).
    Conflict,
}

/// One workbook's metadata, without its bytes (for list/metadata endpoints).
pub struct WorkbookSummary {
    pub id: Uuid,
    pub title: String,
    pub format: String,
    pub byte_len: i32,
    pub sheet_count: i32,
    /// `created_at` rendered as text (`YYYY-MM-DD HH:MM:SS…`), as the API returns it.
    pub created_at: String,
    pub version: i64,
    /// Whether the workbook has undo / redo history available (for the buttons).
    pub can_undo: bool,
    pub can_redo: bool,
    /// The file0 document this was opened from (content-plane origin), or `None`.
    /// The SPA shows "Save to suite" only when it is set.
    pub file0_id: Option<Uuid>,
}

/// A backing store for workbook bytes, addressed by tenant + workbook id. The
/// server never knows which store it is talking to.
#[async_trait]
pub trait WorkbookStore: Send + Sync {
    /// The workbook's bytes + metadata, or `None` if it does not exist in the
    /// caller's tenant.
    async fn read(&self, tenant: Uuid, id: Uuid) -> Result<Option<StoredWorkbook>>;

    /// One workbook's metadata (no bytes), or `None` if it does not exist in the
    /// caller's tenant.
    async fn head(&self, tenant: Uuid, id: Uuid) -> Result<Option<WorkbookSummary>>;

    /// Every workbook in the tenant, newest first (RLS-scoped). Per-workbook
    /// authorization filtering is the caller's job.
    async fn list(&self, tenant: Uuid) -> Result<Vec<WorkbookSummary>>;

    /// Persist an edit and record it for undo, in one transaction: an optimistic
    /// write guarded on `expected` (returns [`Written::Conflict`], not an error,
    /// when another writer moved it first) that — only if the write lands — pushes
    /// `undo` (the pre-edit snapshot) onto the undo stack, clears the redo stack (a
    /// new edit invalidates redo), and trims the undo stack to [`HISTORY_CAP`]. The
    /// caller authorizes the write above the store.
    async fn write_edit(
        &self,
        tenant: Uuid,
        id: Uuid,
        body: WorkbookBody<'_>,
        expected: i64,
        undo: UndoSnapshot<'_>,
    ) -> Result<Written>;

    /// Undo the last edit: pop the undo stack's top snapshot, push the current
    /// state onto the redo stack, and restore the snapshot as the live workbook
    /// (bumping `version`) — all in one transaction, guarded on `expected`.
    async fn undo(&self, tenant: Uuid, id: Uuid, expected: Option<i64>) -> Result<HistoryMove>;

    /// Redo the last undone edit: the mirror of [`undo`] over the redo stack.
    async fn redo(&self, tenant: Uuid, id: Uuid, expected: Option<i64>) -> Result<HistoryMove>;
}
