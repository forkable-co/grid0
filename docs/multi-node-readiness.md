# Multi-node readiness — audit

- **Status:** Current as of 2026-12-24. grid0 runs **single-node** today
  ([ADR 0006](adr/0006-workbook-node-affinity.md)); this is the per-component audit
  of what a future horizontal scale-out would depend on.
- **Scope:** `crates/server`. Companion to ADR 0005 (stateful read/sync model) and
  ADR 0006 (workbook→node affinity — the *decision*). This doc is the *audit*: a
  sweep for anything that assumes a single process, what is already safe, and the
  short list of work to do before running more than one replica.

## TL;DR

**Nothing in the codebase structurally blocks multi-node.** The design keeps its
source of truth in Postgres and holds only *caches* in process memory. Crucially,
**the write path is a Postgres compare-and-swap**, so multi-node failure modes are
**soft (degraded live UX), never corrupt (lost/overwritten data)**.

Two pieces of in-process state need handling before a second replica:

1. **Warm sessions + broadcast channels** (`live`, `channels`) — the known item,
   solved by **affinity routing** (ADR 0006). Keyed by `(tenant, workbook)`, so
   sticky-by-workbook co-locates them.
2. **`AuthzCache`** — a per-**tenant** permission cache whose invalidation is
   **in-process only**. Affinity does *not* cover it (it is keyed by tenant, not
   workbook). This is the item easy to miss; see [§4](#4-authzcache-the-one-affinity-does-not-cover).

## 1. The test

Affinity (ADR 0006) routes every request for a workbook to one node **by workbook
id**. So the readiness test for any piece of state is:

> Is it authoritative, or a cache? If authoritative, is it in shared storage, or is
> it in process memory keyed by `workbook_id` (which affinity co-locates)? In-memory
> authoritative state keyed by anything **other than** `workbook_id` is the hazard —
> affinity won't save it.

## 2. Component audit

| Component | Where | Backing | Keyed by | Multi-node status |
|---|---|---|---|---|
| HTTP sessions | `routes/mod.rs` (`PostgresStore`) | **Postgres** (`tower_sessions.session`) | — | ✅ Safe — a cookie resolves on any node |
| Workbook bytes + metadata | `store/pg.rs` (`PgStore`) via `WorkbookStore` seam | **Postgres** (`bytea`) | — | ✅ Safe — shared; see [§5](#5-scaling-note-not-a-blocker) for object-store at volume |
| Write / undo / redo | `store/pg.rs` | **Postgres CAS** (`… where id = $ and version = $`) | — | ✅ Safe — DB is the linearization backstop; see [§3](#3-why-failure-is-soft-the-cas-backstop) |
| Warm editing sessions | `live.rs` `LiveStore` (in `AppState.live`) | In-memory cache over the store | `(tenant, workbook)` | ⚠️ Needs **affinity** (ADR 0006); soft failure without it |
| Live broadcast channels | `live.rs` `LiveChannels` (in `AppState.channels`) | In-memory `tokio::broadcast` | `(tenant, workbook)` | ⚠️ Needs **affinity** (ADR 0006); watchers on another node miss patches |
| Permission engines | `authz.rs` `AuthzCache` (in `AppState.authz`) | In-memory cache over Postgres tuples; TTL 5s | **tenant** | ⚠️ Stale **allow** ≤ TTL across nodes — see [§4](#4-authzcache-the-one-affinity-does-not-cover) |
| Session-expiry sweep | `routes/mod.rs` (`continuously_delete_expired`) | Deletes from Postgres | — | ✅ Safe — idempotent; "overlapping sweeps across replicas are harmless" |
| Idle-session sweep | `routes/mod.rs` (`sweep(LIVE_SESSION_TTL)`) | Evicts local warm sessions | per-process | ✅ Safe — "one best-effort … per process"; each node sweeps its own cache |
| Global mutable state | — | — | — | ✅ None — no `static mut` / `OnceCell` / `lazy_static` / process counters (grep clean) |
| Local filesystem state | — | — | — | ✅ None — nothing on disk is a source of truth |

Version numbers come from the **database** (`base + 1`, CAS-guarded), not a
process-local counter — so there is no per-node monotonic sequence to coordinate.

## 3. Why failure is soft — the CAS backstop

`store/pg.rs` writes guard on the row version:

```sql
update … set …, version = $new, updated_at = now()
where id = $id and version = $expected
returning version
```

A miss returns `Written::Conflict` (not an error); undo/redo guard the same way.
This is the real linearization point. So even if affinity is misconfigured and two
nodes each hold a warm session for the **same** workbook, the database serializes
their writes: one commits, the other gets `Conflict`, drops its warm session, and
reloads from the store. **Data is never lost or overwritten.** What degrades is the
*live* experience — divergent warm caches and a flurry of conflict-reloads, plus SSE
watchers on node B never seeing writes broadcast on node A's in-memory channel. That
is exactly the UX that affinity exists to make correct; the point here is that the
blast radius of getting it wrong is UX, not integrity.

## 4. `AuthzCache` — the one affinity does not cover

`AuthzCache` (`authz.rs`) caches a tenant's built permission engine for a short TTL
(`AUTHZ_CACHE_TTL = 5s`, `routes/mod.rs`) so repeated checks don't reload the grant
set. On a grant or revoke, `grant_user` / `revoke_user` call `cache.invalidate(tenant)`
so a share takes effect immediately **— but that invalidation only clears the local
process's map.**

Under multi-node this is the one genuine *correctness* nuance, and it is
security-relevant:

- It is keyed by **tenant**, and a tenant's users are spread across workbooks and
  therefore across nodes. **Workbook affinity does not co-locate it.**
- After a **revoke** on node A, node B's cache still answers **allow** for that
  tenant until its entry ages out — a **stale-allow window of up to the TTL (≤ 5s)**.
  (A stale *deny* is also possible but is a brief annoyance, not a safety issue.)

The 5s TTL already bounds the exposure tightly, so this is low-severity, but it
should be closed deliberately rather than relied on by accident.

**Options, in rough order of preference:**

1. **Cross-node invalidation via Postgres `LISTEN/NOTIFY`.** `grant_user` /
   `revoke_user` `NOTIFY authz_changed, <tenant>`; every node `LISTEN`s and evicts
   that tenant. No new infrastructure (reuses the existing pool), and it makes the
   existing in-process `invalidate` cluster-wide. **Recommended.**
2. **Lean on the TTL.** Accept a ≤5s stale-allow window and document it. Zero code;
   a product/security call, not a default to reach silently.
3. **Drop the cache.** Rebuild the engine per request. Simplest and always correct;
   costs a grant-set reload per authorized call (the cache exists precisely to avoid
   that, so only if the load proves cheap enough).

Estimated effort for option 1: ~half a day plus a test, self-contained in `authz.rs`
and the grant/revoke routes.

## 5. Scaling note (not a blocker)

Workbook bytes live in Postgres `bytea` today (`PgStore`). This is multi-node-safe
(shared), but at volume it bloats the primary. The `WorkbookStore` seam (ADR 0001)
exists so the bytes can move to object storage (S3/GCS) without touching callers.
That is a *scaling* choice independent of node count — do it when workbook size or
count makes the DB the bottleneck, not as a prerequisite for a second replica.

## 6. Pre-multi-node checklist

Before running more than one replica:

- [ ] **Deploy workbook→node affinity** (ADR 0006) — sticky-route `/v1/workbooks/{id}/…`
      by workbook id at the ingress. *Required* for correct live collaboration.
- [ ] **Close the `AuthzCache` cross-node gap** — [§4](#4-authzcache-the-one-affinity-does-not-cover),
      option 1 recommended. *Required* for correct authorization within the TTL window.
- [ ] Confirm `GRID0_MULTINODE=1` is set only once affinity is actually in place (it
      is an operator assertion — the binary only logs a warning, it cannot verify
      routing).
- [ ] *(Scaling, not required)* Consider the object-store `WorkbookStore`
      implementation if DB size is a concern — [§5](#5-scaling-note-not-a-blocker).

Nothing else in `crates/server` carries a single-node assumption.

## References

- [ADR 0005 — document read & sync model](adr/0005-document-read-and-sync-model.md)
- [ADR 0006 — workbook→node affinity](adr/0006-workbook-node-affinity.md)
- [ADR 0001 — document storage](adr/0001-document-storage.md)
