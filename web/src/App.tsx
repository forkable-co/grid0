import { useCallback, useEffect, useState } from "react";
import {
  ApiError,
  api,
  type CellInfo,
  type CellValue,
  type GridData,
  type Identity,
  type Workbook,
} from "./api";
import { Ribbon } from "./Ribbon";

// The editable viewport grid0 v0 renders/edits. The engine holds far more; this
// is the window the SPA shows until a scrolling canvas lands.
const VIEW_COLS = 8;
const VIEW_ROWS = 30;
const VIEW_RANGE = `A1:${colLabel(VIEW_COLS - 1)}${VIEW_ROWS}`;

function colLabel(n: number): string {
  let s = "";
  let x = n;
  do {
    s = String.fromCharCode(65 + (x % 26)) + s;
    x = Math.floor(x / 26) - 1;
  } while (x >= 0);
  return s;
}

function cellStr(v: CellValue | undefined): string {
  if (v === null || v === undefined) return "";
  return String(v);
}

export function App() {
  const [identity, setIdentity] = useState<Identity | null>(null);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    api
      .me()
      .then(setIdentity)
      .catch(() => setIdentity(null))
      .finally(() => setLoading(false));
  }, []);

  if (loading) return <div className="center muted">Loading…</div>;
  if (!identity) return <Auth onAuthed={setIdentity} />;
  return <Workspace identity={identity} onLogout={() => setIdentity(null)} />;
}

function Auth({ onAuthed }: { onAuthed: (id: Identity) => void }) {
  const [mode, setMode] = useState<"login" | "signup">("login");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [orgName, setOrgName] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  async function submit(e: React.FormEvent) {
    e.preventDefault();
    setBusy(true);
    setError(null);
    try {
      const id =
        mode === "login"
          ? await api.login({ email, password })
          : await api.signup({ email, display_name: displayName, password, org_name: orgName });
      onAuthed(id);
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Something went wrong");
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="center">
      <form className="card" onSubmit={submit}>
        <h1 className="brand">grid0</h1>
        <p className="muted">{mode === "login" ? "Sign in" : "Create your organization"}</p>
        {mode === "signup" && (
          <>
            <input placeholder="Organization name" value={orgName} onChange={(e) => setOrgName(e.target.value)} required />
            <input placeholder="Your name" value={displayName} onChange={(e) => setDisplayName(e.target.value)} required />
          </>
        )}
        <input type="email" placeholder="Email" value={email} onChange={(e) => setEmail(e.target.value)} required />
        <input type="password" placeholder="Password (min 8)" value={password} onChange={(e) => setPassword(e.target.value)} required />
        {error && <div className="error">{error}</div>}
        <button disabled={busy} type="submit">
          {busy ? "…" : mode === "login" ? "Sign in" : "Sign up"}
        </button>
        <button
          type="button"
          className="link"
          onClick={() => {
            setMode(mode === "login" ? "signup" : "login");
            setError(null);
          }}
        >
          {mode === "login" ? "Need an organization? Sign up" : "Have an account? Sign in"}
        </button>
      </form>
    </div>
  );
}

function Workspace({ identity, onLogout }: { identity: Identity; onLogout: () => void }) {
  const [workbooks, setWorkbooks] = useState<Workbook[]>([]);
  const [active, setActive] = useState<Workbook | null>(null);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(() => {
    api.listWorkbooks().then(setWorkbooks).catch((e) => setError(String(e)));
  }, []);

  useEffect(refresh, [refresh]);

  async function create() {
    try {
      const n = workbooks.length + 1;
      const wb = await api.createWorkbook(`Untitled ${n}`);
      refresh();
      setActive(wb);
    } catch (e) {
      setError(String(e));
    }
  }

  async function logout() {
    await api.logout();
    onLogout();
  }

  return (
    <div className="app">
      <header className="topbar">
        <span className="brand">grid0</span>
        <span className="muted small">org {identity.tenant_id.slice(0, 8)}</span>
        <span className="spacer" />
        <button onClick={create}>New workbook</button>
        <button className="link" onClick={logout}>
          Sign out
        </button>
      </header>
      <div className="body">
        <aside className="sidebar">
          <h2 className="small muted">Workbooks</h2>
          {workbooks.length === 0 && <p className="muted small">None yet.</p>}
          <ul>
            {workbooks.map((wb) => (
              <li key={wb.id} className={active?.id === wb.id ? "sel" : ""}>
                <button className="link" onClick={() => setActive(wb)}>
                  {wb.title}
                </button>
                <span className="muted small">
                  {wb.format} · {wb.sheet_count} sheet{wb.sheet_count === 1 ? "" : "s"}
                </span>
              </li>
            ))}
          </ul>
        </aside>
        <main className="gridpane">
          {error && <div className="error">{error}</div>}
          {!active && <p className="muted center">Select or create a workbook.</p>}
          {active && <Sheet key={active.id} workbook={active} onError={setError} />}
        </main>
      </div>
    </div>
  );
}

function Sheet({ workbook, onError }: { workbook: Workbook; onError: (s: string) => void }) {
  const [grid, setGrid] = useState<GridData | null>(null);
  const [version, setVersion] = useState(workbook.version);
  const [editing, setEditing] = useState<{ r: number; c: number } | null>(null);
  const [draft, setDraft] = useState("");
  const [busy, setBusy] = useState(false);
  const [sel, setSel] = useState<{ r: number; c: number }>({ r: 0, c: 0 });
  const [cellInfo, setCellInfo] = useState<CellInfo | null>(null);

  const selRef = `${colLabel(sel.c)}${sel.r + 1}`;

  const load = useCallback(async () => {
    try {
      setGrid(await api.readGrid(workbook.id, 0, VIEW_RANGE));
    } catch (e) {
      onError(String(e));
    }
  }, [workbook.id, onError]);

  const loadCell = useCallback(
    async (ref: string) => {
      try {
        setCellInfo(await api.cellInfo(workbook.id, 0, ref));
      } catch {
        setCellInfo(null);
      }
    },
    [workbook.id],
  );

  useEffect(() => {
    setVersion(workbook.version);
    setSel({ r: 0, c: 0 });
    load();
    loadCell("A1");
  }, [workbook.id, workbook.version, load, loadCell]);

  function select(r: number, c: number) {
    setSel({ r, c });
    loadCell(`${colLabel(c)}${r + 1}`);
  }

  function startEdit(r: number, c: number) {
    setSel({ r, c });
    setDraft(cellStr(grid?.inputs?.[r]?.[c]));
    setEditing({ r, c });
  }

  async function commit(r: number, c: number) {
    setEditing(null);
    const prev = cellStr(grid?.inputs?.[r]?.[c]);
    const ref = `${colLabel(c)}${r + 1}`;
    if (draft === prev) return; // no change
    setBusy(true);
    try {
      const v = await api.setCell(workbook.id, 0, ref, draft, version);
      setVersion(v);
      await load();
      await loadCell(ref);
    } catch (e) {
      onError(e instanceof ApiError ? `${ref}: ${e.message}` : String(e));
    } finally {
      setBusy(false);
    }
  }

  // Run a wired ribbon command against the selected cell (via its `range` param),
  // then refresh the grid + the active-cell state.
  async function runCommand(command: string) {
    setBusy(true);
    try {
      const v = await api.applyCommand(
        workbook.id,
        command,
        { range: selRef },
        version,
      );
      setVersion(v);
      await load();
      await loadCell(selRef);
    } catch (e) {
      onError(e instanceof ApiError ? `${command}: ${e.message}` : String(e));
    } finally {
      setBusy(false);
    }
  }

  const rows = Array.from({ length: VIEW_ROWS });
  const cols = Array.from({ length: VIEW_COLS });

  return (
    <div className="sheetwrap">
      <Ribbon activeCell={selRef} cellInfo={cellInfo} busy={busy} onRun={runCommand} />
      <div className="sheethead">
        <h2>{workbook.title}</h2>
        <span className="muted small">
          {grid?.sheet ?? "…"} · {VIEW_RANGE} {busy && "· saving…"}
        </span>
      </div>
      <div className="gridscroll">
        <table className="sheet">
          <thead>
            <tr>
              <th className="corner" />
              {cols.map((_, c) => (
                <th key={c} className={sel.c === c ? "selhdr" : ""}>
                  {colLabel(c)}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((_, r) => (
              <tr key={r}>
                <th className={`rownum${sel.r === r ? " selhdr" : ""}`}>{r + 1}</th>
                {cols.map((_, c) => {
                  const isEditing = editing?.r === r && editing?.c === c;
                  const isSel = sel.r === r && sel.c === c;
                  return (
                    <td
                      key={c}
                      onClick={() => !isEditing && select(r, c)}
                      onDoubleClick={() => startEdit(r, c)}
                      className={`${isEditing ? "editing" : ""}${isSel ? " selected" : ""}`}
                    >
                      {isEditing ? (
                        <input
                          autoFocus
                          value={draft}
                          onChange={(e) => setDraft(e.target.value)}
                          onBlur={() => commit(r, c)}
                          onKeyDown={(e) => {
                            if (e.key === "Enter") commit(r, c);
                            else if (e.key === "Escape") setEditing(null);
                          }}
                        />
                      ) : (
                        cellStr(grid?.values?.[r]?.[c])
                      )}
                    </td>
                  );
                })}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}
