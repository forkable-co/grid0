# ADR 0003 — Client-side WASM engine for instant editing

- **Status:** Accepted (Phase 0 spike)
- **Date:** 2026-12-22
- **Deciders:** grid0 maintainers
- **Context tags:** editing, engine, wasm, performance

## Context

v0 is server-authoritative: every edit is an `engine.execute` against a fresh
headless `gridcraft_engine::Session` rebuilt from the stored bytes per request
(`crates/server/src/commands.rs`). Correct and simple, but every keystroke is a
network round-trip, so editing is as slow as the link.

The sibling app **word0** solved the same problem on its `wasm-hybrid` work
(ADR 0001): the **same** engine that runs on the server is compiled to WebAssembly
and run in the browser, so edits apply locally and instantly, with the server
still the persistence/export authority. grid0 follows that approach.

What makes it safe: client and server run the **identical engine and command
stream**, so applying `cell.set`/`home.*`/`range.setValues` locally yields exactly
what the server would; the server reconciles later and they never diverge.

## Decision

Add **`crates/grid0-wasm`** — a `cdylib` (its own workspace, excluded from the
server build, like `word0-wasm`) that wraps the same `gridcraft-engine::Session`
grid0 drives server-side, compiled to `wasm32-unknown-unknown` and consumed by the
SPA. It exposes a wasm-bindgen `Editor` whose methods mirror the server's command
surface **shape-for-shape**, so results are interchangeable:

- `fromBytes(format, bytes)` — a Session from stored workbook bytes (`io::open_bytes`).
- `rev` — the workbook `Arc`-identity change signal (the server's `changed` test).
- `execute(command, paramsJson) → {ok, changed, result, ui, message}` — one engine
  command, the same honest outcome `run_engine` returns.
- `read(paramsJson) → GridData` — the `workbook.read` grid (values/inputs/styles/
  colWidths/…), the same JSON the SPA already renders.
- `cell` / `commands` — ribbon live-state and catalog.
- `serialize(format) → bytes` — save (offline local-file save; client-side export).

**Hybrid edit flow (per edit):** apply locally via the `Editor` → the grid re-reads
from the local engine (instant) → send the same command to the server to persist +
bump `version` (today's path) → on a 409/divergence, re-seed the client from the
server's bytes. If the wasm fails to load, the SPA falls back to the current
server-only path — nothing in the edit path throws.

**Grid-specific simplification vs word0:** grid0 renders the grid as React/DOM from
`workbook.read` data, so there is **no page rasteriser, font bundle, font-parity
gate or canvas** (word0 needs those because it rasterises pages). grid0's wasm is
engine + a thin JSON wrapper — smaller, and the only fallback gate is "did the wasm
load / did the local command succeed."

## Phasing

- **Phase 0 (this spike):** stand up `grid0-wasm` (`fromBytes`/`execute`/`read`),
  compile to wasm32, load it in the SPA behind a flag, prove one `cell.set` applies
  locally. Confirms engine wasm-compat and measures bundle size — everything else
  gates on this.
- **Phase 1:** route all grid edits through the client engine for instant updates;
  keep server persistence + conflict re-seed; serve ribbon/cell state locally.
  **Factor the server's command bridge (`run_engine` + the read/cell/grid builders
  in `commands.rs`) into a crate shared by the server and `grid0-wasm`**, so the two
  surfaces stay one source of truth rather than a copy.
- **Phase 2:** File System Access open/save via `serialize()` → fully-offline local
  files (word0 #98/#99).
- **Phase 3 (only if needed):** an interactive canvas, should the DOM grid not keep
  up at scale — likely unnecessary since grid0 does not rasterise.

## Consequences

- **Instant editing** without a per-keystroke round-trip; the server stays the
  authority, so correctness is unchanged.
- **Build cost:** the SPA build gains a wasm step (`wasm32` target, `wasm-bindgen`,
  `wasm-opt`), as word0's does. The module is the engine (calc/model/formula/io) —
  no fonts/rasteriser — so far smaller than word0's ~52 MB; measured in Phase 0.
- **Compat:** the engine already uses `web-time` (wasm-safe clock) and the upstream
  repo ships `apps/gridcraft-web` (the engine compiled to wasm for its egui web
  build), so wasm support is expected. grid0 carries no dependency patches; if the
  pdf/chart path (`gridcraft-pdf` → krilla) does not build for wasm, Phase 0 either
  pins a wasm-safe krilla (as word0 does) or feature-gates export out of the wasm
  build. The wasm `Editor` needs the model/calc/formula/io codecs, not PDF/chart
  rasterisation.
- **Duplication (temporary):** Phase 0 reimplements a minimal command bridge in
  `grid0-wasm`; Phase 1 removes that by sharing one bridge crate.
