# ADR 0002 — Undo/redo as a server-side snapshot history

- **Status:** Accepted
- **Date:** 2026-12-22
- **Deciders:** grid0 maintainers
- **Context tags:** editing, storage, tenancy

## Context

v0 is **stateful-per-request**: every edit builds a fresh `gridcraft_engine::Session`
from the stored workbook bytes, runs one command, and saves the result
(`routes/commands.rs`). The engine *has* an undo stack, but it lives on that
Session and is discarded with it — so engine-side undo is empty on the next
request. Undo/redo therefore has to be owned by the server, and it must survive a
process restart and work across the several server instances a request may hit, so
it cannot live in process memory.

Two shapes were considered:

1. **Command log** — persist each command and rebuild state by replaying all but
   the last. Smaller per-step storage, but needs deterministic replay (or inverse
   commands), is sensitive to engine-version drift, and is O(history) to undo.
2. **Snapshot history** — persist the workbook *bytes* before each edit; undo
   restores the previous snapshot. Bytes are already the unit of storage and the
   optimistic-concurrency token already guards them, so this reuses the existing
   machinery; the cost is storage (a full blob per step).

## Decision

Keep a **server-side snapshot history** of workbook bytes, in a new
`workbook_history` table (migration 0006), modelled as two stacks per workbook
(`redo = false` undo stack, `redo = true` redo stack). A normal edit pushes the
pre-edit snapshot onto the undo stack, clears the redo stack, and trims the undo
stack to a cap (`HISTORY_CAP = 50`). Undo/redo move one snapshot between the stacks
and swap it with the live workbook, bumping `version` — all in one transaction,
guarded on the same optimistic `expected_version` as any write
(`store::WorkbookStore::{write_edit,undo,redo}`, `PgStore::history_move`). The table
carries the same RLS policy as `workbooks`. Exposed as
`POST /v1/workbooks/{id}/{undo,redo}`; `can_undo`/`can_redo` ride on the workbook
metadata and command responses so the UI can enable the buttons.

## Consequences

- **Simple and correct now.** No replay, no inverse commands, no engine-version
  coupling; undo is O(1). History persists across restarts and instances because
  it is in Postgres under RLS.
- **Storage cost.** A full blob per undo step, capped at 50 — bounded, but heavier
  than a command log for large workbooks. A later slice may switch to a
  command-log or delta history (the store seam hides the choice), or hang undo off
  the client-side WASM engine once that lands (see the deferred slices).
- **Depth is bounded**, like any editor's undo — edits past the cap drop the
  oldest snapshot rather than growing without limit.
