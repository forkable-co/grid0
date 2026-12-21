// Thin typed client for the grid0 API. Session auth rides on the cookie, so every
// request includes credentials. Errors surface the server's shared error shape.

export interface Identity {
  user_id: string;
  tenant_id: string;
}

export interface Workbook {
  id: string;
  title: string;
  format: string;
  byte_len: number;
  sheet_count: number;
  created_at: string;
  version: number;
}

export interface CommandMeta {
  id: string;
  summary: string;
  params: string;
  writes: boolean;
  risk: string;
}

export class ApiError extends Error {
  status: number;
  constructor(status: number, message: string) {
    super(message);
    this.status = status;
  }
}

async function req<T>(method: string, path: string, body?: unknown): Promise<T> {
  const init: RequestInit = { method, credentials: "include" };
  if (body !== undefined) {
    init.headers = { "content-type": "application/json" };
    init.body = JSON.stringify(body);
  }
  const res = await fetch(path, init);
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
  getWorkbook: (id: string) => req<Workbook>("GET", `/v1/workbooks/${id}`),

  // Run a command against a workbook; returns the (possibly bumped) version + result.
  runCommand: (
    id: string,
    command: string,
    params: Record<string, unknown> = {},
    expectedVersion?: number,
  ) =>
    req<{ version: number; result: unknown }>("POST", `/v1/workbooks/${id}/commands`, {
      command,
      params,
      ...(expectedVersion !== undefined ? { expected_version: expectedVersion } : {}),
    }),

  // A sheet's cells as a grid: display text + editable input, over an explicit range.
  readGrid: (id: string, sheet: number, range: string) =>
    api
      .runCommand(id, "workbook.read", { sheet, range })
      .then((r) => r.result as GridData),

  // The engine read-model: sheet names, active sheet, selection, etc.
  inspect: (id: string) =>
    api.runCommand(id, "workbook.inspect", {}).then((r) => r.result as InspectData),

  // Set one cell's input (text, number or =formula); returns the bumped version.
  setCell: (id: string, sheet: number, cell: string, input: string, expectedVersion: number) =>
    api
      .runCommand(
        id,
        "engine.execute",
        { command: "cell.set", params: { sheet, cell, input } },
        expectedVersion,
      )
      .then((r) => r.version),

  // The active cell's value/formula/style, for the ribbon's live state.
  cellInfo: (id: string, sheet: number, cell: string) =>
    api
      .runCommand(id, "workbook.cell", { sheet, cell })
      .then((r) => r.result as CellInfo),

  // Run a formatting command against a range (default: one cell). Self-contained
  // commands only (they carry their target as `range`), so no engine selection
  // sync is needed. Returns the bumped version.
  applyCommand: (
    id: string,
    command: string,
    params: Record<string, unknown>,
    expectedVersion: number,
  ) =>
    api
      .runCommand(id, "engine.execute", { command, params }, expectedVersion)
      .then((r) => r.version),
};

export interface CellInfo {
  cell: string;
  value: CellValue;
  text: string;
  formula: string | null;
  style?: {
    font?: { bold?: boolean; italic?: boolean; underline?: string; strike?: boolean };
    align?: { horizontal?: string | null };
    num_fmt?: unknown;
  };
}

export type CellValue = string | number | boolean | null;

export interface GridData {
  range: string;
  sheet: string;
  values: CellValue[][];
  inputs: CellValue[][];
}

export interface InspectData {
  sheets: { name: string }[];
  selection?: unknown;
}
