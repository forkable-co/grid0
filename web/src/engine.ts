// Client-side engine: the SAME GridCraft engine the server runs, compiled to WASM
// (crates/grid0-wasm), so an edit applies and the grid re-reads locally with no
// server round-trip. The server stays the source of truth — it runs the same
// command stream for persistence/export — so the two never diverge (ADR 0003).
//
// Loaded lazily and once; if the wasm fails to load, callers fall back to the
// server-authoritative path (nothing here throws into the edit path).

import init, { Editor } from "./wasm/grid0_wasm.js";
import wasmUrl from "./wasm/grid0_wasm_bg.wasm?url";
import type { CommandOutcome, GridData, SizesData } from "./api";

let ready: Promise<void> | null = null;

/** Download + instantiate the engine once (streaming compile). Safe to call
 *  repeatedly; rejects if the wasm can't load. */
export function initEngine(): Promise<void> {
  if (!ready) ready = init({ module_or_path: wasmUrl }).then(() => undefined);
  return ready;
}

/**
 * One document's client-side engine: `load` seeds it from the workbook's stored
 * bytes; `execute` applies a command (the same id/params sent to the server) and
 * `read` returns the grid — both local and instant. A failure anywhere leaves
 * `ready` false so callers fall back to the server.
 */
export class ClientEngine {
  private editor: Editor | null = null;
  /** Bumped per load so a late async load can't clobber a newer one. */
  private token = 0;
  ready = false;

  /** Load (or re-seed) the document from its stored bytes in `format`. Returns
   *  false if the engine is unavailable (callers keep using the server). */
  async load(format: string, bytes: Uint8Array): Promise<boolean> {
    const mine = ++this.token;
    try {
      await initEngine();
    } catch {
      return false;
    }
    if (mine !== this.token) return false; // a newer load started
    this.editor?.free();
    try {
      this.editor = Editor.fromBytes(format, bytes);
    } catch {
      this.editor = null;
      this.ready = false;
      return false;
    }
    this.ready = true;
    return true;
  }

  /** Apply one engine command locally (same id/params as the server). Returns the
   *  honest outcome, or null if the engine isn't ready / the call failed. */
  execute(command: string, params: unknown): CommandOutcome | null {
    if (!this.editor) return null;
    try {
      return JSON.parse(this.editor.execute(command, JSON.stringify(params ?? {}))) as CommandOutcome;
    } catch {
      return null;
    }
  }

  /** A sheet's virtual-scroll geometry locally (same shape as `workbook.sizes`). */
  sizes(sheet: number): SizesData | null {
    if (!this.editor || !this.ready) return null;
    try {
      return JSON.parse(this.editor.sizes(JSON.stringify({ sheet }))) as SizesData;
    } catch {
      return null;
    }
  }

  /** Read a sheet's grid locally (same shape as `workbook.read`). */
  read(sheet: number, range: string): GridData | null {
    if (!this.editor) return null;
    try {
      return JSON.parse(this.editor.read(JSON.stringify({ sheet, range }))) as GridData;
    } catch {
      return null;
    }
  }

  /** Serialise the current workbook to `format` bytes locally (client-side export /
   *  save to disk). Returns null if the engine isn't ready or the format can't be
   *  written, so callers fall back to the server's export endpoint. */
  serialize(format: string): Uint8Array | null {
    if (!this.editor) return null;
    try {
      return this.editor.serialize(format);
    } catch {
      return null;
    }
  }

  free(): void {
    this.editor?.free();
    this.editor = null;
    this.ready = false;
  }
}
