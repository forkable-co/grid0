// Typed grid0 API client, generated from the OpenAPI contract.
//
// Every documented endpoint is called through openapi-fetch over the generated
// `./api/schema` types, so each request/response is checked against the
// contract's `paths`: a wrong path, an unknown body/query field or a mismatched
// response shape is a *compile error*. Regenerate the types with `pnpm gen:api`;
// `pnpm typecheck` (run in the build / CI) then holds these call sites to the
// contract — the same way `gen:api:check` holds the types to `openapi.json`.
//
// Session auth rides on the cookie, so every request sends credentials. A 401
// outside the auth endpoints means the session is gone; a middleware fires the
// unauthorized handler so the app drops back to login. Shapes the contract
// deliberately leaves open-ended — the engine command catalog and a command's
// free-form params/result — stay hand-typed below and are cast at the single
// boundary (`runCommand`) where they cross into the typed client. The binary
// endpoints (import/raw/export) aren't JSON, so they stay hand-built fetches.
import createClient, { type Middleware } from "openapi-fetch";
import type { paths, components } from "./api/schema";

type Schemas = components["schemas"];

export type Identity = Schemas["AuthResponse"];
export type Workbook = Schemas["WorkbookDto"];
export type CommandMeta = Schemas["CommandMetaDoc"];
// The undo/redo result is now part of the contract (was hand-written): the new
// version, whether anything moved, the reversed action's label, history flags.
export type HistoryResult = Schemas["HistoryResult"];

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
// (the store was restarted, or the cookie never stuck). The app uses this to drop
// back to the login screen instead of leaving a dead workspace where every click
// silently fails. Auth endpoints are excluded: a failed login/signup is reported
// by the form itself, not a session expiry.
let onUnauthorized: (() => void) | null = null;
export function setUnauthorizedHandler(h: (() => void) | null): void {
  onUnauthorized = h;
}

// openapi-fetch returns `{ data, error, response }` rather than throwing. Convert
// that to the throw-on-failure contract the app relies on: `ApiError(status,
// message)` for any non-2xx (reading the server's shared `{message|error}`
// body), the typed `data` on success.
function unwrap<T>(r: { data?: T; error?: unknown; response: Response }): T {
  if (!r.response.ok) {
    const e = r.error as { message?: string; error?: string } | null;
    throw new ApiError(r.response.status, e?.message || e?.error || r.response.statusText);
  }
  return r.data as T;
}

// A 401 outside the auth endpoints means the session expired: drop to login.
const sessionMiddleware: Middleware = {
  onResponse({ request, response }) {
    if (response.status === 401 && !new URL(request.url).pathname.startsWith("/v1/auth/")) {
      onUnauthorized?.();
    }
  },
};

const client = createClient<paths>({ credentials: "include" });
client.use(sessionMiddleware);

// Run a command against a workbook. The command id, params and result are
// open-ended (the engine catalog is dynamic), so the body is assembled here and
// the result is read by the typed helpers below; the path, `expected_version`
// and `version`/`can_undo`/`can_redo` are all contract-checked.
function runCommand(
  id: string,
  command: string,
  params: Record<string, unknown> = {},
  expectedVersion?: number,
): Promise<Schemas["CommandResult"]> {
  // Dispatched against the server's warm per-(tenant, workbook) editing session
  // (ADR 0005 Phase 1): reads are O(viewport) off an already-parsed engine and
  // edits persist without re-parsing the whole workbook each request. The session
  // auto-opens on the first call; a stale version is a 409 the caller re-reads.
  // Same request/response shape as the stateless `…/commands` path.
  return client
    .POST("/v1/workbooks/{id}/session/run", {
      params: { path: { id } },
      // `params` is free-form JSON (`object` in the contract); cast at this one boundary.
      body: {
        command,
        params,
        ...(expectedVersion !== undefined ? { expected_version: expectedVersion } : {}),
      } as unknown as Schemas["SessionRunReq"],
    })
    .then(unwrap);
}

export const api = {
  me: () => client.GET("/v1/auth/me").then(unwrap),
  signup: (b: Schemas["SignupReq"]) => client.POST("/v1/auth/signup", { body: b }).then(unwrap),
  login: (b: Schemas["LoginReq"]) => client.POST("/v1/auth/login", { body: b }).then(unwrap),
  logout: () => client.POST("/v1/auth/logout").then(unwrap),

  commands: () => client.GET("/v1/commands").then(unwrap),
  listWorkbooks: () => client.GET("/v1/workbooks").then(unwrap),
  createWorkbook: (title: string, format = "xlsx") =>
    client.POST("/v1/workbooks", { body: { title, format } }).then(unwrap),

  // Import a spreadsheet file (xlsx/csv/ods/…) as a new workbook. The raw bytes
  // are the body (octet-stream, not JSON), so this stays a hand-built fetch; the
  // format is taken from the filename.
  importWorkbook: async (file: File): Promise<Workbook> => {
    const res = await fetch(`/v1/workbooks/import?filename=${encodeURIComponent(file.name)}`, {
      method: "POST",
      credentials: "include",
      headers: { "content-type": "application/octet-stream" },
      body: file,
    });
    if (!res.ok) {
      if (res.status === 401) onUnauthorized?.();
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
  getWorkbook: (id: string) =>
    client.GET("/v1/workbooks/{id}", { params: { path: { id } } }).then(unwrap),

  // Write the workbook's current bytes back onto the file0 document it was opened
  // from (edit in place over the content plane). Only valid for a workbook with a
  // `file0_id`; file0 enforces `edit` on the target. A hand-built fetch, like the
  // other `/v1/file0` content-plane calls (not in the typed OpenAPI surface).
  saveToSuite: async (id: string): Promise<void> => {
    const res = await fetch(`/v1/workbooks/${id}/save-to-suite`, {
      method: "POST",
      credentials: "include",
    });
    if (!res.ok) {
      if (res.status === 401) onUnauthorized?.();
      let msg = res.statusText;
      try {
        const j = await res.json();
        msg = (j && (j.message || j.error)) || msg;
      } catch {
        /* non-JSON error body */
      }
      throw new ApiError(res.status, msg);
    }
  },

  // Acquire/refresh the edit lock on the file0 document this workbook was opened
  // from, so a second editor is turned away (409) while this session edits it in
  // place. Heartbeated while open; released by `unlockSuite`.
  lockSuite: async (id: string): Promise<void> => {
    const res = await fetch(`/v1/workbooks/${id}/lock`, {
      method: "POST",
      credentials: "include",
    });
    if (!res.ok) {
      if (res.status === 401) onUnauthorized?.();
      throw new ApiError(res.status, res.statusText);
    }
  },

  // Release the edit lock (idempotent, best-effort — the lease expires on its own).
  unlockSuite: async (id: string): Promise<void> => {
    await fetch(`/v1/workbooks/${id}/lock`, {
      method: "DELETE",
      credentials: "include",
    }).catch(() => {});
  },

  // Run a command against a workbook; returns the (possibly bumped) version + result.
  runCommand,

  // A sheet's cells as a grid: display text + editable input, over an explicit range.
  readGrid: (id: string, sheet: number, range: string) =>
    runCommand(id, "workbook.read", { sheet, range }).then((r) => r.result as unknown as GridData),

  // The engine read-model: sheet names, active sheet, selection, etc.
  inspect: (id: string) =>
    runCommand(id, "workbook.inspect", {}).then((r) => r.result as unknown as InspectData),

  // A sheet's virtual-scroll geometry (used extent + sparse line sizes), for the
  // virtualized grid's offset model.
  sizes: (id: string, sheet: number) =>
    runCommand(id, "workbook.sizes", { sheet }).then((r) => r.result as unknown as SizesData),

  // Drop the server's warm editing session for this workbook (its last write is
  // already persisted). Best-effort — the server also sweeps idle sessions.
  closeSession: (id: string) =>
    client.POST("/v1/workbooks/{id}/session/close", { params: { path: { id } } }).catch(() => {}),

  // Open (or rejoin) the warm editing session, returning its current version.
  // Used to re-base after a live "resync" event (below), when the new version
  // isn't carried in hand.
  openSession: (id: string) =>
    client.POST("/v1/workbooks/{id}/session/open", { params: { path: { id } } }).then(unwrap),

  // Watch a workbook's live patch stream (ADR 0005 Phase 2). Opens an
  // EventSource to the server's SSE endpoint: `onVersion` fires with the new
  // version whenever any writer (a peer, or an undo/redo) moves the workbook, so
  // the client re-reads its viewport; `onResync` fires when this watcher fell
  // behind the channel buffer and should re-read from scratch. Returns a disposer
  // that closes the stream. Same-origin, so the session cookie rides along.
  watchVersions: (
    id: string,
    onVersion: (v: number, region: ChangedRegion | null) => void,
    onResync: () => void,
  ): (() => void) => {
    const es = new EventSource(`/v1/workbooks/${id}/session/events`, { withCredentials: true });
    es.addEventListener("version", (e) => {
      // Each `version` event is `{version, region}` JSON (region `null` = re-read
      // the viewport). A bare number is tolerated for forward/backward safety.
      const raw = (e as MessageEvent).data as string;
      let version = NaN;
      let region: ChangedRegion | null = null;
      try {
        const p = JSON.parse(raw);
        if (typeof p === "number") version = p;
        else {
          version = Number(p.version);
          region = (p.region ?? null) as ChangedRegion | null;
        }
      } catch {
        version = Number(raw);
      }
      if (Number.isFinite(version)) onVersion(version, region);
    });
    es.addEventListener("resync", () => onResync());
    return () => es.close();
  },

  // Set one cell's input (text, number or =formula); returns the bumped version
  // and the history flags after the edit.
  setCell: (id: string, sheet: number, cell: string, input: string, expectedVersion: number) =>
    runCommand(id, "engine.execute", { command: "cell.set", params: { sheet, cell, input } }, expectedVersion)
      // `can_undo`/`can_redo` are omitted on a non-write (contract types them
      // nullable); normalise the absent flag to `undefined` for the UI.
      .then((r) => ({ version: r.version, canUndo: r.can_undo ?? undefined, canRedo: r.can_redo ?? undefined })),

  // The active cell's value/formula/style, for the ribbon's live state.
  cellInfo: (id: string, sheet: number, cell: string) =>
    runCommand(id, "workbook.cell", { sheet, cell }).then((r) => r.result as unknown as CellInfo),

  // The live engine command catalog for this workbook: labels, shortcuts and —
  // crucially — each command's `enabled`/`disabled_reason`, which the ribbon uses
  // to light buttons up instead of a hand-maintained allow-list.
  engineCommands: (id: string) =>
    runCommand(id, "engine.commands", {}).then((r) => r.result as unknown as EngineCmd[]),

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
    runCommand(id, "engine.execute", { command, params }, expectedVersion).then((r) => ({
      version: r.version,
      outcome: r.result as unknown as CommandOutcome,
      canUndo: r.can_undo ?? undefined,
      canRedo: r.can_redo ?? undefined,
    })),

  // Undo / redo the last edit. Both are writes: they bump the version and return
  // the history flags (and `changed: false` when the stack was empty).
  undo: (id: string, expectedVersion: number) =>
    client
      .POST("/v1/workbooks/{id}/undo", { params: { path: { id } }, body: { expected_version: expectedVersion } })
      .then(unwrap),
  redo: (id: string, expectedVersion: number) =>
    client
      .POST("/v1/workbooks/{id}/redo", { params: { path: { id } }, body: { expected_version: expectedVersion } })
      .then(unwrap),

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

// The cells a live write changed (ADR 0005 Phase 2 region-in-patch), carried on a
// `version` SSE event: each entry is a sheet index and a small set of tight A1
// rectangles (`ranges`) whose union covers that sheet's changed cells, so a watcher
// re-reads only those rectangles — disjoint edits stay separate instead of one box
// bridging them. A `null` region (not this type) means "re-read the viewport" — a
// structural or non-cell change.
export type ChangedRegion = { sheets: { sheet: number; ranges: string[] }[] };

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

// A sheet's virtual-scroll geometry (from `workbook.sizes`): the used extent
// (`rows`/`cols` as counts), the pixel defaults, and sparse 0-based index→px
// override maps for the lines that differ from the default.
export interface SizesData {
  rows: number;
  cols: number;
  defaultColWidth: number;
  defaultRowHeight: number;
  colWidths: Record<string, number>;
  rowHeights: Record<string, number>;
}

export interface InspectData {
  sheets: { name: string }[];
  // Index of the engine's active sheet (a sheet op like insert can change it).
  activeSheet?: number;
  selection?: unknown;
}
