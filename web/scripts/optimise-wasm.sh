#!/usr/bin/env bash
# Shrink the built wasm for release: strip the debug/name + producers sections.
# Uses wasm-opt from the `binaryen` devDependency if present, else one on PATH; a
# no-op (with a note) if neither is available, so the build never hard-depends on
# it. Run after build-wasm.sh, before `vite build`.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
wasm="$here/src/wasm/grid0_wasm_bg.wasm"
opt="$here/node_modules/.bin/wasm-opt"
[ -x "$opt" ] || opt="$(command -v wasm-opt || true)"
if [ -z "$opt" ]; then echo "wasm-opt not found; skipping (module ships unoptimised)"; exit 0; fi
"$opt" "$wasm" -O --strip-debug --strip-producers -o "$wasm"
echo "optimised: $(du -h "$wasm" | cut -f1)"
