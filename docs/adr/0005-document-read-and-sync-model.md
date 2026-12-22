# ADR 0005 — Document read & sync model for large, collaborative workbooks

- **Status:** Proposed (platform architecture; gates the grid-virtualization work in ADR 0004)
- **Date:** 2026-12-23
- **Deciders:** grid0 maintainers (decision is suite-wide — see *Prior art*)
- **Context tags:** architecture, scaling, collaboration, tenancy, engine, storage, 0-libs

## Context

Three properties are being asked of grid0 — **large** workbooks, **collaborative**
(multi-writer) editing, across **multiple tenants** — and they expose the limits of
the v0 model, which was deliberately the simplest correct thing:

1. **Server: whole-document, per-request, stateless.** Every command/read rebuilds a
   *fresh* headless `gridcraft_engine::Session` from the full stored bytes
   (`WorkbookCtx::open` in `commands.rs`), then drops it. Cost is **O(document)** on
   *every* request — fine for small sheets, a hard ceiling for large ones.
2. **Client: whole-document copy.** The WASM hybrid (ADR 0003) seeds the browser with
   the **entire** workbook bytes and parses them. Large document ⇒ large download +
   parse + memory, independent of how little is on screen.
3. **Concurrency: single-writer optimistic.** Writes carry `expected_version`; a
   stale version is a `409` and the client re-seeds the whole document. There is **no
   live multi-writer path**.

**Tenancy is structural and stays so.** Every read/write is a `view`/`edit`-gated,
RLS-scoped command inside a per-tenant transaction; a workbook belongs to **exactly
one tenant**. "Collaboratively edited **across multiple orgs/tenants**" is *not*
supported by the data model (one workbook ≠ many tenants) and is **out of scope** —
within-tenant multi-user collaboration (the `zero-authz` ReBAC grants already allow
shared `edit`) is what we design for. Cross-tenant sharing would be a tenancy-model
change, far larger than this.

**Why this gates the grid work (ADR 0004).** Grid virtualization reads the viewport,
not the whole sheet. *Which seam it reads from* is decided here — the whole-document
WASM copy, or server-side viewport reads off a warm session. Building the grid rewrite
before this is settled risks coupling it to a read model we replace.

**This is not a grid0-local decision.** It is the same decision word0 (the sibling
word processor on this platform) already faced — and largely answered. So it belongs
at the **platform / `0-libs`** level, not re-invented per app.

## Prior art

**word0 already runs the read-model half of this.** `word0/crates/server/src/live.rs`
is a **live-session store**: a concurrent map of warm engine sessions, **one per
`(tenant, document)`**, with **save-on-write** (write-behind, so eviction is
lossless), an **idle sweeper** (TTL eviction), and a **cached layout** so repeated
reads are cheap (merged as word0 #88, #95, #96/#97). That is exactly the warm-session
+ write-behind read model below — **proven in-suite, not speculative.** grid0 is the
one *behind*: it still rebuilds a session per request. word0 has **not** built the
multi-writer half: there is **no realtime transport**, and its own tests note "two
editors share one caret" — the warm session is for *latency*, not concurrency.

**How Google and Microsoft architect it** — both land on **server-authoritative
ordering + stateful document servers + region loading + a persistent connection**,
which is the direction below:

- **Google Sheets/Docs:** the server holds the authoritative model; **Operational
  Transformation (OT)** linearizes concurrent edits (Docs is famously OT, **not**
  CRDT). Clients hold the loaded region and stream ops over a persistent channel;
  large grids load **by region/viewport**. Document servers are stateful, with
  affinity.
- **Microsoft (Excel Online / Fluid Framework):** **Fluid** uses a central
  **total-order broadcast** sequencer — clients apply optimistically, then reconcile
  against the server-assigned order. Again **server-authoritative ordering**, a
  stateful sequencer per document, not peer CRDT.

Two lessons carry straight into the decision: **(a)** the statefulness this ADR
introduces is the *cost of admission* for real-time collaboration — the giants pay it
too; there is no stateless path. **(b)** They resolve concurrency with **OT /
total-order sequencing**, letting concurrent edits both survive — finer than naive
last-writer-wins, and still not peer CRDT. A formula engine especially wants a single
authoritative order.

## Decision

Adopt, as the target **platform** architecture (phased, not all at once):

1. **Read model — a shared, warm per-`(tenant, workbook)` engine session in front of
   the existing byte store, serving viewport (paged) reads.** Do **not** re-invent it:
   **lift word0's `live.rs` live-session model into `0-libs`** (a `zero-*` crate) and
   have grid0 and word0 both consume it; app-specific glue (which engine, which store)
   stays in the app via the shared crate's ports. The `WorkbookStore`/`PgStore` bytea
   store remains the durable source of truth (no storage-model rewrite). Reads become
   **O(viewport)**; the grid asks for the range it shows. **This is the half that
   unblocks ADR 0004.**
2. **Sync model — server-authoritative command stream with delta broadcast, resolved
   by OT / total order.** The warm session is the **single linearization point** per
   workbook. Clients send the *same commands they already send*; the server applies
   each to the authoritative session (copy-on-write yields the changed region),
   persists, and **broadcasts the patch** over a live channel (WebSocket/SSE); other
   clients apply it or re-read the affected viewport. Concurrency is resolved by the
   server's order — adopt **OT / total-order sequencing** (the Google/Microsoft
   pattern) so concurrent edits survive, rather than coarse last-writer-wins. This,
   too, should be **shared platform plumbing**, since word0 needs the identical thing.
3. **Keep the WASM engine (ADR 0003) for instant local edits; make the full-document
   seed optional.** Small/medium docs seed-and-edit-locally as today; large docs
   hydrate lazily from the warm session's viewport reads and still apply edits locally
   to the loaded region, reconciled via the patch stream. The whole-doc seed becomes a
   *small-document optimization*.
4. **Converge with word0; don't fork.** grid0 adopts the shared live-session crate
   rather than growing a parallel implementation. **Reject CRDT** (the engine is a
   formula/calc model; peer-merge would break calc semantics — and neither Google nor
   Microsoft uses it for the core).

### Tenancy within this model

The session-cache key and every live-channel subscription are **tenant-scoped**:
keyed by `(tenant_id, workbook_id)`, each subscriber authorized with `view` and each
command with `edit`, every store hit inside `begin_tenant`/RLS. A warm session or a
broadcast channel is **per workbook, inside one tenant** — no cross-tenant path.
Cross-tenant co-editing stays out of scope.

## Options considered

**Read model**

- **A. Whole-document per request (status quo).** Simplest, stateless, scales
  horizontally trivially. O(document) per request — rejected for "large."
- **B. Warm `(tenant, workbook)` session cache + viewport reads (chosen; shared via
  0-libs).** Amortizes parse; reads O(viewport); store and engine-as-truth unchanged;
  **already proven in word0.** Cost: the **backend becomes stateful** (session
  lifecycle, memory, workbook→instance affinity) — the main trade, and the industry
  norm. Provides the serialization point collaboration needs.
- **C. Server-side cellular/columnar storage** (cells as DB rows / chunks; viewport =
  a chunk query). Scales reads *and* persistence, but re-implements the engine's model
  in the store, fights "the engine is the source of truth," and is a large migration.
  Deferred; revisit only if warm sessions can't hold the largest target documents.

**Sync model**

- **A. Optimistic + full re-seed (status quo).** Correct single-writer; no live
  collaboration — rejected for "collaborative."
- **B. Server-authoritative command stream + patch broadcast, OT / total order
  (chosen).** Reuses the command surface + copy-on-write signal; server order keeps
  calc deterministic and lets concurrent edits survive; needs a transport and the warm
  session as linearization point. Matches Google (OT) and Microsoft Fluid (total
  order).
- **C. CRDT / peer merge.** Best offline story, worst fit for a formula engine; not
  used by the incumbents for the core — rejected.

## Phasing

- **Phase 1 — shared warm-session read model + viewport reads.** Extract word0's
  `live.rs` into `0-libs`; grid0 adopts it; add the `sizes`/extent read; `workbook.read`
  already takes an arbitrary range. Single-writer still. **This removes the large-doc
  read ceiling and unblocks ADR 0004.** No transport yet. Lowest-regret step; it
  mainly brings grid0 up to word0's existing bar.
- **Phase 2 — live channel + patch broadcast + OT/total order.** The platform
  collaboration layer (transport, per-workbook broadcast, concurrent-edit resolution);
  relax `expected_version` to a hint. Built once, shared by word0 + grid0.
- **Phase 3 — large-document client hydration.** Make the WASM full-seed optional;
  lazy viewport hydration past a size threshold.
- **Deferred / separate:** cellular storage (C) only if warm sessions hit a wall;
  cross-tenant sharing only if the product calls for it (tenancy-model work).

## Consequences

- **The backend becomes stateful** (warm per-workbook sessions) — the single biggest
  shift, and the *industry cost of admission* for real-time collaboration. Self-host
  stays viable: a single node holds its sessions; multi-node needs **workbook→instance
  affinity** (sticky routing or a coordinator). Must be designed before Phase 2.
- **Shared plumbing, not two implementations.** Lifting `live.rs` to `0-libs` is itself
  a `0-libs` change (its own PR, `versioning.md`); it stops word0 and grid0 diverging
  and is the suite's whole premise. Flagged to the word0 side.
- **Large documents:** reads become O(viewport); the client no longer must hold the
  whole document. Dominant cost moves from per-request parse to **resident session
  memory**, bounded by the eviction policy.
- **Collaboration:** correctness comes from server linear order over the real engine
  (OT/total order) — no CRDT merge heuristics, calc stays exact.
- **ADR 0004 is unblocked and correctly coupled:** the grid virtualizes against the
  viewport-read seam from Phase 1.
- **ADR 0003 (client WASM) is amended, not revoked:** instant local editing stays; the
  whole-document seed becomes a small-document optimization with lazy hydration for
  large docs.
- **Tenancy unchanged:** per-tenant RLS, per-workbook authz, a session/channel key that
  never spans tenants; cross-tenant co-editing out of scope.
