<p align="center">
  <img src=".github/banner.svg" alt="grid0 — spreadsheet" width="100%">
</p>

<p align="center">
  <img src="https://img.shields.io/badge/spreadsheet-16a34a?style=flat-square&labelColor=16a34a" alt="spreadsheet">&nbsp;
  <img src="https://img.shields.io/badge/license-MPL--2.0-2563eb?style=flat-square" alt="MPL-2.0">&nbsp;
  <img src="https://img.shields.io/badge/deploy-self--hosted-16a34a?style=flat-square" alt="self-hosted">&nbsp;
  <img src="https://img.shields.io/badge/stack-Rust%20·%20React%20·%20WASM-475569?style=flat-square" alt="Rust · React · WASM">&nbsp;
  <a href="https://github.com/forkable-co/suite"><img src="https://img.shields.io/badge/%E2%AC%A2%20forkable%20suite-16a34a?style=flat-square&labelColor=0b1020" alt="part of the forkable suite"></a>
</p>

**A multi-tenant, self-hostable web spreadsheet** — [GridCraft](https://github.com/storytold/gridcraft)'s
clean-room Rust calculation engine, driven server-side on the **forkable 0-suite**
platform, with organization management, tenant isolation (Postgres Row-Level
Security) and per-workbook sharing.

grid0 is the spreadsheet sibling of [word0](https://github.com/forkable-co/word0):
same platform, same operating model, a different engine.

> **Status: early bootstrap (v0).** The compliant skeleton is in place — Rust
> backend (auth, org/tenant isolation, ReBAC sharing, the workbook resource, the
> engine command bridge, the xlsx/csv/tsv/html/json format gateway) and a minimal
> React SPA. v0 is **server-authoritative**: the engine runs server-side and every
> edit is a command. A client-side wasm engine and an interactive grid canvas are
> the next slices (see `.agents-this-repo.md`).

## Why

- **No lock-in.** Workbooks import/export as real `.xlsx` (plus CSV/TSV/HTML/JSON);
  the whole app is self-hostable with documented steps.
- **Tenant isolation is structural.** Every tenant table has RLS; the app connects
  as a NOSUPERUSER role so isolation can't be bypassed in code.
- **Per-workbook sharing.** A ReBAC authorizer (`viewer`/`editor`/`owner`, with
  folder inheritance) decides who can view, edit or share each workbook.
- **One command surface.** Every action is a named command against the GridCraft
  engine, drivable by HTTP today and by a CLI / MCP agent surface later.

## Architecture

```
React + Vite SPA  ──HTTP──▶  Axum server  ──▶  GridCraft engine (headless Session)
   (web/)                    (crates/server)        (forkable-co/gridcraft, pinned)
                                  │
                                  ├─ zero-tenant / zero-auth / zero-authz / zero-command (0-libs)
                                  └─ Postgres (RLS, NOSUPERUSER app role)
```

- **Engine** — `forkable-co/gridcraft` (a pinned fork of `storytold/gridcraft`,
  MIT/Apache-2.0). grid0 uses the headless layer only; the egui GUI is dropped.
- **Platform substrate** — `forkable-co/0-libs` crates, git-pinned to one rev.
- **Format gateway** — `crates/server/src/format.rs` maps a format string to the
  engine's `io` codecs.

## Run it locally

```sh
# 1. Postgres with the NOSUPERUSER app role (RLS-enforcing)
docker compose up -d

# 2. Backend
DATABASE_URL=postgres://grid0_app:grid0_app@localhost:5432/grid0 \
  cargo run -p grid0-server

# 3. SPA (dev, proxied to the backend)
cd web && pnpm install && pnpm dev
```

Then open the SPA (Vite prints the URL) or hit the API at `http://127.0.0.1:8099`.
The OpenAPI contract is at `GET /v1/openapi.json` (also `cargo run -p grid0-server -- openapi`).

## Deployment & scaling

Live editing (ADR 0005/0006) makes the backend **stateful**: a warm engine session
and an in-memory live-update channel are held **per `(tenant, workbook)` in one
process**. So the backend must run **single-node** — one replica holds every warm
session and broadcast channel, and both are correct by construction.

Running more than one replica requires **workbook→node edge affinity**: the ingress
must route all requests for a given `/v1/workbooks/{id}/…` to the same backend node
(hash the workbook id). Without it, two clients editing one workbook can land on
different nodes, diverge, and never see each other's live updates. The binary can't
detect its own replica count, so set **`GRID0_MULTINODE=1`** to assert that affinity
is configured — it only makes the startup log say so; it does not add routing. See
`docs/adr/0006-workbook-node-affinity.md`.

## Develop

```sh
cargo clippy --all-targets -- -D warnings   # no warnings
cargo test                                  # unit tests
cargo test -- --ignored                     # RLS integration tier (needs Postgres)
cargo deny check licenses                   # dependency licences
cd web && pnpm build && pnpm typecheck      # SPA
```

See `CONTRIBUTING.md` and `.agents-this-repo.md` for conventions, and `RELEASING.md`
for the release pipeline.

## Licence

grid0 is [MPL-2.0](LICENSE). It depends on permissive (MIT/Apache-2.0) upstreams,
including the GridCraft engine; third-party attribution ships in
`THIRD-PARTY-NOTICES.txt`. `cargo-deny` enforces an MPL-compatible licence
allow-list (no GPL/AGPL).

Maintainer contact: alex@karo.co.nz

## Part of the forkable suite

`grid0` is one piece of the **[forkable suite](https://github.com/forkable-co/suite)** — a self-hostable alternative to Microsoft&nbsp;365 / Google&nbsp;Workspace, built for NGOs and the social sector. One sign-in (Keycloak), one content plane (file0), your server.

[suite](https://github.com/forkable-co/suite) · [gateway](https://github.com/forkable-co/gateway) · [id0](https://github.com/forkable-co/id0) · [file0](https://github.com/forkable-co/file0) · [word0](https://github.com/forkable-co/word0) · [pdf0](https://github.com/forkable-co/pdf0) · [plan0](https://github.com/forkable-co/plan0) · [type0](https://github.com/forkable-co/type0)
