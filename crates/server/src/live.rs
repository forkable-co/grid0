//! In-memory store of live, per-workbook editing sessions (ADR 0005, Phase 1).
//!
//! The stateless command path (`routes::commands`) rebuilds a fresh engine
//! `Session` from the stored bytes on every request — correct, but O(document)
//! per call, and the engine's selection/active-sheet reset each time. This store
//! keeps one warm [`WorkbookCtx`] alive per `(tenant, workbook)` so reads are
//! O(viewport) off an already-parsed session and multi-step edits compound.
//!
//! Each slot tracks the workbook `version` it is synced to. A write re-serializes
//! and persists through the [`crate::store::WorkbookStore`] seam, guarded on that
//! version (optimistic concurrency), and bumps it — so an evicted slot never
//! loses data (save-on-write). Idle slots are swept so memory stays bounded.
//!
//! This is grid0's local implementation of the model word0 already runs
//! (`word0/crates/server/src/live.rs`); forkable-co/0-libs#20 tracks lifting it
//! into a shared `zero-*` crate so the two apps converge rather than fork.

use std::collections::HashMap;
use std::sync::atomic::AtomicI64;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use uuid::Uuid;

use crate::commands::WorkbookCtx;

/// A live session: the shared, warm workbook context and the DB version it is
/// synced to.
#[derive(Clone)]
pub struct Handle {
    pub ctx: Arc<WorkbookCtx>,
    /// The `workbooks.version` this in-memory workbook was last saved at.
    pub version: Arc<AtomicI64>,
}

struct Slot {
    handle: Handle,
    last: Instant,
}

/// Key for a live session: one per workbook within a tenant. The `tenant_id` in
/// the key is what keeps a warm session from ever crossing tenants.
pub type Key = (Uuid, Uuid);

/// A concurrent map of live sessions. Cloneable (shares one inner map).
#[derive(Clone, Default)]
pub struct LiveStore {
    inner: Arc<Mutex<HashMap<Key, Slot>>>,
}

impl LiveStore {
    pub fn new() -> Self {
        Self::default()
    }

    /// The live handle for `key`, if one exists, marking it freshly used.
    pub fn get(&self, key: Key) -> Option<Handle> {
        let mut map = self.lock();
        map.get_mut(&key).map(|s| {
            s.last = Instant::now();
            s.handle.clone()
        })
    }

    /// Get the existing handle, or insert one built from `ctx`/`version`. A
    /// concurrent insert that won the race is preferred (the just-built one is
    /// dropped), so a workbook never has two live sessions.
    pub fn get_or_insert(&self, key: Key, ctx: WorkbookCtx, version: i64) -> Handle {
        let mut map = self.lock();
        let slot = map.entry(key).or_insert_with(|| Slot {
            handle: Handle {
                ctx: Arc::new(ctx),
                version: Arc::new(AtomicI64::new(version)),
            },
            last: Instant::now(),
        });
        slot.last = Instant::now();
        slot.handle.clone()
    }

    /// Drop a live session (on close, or after a write conflict / an undo/redo
    /// moves the stored version out from under it). Absent keys are ignored.
    pub fn remove(&self, key: Key) {
        self.lock().remove(&key);
    }

    /// Evict sessions idle for at least `ttl`. Writes already persist, so eviction
    /// is lossless. Returns how many were removed.
    pub fn sweep(&self, ttl: Duration) -> usize {
        let mut map = self.lock();
        let before = map.len();
        map.retain(|_, s| s.last.elapsed() < ttl);
        before - map.len()
    }

    /// Number of live sessions (test-only introspection).
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Key, Slot>> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::Ordering;

    fn key() -> Key {
        (Uuid::new_v4(), Uuid::new_v4())
    }

    #[test]
    fn get_or_insert_is_idempotent_per_key() {
        let store = LiveStore::new();
        let k = key();
        let a = store.get_or_insert(k, WorkbookCtx::new_blank("xlsx"), 1);
        // A second get_or_insert for the same key returns the SAME warm session,
        // not a new one built from the passed ctx, and keeps the first version.
        let b = store.get_or_insert(k, WorkbookCtx::new_blank("xlsx"), 99);
        assert!(Arc::ptr_eq(&a.ctx, &b.ctx), "same workbook → same live session");
        assert_eq!(b.version.load(Ordering::SeqCst), 1, "kept the first version");
        assert_eq!(store.len(), 1);
    }

    #[test]
    fn get_returns_none_until_inserted_then_the_same_handle() {
        let store = LiveStore::new();
        let k = key();
        assert!(store.get(k).is_none());
        let a = store.get_or_insert(k, WorkbookCtx::new_blank("xlsx"), 3);
        let b = store.get(k).expect("now present");
        assert!(Arc::ptr_eq(&a.ctx, &b.ctx));
    }

    #[test]
    fn remove_drops_the_session() {
        let store = LiveStore::new();
        let k = key();
        store.get_or_insert(k, WorkbookCtx::new_blank("xlsx"), 1);
        store.remove(k);
        assert!(store.is_empty());
        assert!(store.get(k).is_none());
    }

    #[test]
    fn sweep_evicts_only_idle_sessions() {
        let store = LiveStore::new();
        store.get_or_insert(key(), WorkbookCtx::new_blank("xlsx"), 1);
        // Nothing is idle past an hour yet.
        assert_eq!(store.sweep(Duration::from_secs(3600)), 0);
        assert_eq!(store.len(), 1);
        // Everything is idle past zero.
        assert_eq!(store.sweep(Duration::from_secs(0)), 1);
        assert!(store.is_empty());
    }
}
