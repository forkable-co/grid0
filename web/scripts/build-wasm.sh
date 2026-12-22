#!/usr/bin/env bash
# Build grid0's client-side engine (crates/grid0-wasm) to a wasm-bindgen package
# the SPA imports. Output lands in web/src/wasm/ (a git-ignored build artifact).
#
# Requires the wasm32-unknown-unknown target and the wasm-bindgen CLI at the
# version pinned in crates/grid0-wasm/Cargo.toml (0.2.127). wasm-opt (binaryen)
# shrinks the module when present (see optimise-wasm.sh); without it the build
# still works, just larger.
#
# Not yet wired into `pnpm build` — the SPA integration and CI toolchain land in
# Phase 1 (ADR 0003). Run manually: `bash web/scripts/build-wasm.sh`.
set -euo pipefail

here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"   # web/
crate="$here/../crates/grid0-wasm"
out="$here/src/wasm"
wasm="$crate/target/wasm32-unknown-unknown/release/grid0_wasm.wasm"

echo "building grid0-wasm (release, wasm32)…"
( cd "$crate" && cargo build --release --target wasm32-unknown-unknown )

echo "generating bindings → $out"
rm -rf "$out"
wasm-bindgen "$wasm" --out-dir "$out" --target web

echo "done: $(du -h "$out/grid0_wasm_bg.wasm" | cut -f1) wasm (run optimise-wasm.sh for release)"
