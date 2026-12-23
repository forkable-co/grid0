# ADR 0006 — Workbook→node affinity for the stateful live backend

- **Status:** Accepted — target deployment architecture; **not yet enforced** (grid0
  runs **single-node** until it is — see *Current state*).
- **Date:** 2026-12-23
- **Deciders:** grid0 maintainers (decision is suite-wide — see *Prior art / converge
  with word0*)
- **Context tags:** architecture, scaling, collaboration, deployment, tenancy, 0-libs

## Context

ADR 0005 made the backend **stateful**: a warm per-`(tenant, workbook)`
`gridcraft_engine::Session` is the single linearization point for a workbook
(`crates/server/src/live.rs` `LiveStore`), and Phase 2 added an **in-memory per-
`(tenant, workbook)` broadcast hub** (`LiveChannels`) that the `…/session/events`
SSE stream reads from. Both the warm session and the channel live **in one process's
memory**.

ADR 0005 flagged the consequence directly: *"a single node holds its sessions;
multi-node needs workbook→instance affinity (sticky routing or a coordinator). Must
be designed before Phase 2."* Phase 2 transport has now merged (#43, #44). This ADR
discharges that obligation.

**The failure if we ignore it.** With more than one backend replica behind an
ordinary round-robin load balancer, two clients editing the **same** workbook can
land on **different** nodes. Each node builds its **own** warm session from the store
and its **own** broadcast channel. The results:

1. **Divergent authoritative state.** Two "single linearization points" for one
   workbook — the thing ADR 0005 exists to prevent. Each node's `write_edit` guards
   on *its own* in-memory version; the store's optimistic guard turns the race into a
   stream of 409s and session drops, not a merge.
2. **No live updates across nodes.** A patch broadcast on node A never reaches a
   watcher subscribed on node B. Collaboration silently does nothing for exactly the
   users it is for.

Neither failure is loud — no crash, no error in the common path — so it violates
**honest state** (`core.md` rule 6) to ship horizontal scaling without this. Hence
the explicit single-node guard below until affinity is deployed.

**Tenancy is unchanged** and orthogonal: affinity is keyed on `(tenant_id,
workbook_id)` exactly like the session and the channel, so a routing decision never
crosses a tenant. Routing by the key is a *locality* decision, not an *authorization*
one — RLS and `zero-authz` still gate every read/write on the node that serves it.

## Decision

**Route every request for a given `(tenant, workbook)` to the same backend node, so
that workbook's warm session and broadcast channel are singular across the cluster.**

- **Primary mechanism: deterministic sticky routing at the edge, keyed on the
  workbook id.** The reverse proxy / ingress hashes the workbook id from the request
  path (`/v1/workbooks/{id}/…`) to a stable backend, so all of a workbook's
  `session/*`, `events`, `commands`, `undo`/`redo` land on one node. No shared runtime
  state, no extra service, self-host stays a single binary. This is the default and
  the only piece needed to go from one node to a small fixed cluster.
- **A node owns a workbook only while it holds the warm session.** Ownership is soft:
  the session is a cache over the durable `WorkbookStore` (ADR 0001), evicted when
  idle (TTL sweep) or on store-version conflict. If affinity moves a workbook to a new
  node (a node leaves, the hash ring changes), the new node simply builds a fresh warm
  session from the store — **correct, because the store is the source of truth**; the
  only cost is a cold parse and a dropped live channel that clients re-subscribe to.
  This is why sticky routing, not distributed session ownership, is enough.
- **Scale-out path (deferred until the fixed-cluster hash outgrows us): a coordinator /
  consistent-hash ring with rebalancing.** A small membership service (or a
  consistent-hash ring the nodes agree on) assigns workbook→node and lets the set of
  nodes change without a full reshuffle. Same contract as sticky routing — one owner
  per workbook — just elastic. Still no shared *document* state; only shared *routing*
  state.

**Rejected: shared external runtime state** (e.g. Redis pub/sub for the broadcast fan-
out, or a shared/offloaded session store) so any node can serve any workbook. It
re-introduces a second linearization surface to keep consistent with the engine,
fights ADR 0005's "the engine is the source of truth," and adds a **hosted dependency
the operator must run** — in tension with **no lock-in** (`core.md` rule 5). Routing,
not shared document state, is the smaller and more honest primitive.

### This is platform plumbing — converge with word0

word0 is identically stateful (warm sessions; and it will grow the same broadcast
layer). The affinity contract — *one node per `(tenant, document)`, keyed on the id in
the path, session is a cache over the durable store* — is the **same** for both apps
and belongs with the shared live-session work (`forkable-co/0-libs#20`): the lifted
`zero-*` crate should document/define the key and ownership model, while the **edge
routing config stays per-deployment** (it is ingress/proxy config, not app code).
Flagged to the word0 side so the two deployments don't diverge.

## Current state (what is true today)

- grid0 **must be deployed single-node** for live editing to be correct. One replica
  holds every warm session and every broadcast channel, so both ADR 0005 invariants
  hold trivially. This is the supported configuration today and the default for
  self-host.
- A process cannot count its own replicas, so the constraint cannot be *enforced* by
  the binary alone — it is **operational**. To make it **honest rather than implicit**,
  the server states its assumption **loudly at startup** and the README documents it:
  - unset (default) → logs that grid0 assumes **single-node** live editing (the safe
    default);
  - `GRID0_MULTINODE=1` → the operator **asserts** workbook→node edge affinity is
    configured; the server logs a `WARN` naming the requirement, so running multiple
    replicas is a deliberate, recorded opt-in rather than a silent divergence.
  *(Startup guard added with this ADR; see the README "Deployment & scaling" note.)*

## Consequences

- **Horizontal scaling is now a routing problem, not a data problem.** Adding nodes
  needs ingress config (hash-by-workbook-id), not a storage or engine rewrite.
- **Self-host stays viable and simple:** one binary, no external broker; the no-lock-in
  promise holds. A single node needs no affinity config at all.
- **Rebalancing is cheap and lossless** because sessions are caches: a workbook moving
  nodes costs a cold parse, never data, and clients transparently re-open the session
  and re-subscribe to the channel.
- **Failure mode is now explicit:** the single-node assumption is logged at every
  startup and documented, so running multi-node is a deliberate, recorded opt-in
  rather than a silent corruption of live edits.
- **Deferred:** the elastic coordinator/hash-ring (only when a fixed hash outgrows the
  deployment); defining the shared affinity key/ownership model in the `0-libs` live
  crate alongside `#20`.
