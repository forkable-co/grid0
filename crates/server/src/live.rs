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

use tokio::sync::broadcast;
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

/// A patch broadcast to every client watching a workbook (ADR 0005, Phase 2):
/// the authoritative `version` the workbook is now at after a write. The first
/// cut carries only the version — a watcher re-reads its own viewport off the
/// warm session rather than receiving the changed cells inline; a later slice
/// can attach the changed region once the engine surfaces it.
#[derive(Clone, Copy, Debug)]
pub struct Patch {
    /// The `workbooks.version` the workbook reached with this write.
    pub version: i64,
}

/// How many unread patches a slow watcher may fall behind before it is told to
/// resync. Patches are tiny and watchers coalesce (they re-read current state,
/// not replay each patch), so a shallow buffer is plenty; past it the watcher
/// gets a lag signal and re-reads from scratch.
const CHANNEL_CAPACITY: usize = 64;

/// A per-`(tenant, workbook)` broadcast hub: the live channel each watcher
/// subscribes to and each write publishes a [`Patch`] on. Cloneable (shares one
/// inner map). Keyed exactly like [`LiveStore`], so a channel — like a warm
/// session — never crosses a tenant boundary.
///
/// Senders are created lazily on first [`subscribe`](Self::subscribe) and pruned
/// when a broadcast finds no watchers left, so an idle workbook holds no channel
/// (memory stays bounded by the set of *actively watched* workbooks).
#[derive(Clone, Default)]
pub struct LiveChannels {
    inner: Arc<Mutex<HashMap<Key, broadcast::Sender<Patch>>>>,
}

impl LiveChannels {
    pub fn new() -> Self {
        Self::default()
    }

    /// Subscribe to `key`'s patch stream, creating the channel if this is the
    /// first watcher. The returned receiver yields every [`Patch`] published
    /// after this call; drop it to unsubscribe.
    pub fn subscribe(&self, key: Key) -> broadcast::Receiver<Patch> {
        let mut map = self.lock();
        map.entry(key)
            .or_insert_with(|| broadcast::channel(CHANNEL_CAPACITY).0)
            .subscribe()
    }

    /// Publish `patch` to every watcher of `key`. A send fails only when no
    /// receivers remain; that is the signal the last watcher has gone, so the
    /// channel is pruned (the next watcher recreates it). A workbook with no
    /// watchers costs nothing.
    pub fn broadcast(&self, key: Key, patch: Patch) {
        let mut map = self.lock();
        if let Some(tx) = map.get(&key)
            && tx.send(patch).is_err()
        {
            map.remove(&key);
        }
    }

    /// Number of live channels (test-only introspection).
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.lock().len()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<Key, broadcast::Sender<Patch>>> {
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

    #[tokio::test]
    async fn broadcast_reaches_every_watcher_of_the_key() {
        let chans = LiveChannels::new();
        let k = key();
        let mut a = chans.subscribe(k);
        let mut b = chans.subscribe(k);
        chans.broadcast(k, Patch { version: 7 });
        assert_eq!(a.recv().await.unwrap().version, 7);
        assert_eq!(b.recv().await.unwrap().version, 7);
    }

    #[tokio::test]
    async fn broadcast_is_scoped_to_its_key() {
        let chans = LiveChannels::new();
        let (k1, k2) = (key(), key());
        let mut only_k1 = chans.subscribe(k1);
        chans.subscribe(k2); // a watcher on the other key
        chans.broadcast(k1, Patch { version: 1 });
        assert_eq!(only_k1.recv().await.unwrap().version, 1);
        // k1's watcher sees only k1's patch; nothing from k2 bled in.
        assert!(only_k1.try_recv().is_err());
    }

    #[test]
    fn channel_is_pruned_once_its_last_watcher_leaves() {
        let chans = LiveChannels::new();
        let k = key();
        let rx = chans.subscribe(k);
        assert_eq!(chans.len(), 1);
        drop(rx); // last watcher gone
        // The next broadcast finds no receivers and prunes the dead channel.
        chans.broadcast(k, Patch { version: 1 });
        assert_eq!(chans.len(), 0);
        // Broadcasting to an unknown / already-pruned key is a no-op.
        chans.broadcast(k, Patch { version: 2 });
        assert_eq!(chans.len(), 0);
    }
}
