# ADR 0005 — Document read & sync model for large, collaborative workbooks

- **Status:** Proposed (architecture; gates the grid-virtualization work in ADR 0004)
- **Date:** 2026-12-23
- **Deciders:** grid0 maintainers
- **Context tags:** architecture, scaling, collaboration, tenancy, engine, storage

## Context

Three properties are being asked of grid0 — **large** workbooks, **collaborative**
(multi-writer) editing, across **multiple tenants** — and they expose the limits of
the v0 model, which was deliberately the simplest correct thing:

1. **Server: whole-document, per-request, stateless.** Every command/read rebuilds a
   *fresh* headless `gridcraft_engine::Session` from the full stored bytes
   (`WorkbookCtx::open` in `commands.rs`), then drops it. Cost is **O(document)** on
   *every* request — fine for small sheets, a hard ceiling for large ones.
2. **Client: whole-document copy.** The WASM hybrid (ADR 0003) seeds the browser with
   the **entire** workbook bytes and parses them, so edits apply instantly. Large
   document ⇒ large download + parse + memory, independent of how little is on screen.
3. **Concurrency: single-writer optimistic.** Writes carry `expected_version`; a
   stale version is a `409` and the client re-seeds the whole document. There is **no
   live multi-writer path** — `localStale` + full re-seed is a single-user,
   multi-tab safety net, not collaboration.

**Tenancy is already structural and stays so.** Every read/write is a `view`/`edit`-
gated, RLS-scoped command inside a per-tenant transaction; a workbook belongs to
**exactly one tenant** (`tenant_id` + RLS). "Collaboratively edited **across multiple
orgs/tenants**" is therefore *not supported by the data model* today: one workbook ≠
many tenants. Cross-tenant co-editing would be a tenancy-model change (shared objects
spanning tenants), far larger than anything here, and is **out of scope** for this
ADR — within-tenant multi-user collaboration (the `zero-authz` ReBAC grants already
allow shared `edit`) is what we design for.

**Why this gates the grid work (ADR 0004).** Grid virtualization reads the viewport,
not the whole sheet. *Which seam it reads from* is decided here: if we stay on
"whole-document client copy" the grid virtualizes against the WASM engine; if we move
to server-side viewport reads + incremental patches, it virtualizes against that.
Building the grid rewrite before this is settled risks coupling it to a read model we
replace.

## Decision

Adopt, as the target architecture (phased, not all at once):

1. **Read model — a persistent per-workbook engine session in front of the existing
   byte store, serving viewport (paged) reads.** Keep the `WorkbookStore`/`PgStore`
   bytea store as the durable source of truth (no storage-model rewrite). Add a
   **server-side session cache**: a live `Session` keyed by `(tenant_id,
   workbook_id)`, built from the bytes once and kept warm, LRU-evicted. Reads become
   **O(viewport)** instead of O(document); the grid asks for the range it shows.
2. **Sync model — server-authoritative command stream with delta broadcast.** The
   persistent session is the **single linearization point** per workbook. A client
   sends the *same commands it already sends* (`engine.execute …`); the server
   applies each to the one authoritative session (copy-on-write already yields the
   changed-region signal), persists, and **broadcasts the resulting patch** (changed
   cells/version) over a live channel (WebSocket/SSE) to the other viewers, who apply
   it to their local engine or just re-read the affected viewport. Server order is the
   truth → **last-writer-wins at command granularity**; `expected_version` relaxes
   from a hard `409` to a soft hint once a live channel exists.
3. **Keep the WASM engine (ADR 0003) for instant local edits, but make the full-
   document seed optional.** For small/medium docs, seed-and-edit-locally as today.
   For large docs, the client hydrates lazily (viewport reads from the warm server
   session) and still applies edits locally to the loaded region; the server
   reconciles via the patch stream. ADR 0003's whole-doc seed is a *small-document
   optimization*, not the universal path.
4. **Reject CRDT.** The GridCraft engine is a formula/calc model, **not** a CRDT;
   merging concurrent edits as a CRDT would either mean replacing the engine (huge) or
   layering a value-level CRDT that discards formula/dependency semantics on merge.
   Server-authoritative linearization reuses the engine we already have and keeps
   calc correct.

### Tenancy within this model

The session cache key and every live-channel subscription are **tenant-scoped**: the
cache is keyed by `(tenant_id, workbook_id)`, each subscriber is authorized with
`view` and each command with `edit`, and every store hit stays inside
`begin_tenant`/RLS. A warm session or a broadcast channel is **per workbook, inside
one tenant** — it introduces no cross-tenant path. Cross-tenant co-editing stays out
of scope (see Context).

## Options considered

**Read model**

- **A. Whole-document per request (status quo).** Simplest, stateless, scales
  horizontally trivially. O(document) per request — rejected for "large."
- **B. Persistent session cache + viewport reads (chosen).** Amortizes parse; reads
  are O(viewport); store and engine-as-truth unchanged. Cost: the **backend becomes
  stateful** (session lifecycle, memory, and workbook→instance affinity), the main
  trade. Also provides the serialization point collaboration needs — the two
  decisions reinforce.
- **C. Server-side cellular/columnar storage** (cells as DB rows or a chunked format,
  viewport = a chunk query). Scales reads *and* persistence, but re-implements the
  engine's model in the store, fights "the engine is the source of truth," and is a
  large migration. Deferred; revisit only if B's in-memory sessions can't hold the
  largest target documents.

**Sync model**

- **A. Optimistic + full re-seed (status quo).** Correct single-writer; no live
  collaboration — rejected for "collaborative."
- **B. Server-authoritative command stream + patch broadcast (chosen).** Reuses the
  command surface and copy-on-write change signal; server order keeps calc
  deterministic; needs a transport and the persistent session as linearization point.
- **C. CRDT / peer merge.** Best offline/concurrent story, worst fit for a
  formula engine — rejected (see Decision §4).

## Phasing

- **Phase 1 — viewport reads on a warm session.** Add the `(tenant_id, workbook_id)`
  session cache + a viewport/paged read (`workbook.read` already takes an arbitrary
  range; add a `sizes`/extent read). Single-writer still. This alone removes the
  large-document read ceiling and is what **unblocks ADR 0004** (the grid virtualizes
  against viewport reads from the warm session). No transport yet.
- **Phase 2 — live channel + patch broadcast.** Add the WebSocket/SSE transport and
  per-workbook broadcast; clients apply patches; relax `expected_version` to a hint.
  This is live collaboration.
- **Phase 3 — large-document client hydration.** Make the WASM full-seed optional;
  lazy viewport hydration for documents past a size threshold.
- **Deferred / separate:** cellular storage (option C) only if in-memory sessions hit
  a wall; cross-tenant sharing only if the product calls for it (tenancy-model work).

## Consequences

- **The backend becomes stateful** (warm per-workbook sessions) — the single biggest
  shift. Self-hosting stays viable: a single node holds its sessions; multi-node needs
  **workbook→instance affinity** (sticky routing or a coordinator) so one workbook has
  one linearization point. This must be designed, not assumed, before Phase 2.
- **Large documents:** reads become O(viewport); the client no longer must hold the
  whole document. The dominant cost moves from per-request parse to **resident session
  memory**, bounded by the LRU/eviction policy.
- **Collaboration:** correctness comes from server linear order over the real engine —
  no merge heuristics, calc stays exact. The price is the transport and the affinity
  requirement above.
- **ADR 0004 is unblocked and correctly coupled:** the grid virtualizes against the
  viewport-read seam from Phase 1, not the whole-doc WASM copy.
- **ADR 0003 (client WASM) is amended, not revoked:** instant local editing stays; the
  *whole-document seed* becomes a small-document optimization with a lazy-hydration
  alternative for large docs.
- **Tenancy unchanged:** per-tenant RLS, per-workbook authz, and a session/channel key
  that never spans tenants. Cross-tenant co-editing remains explicitly out of scope.
