// Thin typed client for the grid0 API. Session auth rides on the cookie, so every
// request includes credentials. Errors surface the server's shared error shape.
//
// Shapes the server documents come from the OpenAPI contract (`openapi.json`) via
// generated types in `./api/schema` — regenerate with `pnpm gen:api`; a Rust test
// and the build's `gen:api:check` keep both ends in step. Shapes the contract
// doesn't cover (the engine command catalog / outcome, per-cell reads, the
// undo/redo result) stay hand-written below.
import type { components } from "./api/schema";

type Schemas = components["schemas"];

export type Identity = Schemas["AuthResponse"];
export type Workbook = Schemas["WorkbookDto"];
export type CommandMeta = Schemas["CommandMetaDoc"];

// Result of an undo/redo: the new version, whether anything moved, the label of
// the action, and the history flags afterwards.
export interface HistoryResult {
  version: number;
  changed: boolean;
  label?: string;
  can_undo: boolean;
  can_redo: boolean;
}

// One entry of the live GridCraft engine catalog (from `engine.commands`). The
// ribbon drives label/shortcut/enablement from this so they can never drift from
// the engine; `enabled` is computed against the workbook's current state, with a
// human `disabled_reason` when off.
export interface EngineCmd {
  id: string;
  label: string;
  menu: string[];
  shortcut?: string | null;
  shortcut_mac?: string | null;
  params: string;
  enabled: boolean;
  disabled_reason?: string | null;
}

// The honest outcome of running one engine command (see the server's
// `EngineOutcome`). `changed` is the only "it worked as an edit" signal; `ui`
// lists dialogs/panes the desktop app would have shown (dropped in v0); `message`
// carries the engine's own guidance when `ok` is false.
export interface CommandOutcome {
  command: string;
  ok: boolean;
  changed: boolean;
  ui: string[];
  result: unknown;
  message: string | null;
}

export class ApiError extends Error {
  status: number;
  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

// Fired when an authenticated request comes back 401 — i.e. the session is gone
// (the in-memory store was restarted, or the cookie never stuck). The app uses
// this to drop back to the login screen instead of leaving a dead workspace
// where every click silently fails. Auth endpoints are excluded: a failed
// login/signup is reported by the form itself, not a session expiry.
let onUnauthorized: (() => void) | null = null;
export function setUnauthorizedHandler(h: (() => void) | null): void {
  onUnauthorized = h;
}

async function req<T>(method: string, path: string, body?: unknown): Promise<T> {
  const init: RequestInit = { method, credentials: "include" };
  if (body !== undefined) {
    init.headers = { "content-type": "application/json" };
    init.body = JSON.stringify(body);
  }
  const res = await fetch(path, init);
  if (!res.ok) {
    if (res.status === 401 && !path.startsWith("/v1/auth/")) onUnauthorized?.();
    let msg = res.statusText;
    try {
      const j = await res.json();
      msg = (j && (j.message || j.error)) || msg;
    } catch {
      /* non-JSON error body */
    }
    throw new ApiError(res.status, msg);
  }
  if (res.status === 204) return undefined as T;
  const ct = res.headers.get("content-type") || "";
  return (ct.includes("application/json") ? await res.json() : await res.text()) as T;
}

export const api = {
  me: () => req<Identity>("GET", "/v1/auth/me"),
  signup: (b: { email: string; display_name: string; password: string; org_name: string }) =>
    req<Identity>("POST", "/v1/auth/signup", b),
  login: (b: { email: string; password: string }) =>
    req<Identity>("POST", "/v1/auth/login", b),
  logout: () => req<{ ok: boolean }>("POST", "/v1/auth/logout"),

  commands: () => req<CommandMeta[]>("GET", "/v1/commands"),
  listWorkbooks: () => req<Workbook[]>("GET", "/v1/workbooks"),
  createWorkbook: (title: string, format = "xlsx") =>
    req<Workbook>("POST", "/v1/workbooks", { title, format }),
  // Import a spreadsheet file (xlsx/csv/ods/…) as a new workbook. The format is
  // taken from the filename; the raw bytes are the body (not JSON).
  importWorkbook: async (file: File): Promise<Workbook> => {
    const res = await fetch(`/v1/workbooks/import?filename=${encodeURIComponent(file.name)}`, {
      method: "POST",
      credentials: "include",
      headers: { "content-type": "application/octet-stream" },
      body: file,
    });
    if (!res.ok) {
      let msg = res.statusText;
      try {
        const j = await res.json();
        msg = (j && (j.message || j.error)) || msg;
      } catch {
        /* non-JSON error body */
      }
      throw new ApiError(res.status, msg);
    }
    return res.json() as Promise<Workbook>;
  },
  getWorkbook: (id: string) => req<Workbook>("GET", `/v1/workbooks/${id}`),

  // Run a command against a workbook; returns the (possibly bumped) version + result.
  runCommand: (
    id: string,
    command: string,
    params: Record<string, unknown> = {},
    expectedVersion?: number,
  ) =>
    req<{ version: number; result: unknown; can_undo?: boolean; can_redo?: boolean }>(
      "POST",
      `/v1/workbooks/${id}/commands`,
      {
        command,
        params,
        ...(expectedVersion !== undefined ? { expected_version: expectedVersion } : {}),
      },
    ),

  // A sheet's cells as a grid: display text + editable input, over an explicit range.
  readGrid: (id: string, sheet: number, range: string) =>
    api
      .runCommand(id, "workbook.read", { sheet, range })
      .then((r) => r.result as GridData),

  // The engine read-model: sheet names, active sheet, selection, etc.
  inspect: (id: string) =>
    api.runCommand(id, "workbook.inspect", {}).then((r) => r.result as InspectData),

  // Set one cell's input (text, number or =formula); returns the bumped version
  // and the history flags after the edit.
  setCell: (id: string, sheet: number, cell: string, input: string, expectedVersion: number) =>
    api
      .runCommand(
        id,
        "engine.execute",
        { command: "cell.set", params: { sheet, cell, input } },
        expectedVersion,
      )
      .then((r) => ({ version: r.version, canUndo: r.can_undo, canRedo: r.can_redo })),

  // The active cell's value/formula/style, for the ribbon's live state.
  cellInfo: (id: string, sheet: number, cell: string) =>
    api
      .runCommand(id, "workbook.cell", { sheet, cell })
      .then((r) => r.result as CellInfo),

  // The live engine command catalog for this workbook: labels, shortcuts and —
  // crucially — each command's `enabled`/`disabled_reason`, which the ribbon uses
  // to light buttons up instead of a hand-maintained allow-list.
  engineCommands: (id: string) =>
    api.runCommand(id, "engine.commands", {}).then((r) => r.result as EngineCmd[]),

  // Run an engine command against the workbook and return BOTH the (possibly
  // bumped) version and the honest outcome, so the caller can tell a real edit
  // from a dialog-only / no-op / refused command. Self-contained commands carry
  // their target as `range` (plus any picker param), so no selection sync needed.
  runEngine: (
    id: string,
    command: string,
    params: Record<string, unknown>,
    expectedVersion: number,
  ) =>
    api
      .runCommand(id, "engine.execute", { command, params }, expectedVersion)
      .then((r) => ({
        version: r.version,
        outcome: r.result as CommandOutcome,
        canUndo: r.can_undo,
        canRedo: r.can_redo,
      })),

  // Undo / redo the last edit. Both are writes: they bump the version and return
  // the history flags (and `changed: false` when the stack was empty).
  undo: (id: string, expectedVersion: number) =>
    req<HistoryResult>("POST", `/v1/workbooks/${id}/undo`, { expected_version: expectedVersion }),
  redo: (id: string, expectedVersion: number) =>
    req<HistoryResult>("POST", `/v1/workbooks/${id}/redo`, { expected_version: expectedVersion }),

  // The workbook's stored bytes (its original format), to seed the client-side
  // WASM engine (see engine.ts). The format is the workbook's `format` field.
  rawBytes: async (id: string): Promise<Uint8Array> => {
    const res = await fetch(`/v1/workbooks/${id}/raw`, { credentials: "include" });
    if (!res.ok) {
      if (res.status === 401) onUnauthorized?.();
      throw new ApiError(res.status, res.statusText);
    }
    return new Uint8Array(await res.arrayBuffer());
  },

  // Export bytes in a chosen format via the server's codec (the authoritative
  // source when the client engine is stale) — used to write back to a local file.
  exportBytes: async (id: string, format: string): Promise<Uint8Array> => {
    const res = await fetch(`/v1/workbooks/${id}/download?format=${encodeURIComponent(format)}`, {
      credentials: "include",
    });
    if (!res.ok) {
      if (res.status === 401) onUnauthorized?.();
      throw new ApiError(res.status, res.statusText);
    }
    return new Uint8Array(await res.arrayBuffer());
  },
};

export interface CellInfo {
  cell: string;
  value: CellValue;
  text: string;
  formula: string | null;
  style?: CellStyle;
}

// The engine's serialized cell `Style` (externally-tagged enums). Colour is
// `"Auto"` | `{ Rgb: 0xRRGGBB }` | `{ Theme: [i, tint] }`; alignment is `h`/`v`
// (not "horizontal"); underline is a variant name ("Single", "Double", …).
export interface CellStyle {
  font?: {
    name?: string;
    size?: number;
    bold?: boolean;
    italic?: boolean;
    underline?: string;
    strike?: boolean;
    color?: EngineColor;
  };
  fill?: { pattern?: string; fg?: EngineColor; bg?: EngineColor };
  align?: { h?: string; v?: string; wrap?: boolean };
  num_fmt?: unknown;
}

export type EngineColor = "Auto" | { Rgb: number } | { Theme: [number, number] };

export type CellValue = string | number | boolean | null;

// Compact per-cell style for grid rendering (from the server's `compact_style`):
// b=bold, i=italic, s=strike, u=underline; color/fill are #RRGGBB; h is the
// horizontal alignment (lower-case); wrap toggles text wrapping.
export interface CellGridStyle {
  b?: boolean;
  i?: boolean;
  s?: boolean;
  u?: boolean;
  color?: string;
  fill?: string;
  h?: string;
  wrap?: boolean;
}

export interface GridData {
  range: string;
  sheet: string;
  values: CellValue[][];
  inputs: CellValue[][];
  // Parallel to `values`; null where the cell has default styling.
  styles: (CellGridStyle | null)[][];
  // Per-line sizes for the window (pixels), aligned to the range from A1 — one per
  // column / row — plus the sheet defaults for any line past the window.
  colWidths: number[];
  rowHeights: number[];
  defaultColWidth: number;
  defaultRowHeight: number;
}

export interface InspectData {
  sheets: { name: string }[];
  // Index of the engine's active sheet (a sheet op like insert can change it).
  activeSheet?: number;
  selection?: unknown;
}
