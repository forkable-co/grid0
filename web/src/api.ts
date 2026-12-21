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
  runCommand: (id: string, command: string, params: Record<string, unknown> = {}) =>
    req<{ version: number; result: unknown }>("POST", `/v1/workbooks/${id}/commands`, {
      command,
      params,
    }),

  // Convenience: the server-rendered HTML grid for the active sheet.
  workbookHtml: (id: string) =>
    api
      .runCommand(id, "workbook.html", {})
      .then((r) => (r.result as { html: string }).html),
};
