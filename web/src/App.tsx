import { useCallback, useEffect, useState } from "react";
import { ApiError, api, type Identity, type Workbook } from "./api";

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
  const [grid, setGrid] = useState<string>("");
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(() => {
    api.listWorkbooks().then(setWorkbooks).catch((e) => setError(String(e)));
  }, []);

  useEffect(refresh, [refresh]);

  async function open(wb: Workbook) {
    setActive(wb);
    setGrid("");
    try {
      setGrid(await api.workbookHtml(wb.id));
    } catch (e) {
      setError(String(e));
    }
  }

  async function create() {
    const title = prompt("New workbook title", "Untitled");
    if (!title) return;
    const wb = await api.createWorkbook(title);
    refresh();
    open(wb);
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
                <button className="link" onClick={() => open(wb)}>
                  {wb.title}
                </button>
                <span className="muted small">
                  {wb.format} · {wb.sheet_count} sheet{wb.sheet_count === 1 ? "" : "s"}
                </span>
              </li>
            ))}
          </ul>
        </aside>
        <main className="grid">
          {error && <div className="error">{error}</div>}
          {!active && <p className="muted center">Select or create a workbook.</p>}
          {active && (
            <>
              <h2>{active.title}</h2>
              {grid ? (
                <div className="sheet" dangerouslySetInnerHTML={{ __html: grid }} />
              ) : (
                <p className="muted">Rendering…</p>
              )}
            </>
          )}
        </main>
      </div>
    </div>
  );
}
