import { useCallback, useEffect, useRef, useState } from "react";
import type { CSSProperties, MouseEvent as ReactMouseEvent } from "react";
import {
  ApiError,
  api,
  setUnauthorizedHandler,
  type CellGridStyle,
  type CellInfo,
  type CellValue,
  type EngineCmd,
  type GridData,
  type Identity,
  type Workbook,
} from "./api";
import { Ribbon } from "./Ribbon";
import { ClientEngine } from "./engine";

// The grid loads a window starting at A1 and grows it lazily as you scroll (or
// arrow past the edge), up to a cap. True cell virtualization is a later slice;
// this already lets you reach far beyond the old fixed 8×30.
const INIT_ROWS = 40;
const INIT_COLS = 18;
const MAX_ROWS = 500;
const MAX_COLS = 52; // through column AZ
const GROW_ROWS = 40;
const GROW_COLS = 12;
const EDGE_PX = 240; // grow once the scroll comes within this of the far edge
const ROWNUM_W = 44; // width of the row-number gutter (px)
const MIN_COL_W = 24; // smallest a column can be dragged to (px)
const MIN_ROW_H = 16; // smallest a row can be dragged to (px)

// A live column/row resize drag.
interface Resize {
  kind: "col" | "row";
  index: number;
  size: number;
}

// An open header context menu: its screen position and the line it acts on.
interface HeaderMenu {
  x: number;
  y: number;
  kind: "col" | "row";
  index: number;
}

function viewRange(rows: number, cols: number): string {
  return `A1:${colLabel(cols - 1)}${rows}`;
}

// Formats the workbook can export to (the round-trippable set). Saved client-side
// via the WASM engine when it is live, else via the server's download endpoint.
const EXPORT_FORMATS = ["xlsx", "csv", "tsv", "json", "html"] as const;

// MIME type per export format, for the File System Access save dialog's filter.
const EXPORT_MIME: Record<string, string> = {
  xlsx: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
  csv: "text/csv",
  tsv: "text/tab-separated-values",
  json: "application/json",
  html: "text/html",
};

// File System Access API's showSaveFilePicker (not on `Window` in TS's DOM lib, and
// absent in Firefox/Safari). Reuses the built-in FileSystemFileHandle type.
type SaveFilePicker = (options?: {
  suggestedName?: string;
  types?: { description?: string; accept: Record<string, string[]> }[];
}) => Promise<FileSystemFileHandle>;

// File System Access API's showOpenFilePicker (same caveats as SaveFilePicker).
type OpenFilePicker = (options?: {
  types?: { description?: string; accept: Record<string, string[]> }[];
  multiple?: boolean;
}) => Promise<FileSystemFileHandle[]>;

// Extensions the engine can import, for the Open dialog's filter and the <input>.
const IMPORT_EXTS = [".xlsx", ".xls", ".xlsb", ".xlsm", ".ods", ".csv", ".tsv", ".json", ".html"];

// Copy bytes into a fresh, plain ArrayBuffer — wasm's Uint8Array is backed by
// ArrayBufferLike (possibly shared), which the Blob / File System Access APIs reject.
function toArrayBuffer(bytes: Uint8Array): ArrayBuffer {
  const ab = new ArrayBuffer(bytes.byteLength);
  new Uint8Array(ab).set(bytes);
  return ab;
}

// A filename's export format, or null when it isn't one grid0 can write back.
function extFormat(name: string): string | null {
  const dot = name.lastIndexOf(".");
  if (dot < 0) return null;
  const ext = name.slice(dot + 1).toLowerCase();
  return (EXPORT_FORMATS as readonly string[]).includes(ext) ? ext : null;
}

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

// A block of cell inputs as TSV (tab-separated columns, newline-separated rows),
// the shape spreadsheets exchange through the OS clipboard. A cell containing a
// tab, newline or quote is double-quoted with "" escaping, matching how Excel /
// Sheets quote such cells — so a multi-line cell round-trips.
function blockToTSV(block: CellValue[][]): string {
  return block
    .map((row) =>
      row
        .map((v) => {
          const s = cellStr(v);
          return /[\t\n"]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
        })
        .join("\t"),
    )
    .join("\n");
}

// Parse clipboard TSV (from Excel / Sheets / grid0) into a rectangular grid of
// cell inputs. Columns split on tab, rows on newline; a field may be double-quoted
// so it can hold tabs or newlines, with "" meaning a literal quote. Short rows are
// padded so the engine receives a full rectangle.
function parseClipboardTable(text: string): string[][] {
  const rows: string[][] = [];
  let row: string[] = [];
  let field = "";
  let quoted = false;
  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (quoted) {
      if (ch === '"') {
        if (text[i + 1] === '"') {
          field += '"';
          i++;
        } else {
          quoted = false;
        }
      } else {
        field += ch;
      }
      continue;
    }
    if (ch === '"' && field === "") quoted = true;
    else if (ch === "\t") {
      row.push(field);
      field = "";
    } else if (ch === "\n") {
      row.push(field);
      rows.push(row);
      row = [];
      field = "";
    } else if (ch !== "\r") field += ch;
  }
  if (field !== "" || row.length > 0) {
    row.push(field);
    rows.push(row);
  }
  // Drop the single empty row a trailing newline leaves behind.
  if (rows.length > 1) {
    const last = rows[rows.length - 1];
    if (last.length === 1 && last[0] === "") rows.pop();
  }
  const width = rows.reduce((m, r) => Math.max(m, r.length), 0);
  for (const r of rows) while (r.length < width) r.push("");
  return rows;
}

// Translate a cell's compact engine style into CSS, so formatting applied via the
// ribbon (bold, colour, fill, alignment, …) visibly takes effect in the grid.
function cellCss(s: CellGridStyle | null | undefined): CSSProperties {
  if (!s) return {};
  const decoration = [s.u ? "underline" : "", s.s ? "line-through" : ""]
    .filter(Boolean)
    .join(" ");
  return {
    fontWeight: s.b ? 700 : undefined,
    fontStyle: s.i ? "italic" : undefined,
    textDecoration: decoration || undefined,
    color: s.color,
    background: s.fill,
    textAlign: (s.h as CSSProperties["textAlign"]) || undefined,
    whiteSpace: s.wrap ? "normal" : undefined,
  };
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
      if (mode === "login") await api.login({ email, password });
      else await api.signup({ email, display_name: displayName, password, org_name: orgName });
    } catch (err) {
      setError(err instanceof ApiError ? err.message : "Something went wrong");
      setBusy(false);
      return;
    }
    // Credentials were accepted — but only trust it if the session cookie actually
    // round-tripped. Confirm via /me; otherwise we'd show a dead workspace where
    // every request 401s (e.g. cookies blocked for this site). Honest-state.
    try {
      onAuthed(await api.me());
    } catch {
      setError(
        "Signed in, but your browser didn't keep the session cookie. Enable cookies for this site (and leave private mode if the browser blocks them there), then try again.",
      );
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
  // The local file a workbook was opened from (File System Access), so Save can
  // write straight back to it. Tracked per workbook id; null for others.
  const [openedHandle, setOpenedHandle] = useState<{ id: string; handle: FileSystemFileHandle } | null>(null);

  const refresh = useCallback(() => {
    api.listWorkbooks().then(setWorkbooks).catch((e) => setError(String(e)));
  }, []);

  useEffect(refresh, [refresh]);

  // If the session goes away while signed in (the in-memory store restarted, or
  // the cookie was cleared), a stale 401 drops us back to login instead of
  // leaving a workspace where every action silently fails.
  useEffect(() => {
    setUnauthorizedHandler(onLogout);
    return () => setUnauthorizedHandler(null);
  }, [onLogout]);

  const fileInput = useRef<HTMLInputElement>(null);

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

  // Import a chosen spreadsheet file as a new workbook, then open it.
  async function onImportFile(e: React.ChangeEvent<HTMLInputElement>) {
    const file = e.target.files?.[0];
    e.target.value = ""; // let the same file be chosen again later
    if (!file) return;
    setError(null);
    try {
      const wb = await api.importWorkbook(file);
      setOpenedHandle(null); // the <input> fallback gives no re-writable handle
      refresh();
      setActive(wb);
    } catch (err) {
      setError(err instanceof ApiError ? `Import failed: ${err.message}` : String(err));
    }
  }

  // Open a local file through the File System Access API, keeping its handle so a
  // later Save writes back to the same file. Falls back to the hidden <input>
  // (import only, no handle) where the API is absent (Firefox/Safari).
  async function openFromDisk() {
    const picker = (window as unknown as { showOpenFilePicker?: OpenFilePicker }).showOpenFilePicker;
    if (!picker) {
      fileInput.current?.click();
      return;
    }
    let handle: FileSystemFileHandle;
    try {
      [handle] = await picker({
        types: [{ description: "Spreadsheet", accept: { "application/octet-stream": IMPORT_EXTS } }],
      });
    } catch (e) {
      if (e instanceof DOMException && e.name === "AbortError") return; // dismissed
      setError(String(e));
      return;
    }
    setError(null);
    try {
      const file = await handle.getFile();
      const wb = await api.importWorkbook(file);
      setOpenedHandle({ id: wb.id, handle });
      refresh();
      setActive(wb);
    } catch (err) {
      setError(err instanceof ApiError ? `Open failed: ${err.message}` : String(err));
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
        <input
          ref={fileInput}
          type="file"
          accept={IMPORT_EXTS.join(",")}
          style={{ display: "none" }}
          onChange={onImportFile}
        />
        <button onClick={openFromDisk}>Open</button>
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
          {active && (
            <Sheet
              key={active.id}
              workbook={active}
              onError={setError}
              fileHandle={openedHandle?.id === active.id ? openedHandle.handle : null}
            />
          )}
        </main>
      </div>
    </div>
  );
}

function Sheet({
  workbook,
  onError,
  fileHandle: initialFileHandle,
}: {
  workbook: Workbook;
  onError: (s: string) => void;
  fileHandle?: FileSystemFileHandle | null;
}) {
  const [grid, setGrid] = useState<GridData | null>(null);
  const [version, setVersion] = useState(workbook.version);
  // Whether there is an edit to undo / redo (server-tracked history under the
  // stateless model); drives the toolbar buttons.
  const [canUndo, setCanUndo] = useState(workbook.can_undo);
  const [canRedo, setCanRedo] = useState(workbook.can_redo);
  const [editing, setEditing] = useState<{ r: number; c: number } | null>(null);
  const [draft, setDraft] = useState("");
  const [busy, setBusy] = useState(false);
  const [sel, setSel] = useState<{ r: number; c: number }>({ r: 0, c: 0 });
  // The fixed corner of the selection; `sel` is the moving/active corner. Equal to
  // `sel` for a single-cell selection.
  const [anchor, setAnchor] = useState<{ r: number; c: number }>({ r: 0, c: 0 });
  const [cellInfo, setCellInfo] = useState<CellInfo | null>(null);
  const [catalog, setCatalog] = useState<Record<string, EngineCmd>>({});
  // Honest, non-error status: what a non-editing command actually did (e.g. a
  // dialog that v0 can't show, or "no change") — distinct from a hard error.
  const [status, setStatus] = useState<string | null>(null);
  const gridRef = useRef<HTMLDivElement>(null);
  // Set when an edit is abandoned (Escape) so the blur it triggers doesn't commit.
  const cancelEdit = useRef(false);
  // Where to move the active cell after an edit commits (Enter → down, Tab → right,
  // with Shift reversing); consumed in `commit`.
  const nextMove = useRef<{ dr: number; dc: number } | null>(null);
  // True while the mouse is dragging out a selection.
  const selecting = useRef(false);
  // An in-app clipboard: the raw inputs of a copied block (lost on reload). When
  // the block was cut, `cutSource` is the range it came from, cleared on paste.
  const [clipboard, setClipboard] = useState<CellValue[][] | null>(null);
  const [cutSource, setCutSource] = useState<string | null>(null);
  // The exact TSV written to the OS clipboard for a pending cut. On paste we clear
  // the source only when the clipboard still holds that same text — so a cut
  // followed by copying elsewhere pastes as a plain copy, not a move.
  const cutTextRef = useRef<string | null>(null);
  // Which sheet the grid views/edits, and the workbook's sheet list (for the tabs).
  const [activeSheet, setActiveSheet] = useState(0);
  const [sheets, setSheets] = useState<{ name: string }[]>([]);
  // The formula bar's text: the selected cell's raw input (formula or literal).
  const [fbValue, setFbValue] = useState("");
  // Which tab is being renamed inline, and the draft name.
  const [renaming, setRenaming] = useState<number | null>(null);
  const [renameValue, setRenameValue] = useState("");
  // Whether the Save (export) menu is open.
  const [exportOpen, setExportOpen] = useState(false);
  // The local file this workbook is bound to (opened from disk, or chosen in a
  // Save-As dialog), with the format to write it in — so Save writes straight back.
  const [fileHandle, setFileHandle] = useState<{ handle: FileSystemFileHandle; format: string } | null>(null);
  useEffect(() => {
    setFileHandle(
      initialFileHandle
        ? { handle: initialFileHandle, format: extFormat(initialFileHandle.name) ?? workbook.format }
        : null,
    );
  }, [initialFileHandle, workbook.format]);
  // The loaded window (grows lazily); the selected cell is kept scrolled into view.
  const [dims, setDims] = useState({ rows: INIT_ROWS, cols: INIT_COLS });
  const selCellRef = useRef<HTMLTableCellElement>(null);
  // The client-side WASM engine (ADR 0003): applies cell edits locally for instant
  // feedback, with the server still persisting. `localStale` means a server-driven
  // op changed the workbook since the engine was seeded, so the next local edit
  // re-seeds from the server first.
  const engineRef = useRef<ClientEngine | null>(null);
  if (engineRef.current === null) engineRef.current = new ClientEngine();
  const localStale = useRef(true);
  // A live column/row resize drag: `size` (px) updates as the pointer moves and is
  // committed to the engine on mouse-up. Kept here so the grid re-renders smoothly
  // under the drag; a ref mirrors it for the document-level handlers.
  const [resize, setResize] = useState<Resize | null>(null);
  const resizeRef = useRef<Resize | null>(null);
  resizeRef.current = resize;
  // A right-click context menu on a column / row header: where to show it and
  // which line it targets. Null when closed.
  const [headerMenu, setHeaderMenu] = useState<HeaderMenu | null>(null);

  const selRef = `${colLabel(sel.c)}${sel.r + 1}`;
  const range = viewRange(dims.rows, dims.cols);
  // The selection rectangle (bounding box of anchor + active cell).
  const r0 = Math.min(anchor.r, sel.r);
  const r1 = Math.max(anchor.r, sel.r);
  const c0 = Math.min(anchor.c, sel.c);
  const c1 = Math.max(anchor.c, sel.c);
  const multi = r0 !== r1 || c0 !== c1;
  // What ribbon commands act on: the whole rectangle when multi-cell, else the cell.
  const selRange = multi ? `${colLabel(c0)}${r0 + 1}:${colLabel(c1)}${r1 + 1}` : selRef;

  const load = useCallback(async () => {
    try {
      setGrid(await api.readGrid(workbook.id, activeSheet, range));
    } catch (e) {
      onError(String(e));
    }
  }, [workbook.id, activeSheet, range, onError]);

  const loadCell = useCallback(
    async (ref: string) => {
      try {
        setCellInfo(await api.cellInfo(workbook.id, activeSheet, ref));
      } catch {
        setCellInfo(null);
      }
    },
    [workbook.id, activeSheet],
  );

  // The workbook's sheet list drives the tabs; reload after a structural change.
  // Returns the engine's active sheet index so callers can keep the view in step
  // (inserting a sheet, say, makes the new one active server-side).
  const loadSheets = useCallback(async (): Promise<number | null> => {
    try {
      const d = await api.inspect(workbook.id);
      setSheets(d.sheets);
      return typeof d.activeSheet === "number" ? d.activeSheet : null;
    } catch {
      return null; // keep the last known tabs if inspect fails
    }
  }, [workbook.id]);

  // The live engine catalog decides which ribbon buttons are enabled; reload it
  // after a change since enablement is state-dependent (e.g. Unhide, Unmerge).
  const loadCatalog = useCallback(async () => {
    try {
      const list = await api.engineCommands(workbook.id);
      setCatalog(Object.fromEntries(list.map((c) => [c.id, c])));
    } catch {
      /* leave the ribbon greyed if the catalog can't load */
    }
  }, [workbook.id]);

  // Seed (or re-seed) the client-side engine from the workbook's stored bytes, so
  // local edits start from the server's truth. Marks `localStale` false on success.
  const seedLocal = useCallback(async () => {
    try {
      const bytes = await api.rawBytes(workbook.id);
      const ok = await engineRef.current!.load(workbook.format, bytes);
      localStale.current = !ok;
    } catch {
      localStale.current = true;
    }
  }, [workbook.id, workbook.format]);

  // Workbook identity (or an external version bump): reset to the first sheet and
  // reload the workbook-wide bits (catalog, sheet list, client engine).
  useEffect(() => {
    setVersion(workbook.version);
    setCanUndo(workbook.can_undo);
    setCanRedo(workbook.can_redo);
    setActiveSheet(0);
    loadCatalog();
    loadSheets();
    localStale.current = true;
    seedLocal();
  }, [workbook.id, workbook.version, workbook.can_undo, workbook.can_redo, loadCatalog, loadSheets, seedLocal]);

  // Reset the selection when the viewed sheet/workbook changes.
  useEffect(() => {
    setSel({ r: 0, c: 0 });
    setAnchor({ r: 0, c: 0 });
    setEditing(null);
    setStatus(null);
    loadCell("A1");
  }, [workbook.id, activeSheet, loadCell]);

  // A selection drag ends wherever the mouse is released, even outside the grid.
  useEffect(() => {
    const end = () => {
      selecting.current = false;
    };
    window.addEventListener("mouseup", end);
    return () => window.removeEventListener("mouseup", end);
  }, []);

  // Fetch the grid whenever the sheet or the loaded window changes (load closes
  // over `range`, so growing the window re-fetches without touching the selection).
  useEffect(() => {
    load();
  }, [load]);

  // Keep the selected cell scrolled into view, so arrow-key nav never leaves it
  // off-screen as the window grows.
  useEffect(() => {
    selCellRef.current?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [sel]);

  // Keep the formula bar showing the selected cell's raw input — but not while an
  // in-grid edit is open (that input owns the draft then).
  useEffect(() => {
    if (!editing) setFbValue(cellStr(grid?.inputs?.[sel.r]?.[sel.c]));
  }, [sel, grid, editing]);

  // Move the active cell. `extend` keeps the anchor (growing the selection);
  // otherwise the selection collapses to this single cell.
  function select(r: number, c: number, extend = false) {
    setSel({ r, c });
    if (!extend) setAnchor({ r, c });
    loadCell(`${colLabel(c)}${r + 1}`);
    gridRef.current?.focus();
  }

  // Extend the selection to a cell during a drag — visual only (no per-cell fetch).
  function dragTo(r: number, c: number) {
    if (selecting.current) setSel({ r, c });
  }

  // Move the active cell by (dr, dc) from (fromR, fromC), growing the loaded window
  // if it steps past the edge. `extend` keeps the anchor (Shift+arrow range growth).
  function moveSelection(fromR: number, fromC: number, dr: number, dc: number, extend = false) {
    const nr = Math.min(MAX_ROWS - 1, Math.max(0, fromR + dr));
    const nc = Math.min(MAX_COLS - 1, Math.max(0, fromC + dc));
    if (nr === fromR && nc === fromC) return;
    setDims((d) => ({
      rows: nr >= d.rows ? Math.min(MAX_ROWS, d.rows + GROW_ROWS) : d.rows,
      cols: nc >= d.cols ? Math.min(MAX_COLS, d.cols + GROW_COLS) : d.cols,
    }));
    select(nr, nc, extend);
  }

  // Select a whole column / row by clicking its header: the selection spans the
  // loaded window, the active cell is its first cell, and ribbon ops (and Delete)
  // then act on the line. Line insert/delete use explicit cols/rows, not this.
  function selectColumn(c: number) {
    // Active cell at the top of the column (anchor at the bottom), so the whole
    // loaded column highlights without the view jumping to the far row.
    setSel({ r: 0, c });
    setAnchor({ r: dims.rows - 1, c });
    loadCell(`${colLabel(c)}1`);
    gridRef.current?.focus();
  }
  function selectRow(r: number) {
    setSel({ r, c: 0 });
    setAnchor({ r, c: dims.cols - 1 });
    loadCell(`A${r + 1}`);
    gridRef.current?.focus();
  }

  // Begin editing a cell. `seed` is the first character when editing starts by
  // typing (spreadsheet behaviour: select a cell and type to overwrite it);
  // omitted, editing opens on the cell's existing input (double-click / F2).
  function startEdit(r: number, c: number, seed?: string) {
    setSel({ r, c });
    setDraft(seed !== undefined ? seed : cellStr(grid?.inputs?.[r]?.[c]));
    setEditing({ r, c });
  }

  // Apply one or more engine commands in the client engine for an instant repaint,
  // when it is live and in sync with the server. Runs the SAME id/params the server
  // gets, then repaints the grid from the local read — no server round-trip. Returns
  // true if it painted (the engine stays in sync; the caller skips the server grid
  // reload); false means fall back to the server as the display source. If a local
  // command fails mid-sequence the engine may be half-applied, so it is marked stale
  // to force a re-seed before the next local edit.
  function applyLocal(cmds: { command: string; params: unknown }[]): boolean {
    const eng = engineRef.current;
    if (!eng?.ready || localStale.current) return false;
    let changed = false;
    for (const { command, params } of cmds) {
      const out = eng.execute(command, params);
      if (!out) {
        localStale.current = true; // half-applied; re-seed before trusting it again
        return false;
      }
      if (out.changed) changed = true;
    }
    if (!changed) return false; // nothing changed locally — let the server decide
    const g = eng.read(activeSheet, range);
    if (!g) return false;
    setGrid(g);
    return true;
  }

  async function writeCell(r: number, c: number, value: string) {
    const prev = cellStr(grid?.inputs?.[r]?.[c]);
    const ref = `${colLabel(c)}${r + 1}`;
    if (value === prev) return; // no change
    const eng = engineRef.current;
    // Instant local apply: run the same cell.set in the client engine and repaint
    // the grid from it, with no server round-trip. Skipped (falls back to a server
    // reload) when the engine isn't ready or a prior server-driven op left it stale.
    let localApplied = false;
    if (eng?.ready && !localStale.current) {
      const out = eng.execute("cell.set", { sheet: activeSheet, cell: ref, input: value });
      if (out?.changed) {
        const g = eng.read(activeSheet, range);
        if (g) {
          setGrid(g);
          localApplied = true;
        }
      }
    }
    setBusy(true);
    try {
      const { version: v, canUndo: cu, canRedo: cr } = await api.setCell(
        workbook.id,
        activeSheet,
        ref,
        value,
        version,
      );
      setVersion(v);
      applyHistoryFlags(cu, cr);
      if (!localApplied) await load(); // server is the display source when no local engine
      await loadCell(ref);
    } catch (e) {
      // The optimistic local state may now disagree with the server; re-seed from it.
      localStale.current = true;
      await seedLocal();
      await load();
      onError(e instanceof ApiError ? `${ref}: ${e.message}` : String(e));
    } finally {
      setBusy(false);
    }
  }

  // Switch the viewed/edited sheet. Reads and edits use the explicit index, but we
  // also activate it in the engine (persisted) so ribbon commands — which act on
  // the active sheet — target the sheet the user is looking at.
  async function switchSheet(idx: number) {
    if (idx === activeSheet || busy) return;
    try {
      const { version: v } = await api.runEngine(
        workbook.id,
        "sheet.activate",
        { sheet: idx },
        version,
      );
      setVersion(v);
    } catch {
      /* reads/edits still use the explicit index below */
    }
    setActiveSheet(idx); // triggers the reload effect
  }

  // Add a sheet (the engine makes it active; runCommand follows it) and clear the
  // "no change" status the honest-outcome path would otherwise leave.
  async function addSheet() {
    await runCommand("home.insertSheet", {});
    setStatus(null);
  }

  // Begin renaming a tab inline (double-click).
  function startRename(idx: number) {
    setRenaming(idx);
    setRenameValue(sheets[idx]?.name ?? "");
  }

  // Commit an inline tab rename. No-op (just closes) if blank or unchanged.
  async function commitRename(idx: number) {
    const name = renameValue.trim();
    setRenaming(null);
    if (!name || name === sheets[idx]?.name) return;
    await runCommand("sheet.rename", { sheet: idx, name });
    setStatus(null);
  }

  // Download the workbook in a chosen format. The server converts from the stored
  // xlsx via the engine codecs; a same-origin <a download> carries the session
  // cookie and names the file after the workbook.
  function download(format: string) {
    const a = document.createElement("a");
    a.href = `/v1/workbooks/${workbook.id}/download?format=${format}`;
    a.download = `${workbook.title}.${format}`;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setExportOpen(false);
  }

  // Write already-serialised bytes to a local file via a same-tab <a download>.
  function blobDownload(bytes: Uint8Array, name: string, format: string) {
    const blob = new Blob([toArrayBuffer(bytes)], { type: EXPORT_MIME[format] ?? "application/octet-stream" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = name;
    document.body.appendChild(a);
    a.click();
    a.remove();
    URL.revokeObjectURL(url);
  }

  // Bytes for `format`: serialised in-browser when the client engine is live and in
  // sync (instant, offline), otherwise fetched from the server's export endpoint
  // (authoritative). null only if both paths fail.
  async function exportBytes(format: string): Promise<Uint8Array | null> {
    const eng = engineRef.current;
    if (eng?.ready && !localStale.current) {
      const serialised = eng.serialize(format);
      // Copy out of (possibly shared) wasm memory into a plain ArrayBuffer so the
      // bytes satisfy the File System Access / Blob APIs and outlive the engine.
      if (serialised) return new Uint8Array(serialised);
    }
    try {
      return await api.exportBytes(workbook.id, format);
    } catch {
      return null;
    }
  }

  // Overwrite a bound file handle in place. Returns false (quietly) if the user
  // declined the write-permission prompt, true once written.
  async function writeHandle(handle: FileSystemFileHandle, bytes: Uint8Array): Promise<boolean> {
    try {
      const w = await handle.createWritable();
      await w.write(toArrayBuffer(bytes));
      await w.close();
      return true;
    } catch (e) {
      if (e instanceof DOMException && e.name === "AbortError") return false;
      onError(`save: ${e instanceof Error ? e.message : String(e)}`);
      return false;
    }
  }

  // Save As: write the workbook to a newly chosen local file in `format`. Via the
  // File System Access dialog where present (binding the handle so later Saves
  // write straight back), else a Blob download; the server <a download> is the
  // last resort if bytes can't be produced at all.
  async function saveToFile(format: string) {
    setExportOpen(false);
    const bytes = await exportBytes(format);
    if (!bytes) {
      download(format);
      return;
    }
    const name = `${workbook.title}.${format}`;
    const picker = (window as unknown as { showSaveFilePicker?: SaveFilePicker }).showSaveFilePicker;
    if (!picker) {
      blobDownload(bytes, name, format);
      setStatus(`Saved ${name}`);
      return;
    }
    let handle: FileSystemFileHandle;
    try {
      handle = await picker({
        suggestedName: name,
        types: [{ description: format.toUpperCase(), accept: { [EXPORT_MIME[format] ?? "application/octet-stream"]: [`.${format}`] } }],
      });
    } catch (e) {
      if (e instanceof DOMException && e.name === "AbortError") return; // dismissed
      blobDownload(bytes, name, format);
      setStatus(`Saved ${name}`);
      return;
    }
    if (await writeHandle(handle, bytes)) {
      setFileHandle({ handle, format }); // bind for subsequent Save
      setStatus(`Saved ${name}`);
    }
  }

  // Save (Ctrl/Cmd+S): write straight back to the bound file; with none bound yet,
  // fall through to Save As in the workbook's native format.
  async function saveCurrent() {
    setExportOpen(false);
    if (!fileHandle) {
      await saveToFile(workbook.format);
      return;
    }
    const bytes = await exportBytes(fileHandle.format);
    if (!bytes) {
      onError("save: could not produce the file");
      return;
    }
    if (await writeHandle(fileHandle.handle, bytes)) setStatus(`Saved ${fileHandle.handle.name}`);
  }

  // Commit the formula bar's text to the selected cell, then return focus to the grid.
  function commitFormulaBar() {
    writeCell(sel.r, sel.c, fbValue);
    gridRef.current?.focus();
  }

  // The single commit path: the editor's onBlur. Enter/Tab/click-away all blur the
  // input, so edits commit exactly once (committing from both Enter and blur sent
  // the write twice and the second raced the first into a version conflict).
  async function commit(r: number, c: number) {
    setEditing(null);
    gridRef.current?.focus();
    if (cancelEdit.current) {
      cancelEdit.current = false;
      nextMove.current = null;
      return;
    }
    await writeCell(r, c, draft);
    // Enter/Tab in the editor commit then move the active cell, spreadsheet-style.
    const mv = nextMove.current;
    nextMove.current = null;
    if (mv) moveSelection(r, c, mv.dr, mv.dc);
  }

  // The selection's raw inputs as a 2D block.
  function selectionBlock(): CellValue[][] {
    const block: CellValue[][] = [];
    for (let rr = r0; rr <= r1; rr++) {
      const row: CellValue[] = [];
      for (let cc = c0; cc <= c1; cc++) row.push(grid?.inputs?.[rr]?.[cc] ?? "");
      block.push(row);
    }
    return block;
  }

  // Best-effort: mirror a copied/cut block onto the OS clipboard as TSV, so it can
  // be pasted into Excel / Sheets and so our own paste handler sees it. Ignored
  // where the Clipboard API is unavailable — the in-app clipboard still works.
  function writeOsClipboard(text: string) {
    navigator.clipboard?.writeText(text).catch(() => {});
  }

  // Copy into the in-app clipboard (and the OS clipboard). A plain copy cancels any
  // pending cut.
  function copySelection() {
    const block = selectionBlock();
    setClipboard(block);
    setCutSource(null);
    cutTextRef.current = null;
    writeOsClipboard(blockToTSV(block));
    setStatus(`Copied ${block.length}×${block[0]?.length ?? 0}`);
  }

  // Cut: copy, and remember the source so paste can clear it.
  function cutSelection() {
    const block = selectionBlock();
    const tsv = blockToTSV(block);
    setClipboard(block);
    setCutSource(selRange);
    cutTextRef.current = tsv;
    writeOsClipboard(tsv);
    setStatus(`Cut ${block.length}×${block[0]?.length ?? 0}`);
  }

  // A native paste (Ctrl/Cmd+V, or the Paste menu) over the grid: take the OS
  // clipboard's TSV and paste it, so data from Excel / Sheets / another app lands
  // in the grid. Falls back to the in-app clipboard when the OS clipboard has no
  // text (e.g. the Clipboard API could not store our own copy).
  async function onGridPaste(e: React.ClipboardEvent) {
    if (editing) return; // a cell editor handles its own paste
    e.preventDefault();
    const text = e.clipboardData.getData("text/plain");
    if (text) {
      const block = parseClipboardTable(text);
      // A move only when the clipboard still holds exactly our pending cut.
      const ownCut = cutSource && text === cutTextRef.current ? cutSource : null;
      await pasteBlock(block, ownCut);
      if (!ownCut) {
        setCutSource(null);
        cutTextRef.current = null;
      }
    } else if (clipboard) {
      await pasteBlock(clipboard, cutSource);
    }
  }

  // Paste a block of inputs with the active cell as its top-left, via one
  // range.setValues; for a cut (`clearSource` set), clear the source in a second
  // write threaded on the returned version (so the two writes don't race into a
  // conflict). Grows the window to fit and selects what was pasted.
  async function pasteBlock(block: CellValue[][], clearSource: string | null) {
    if (!block || block.length === 0) return;
    let h = block.length;
    let w = block[0]?.length ?? 0;
    if (w === 0) return;
    // Paste at the selection's top-left (not the active cell, which may be any
    // corner of a drag-selection).
    const or = r0;
    const oc = c0;
    // Excel: a single copied cell pasted over a multi-cell selection fills the
    // whole selection with that value.
    let values = block;
    if (h === 1 && w === 1 && (r1 > r0 || c1 > c0)) {
      const val = block[0][0];
      h = r1 - r0 + 1;
      w = c1 - c0 + 1;
      values = Array.from({ length: h }, () => Array.from({ length: w }, () => val));
    }
    const origin = `${colLabel(oc)}${or + 1}`;
    const er = Math.min(MAX_ROWS - 1, or + h - 1);
    const ec = Math.min(MAX_COLS - 1, oc + w - 1);
    setDims((d) => ({
      rows: Math.min(MAX_ROWS, Math.max(d.rows, er + 1)),
      cols: Math.min(MAX_COLS, Math.max(d.cols, ec + 1)),
    }));
    setAnchor({ r: or, c: oc });
    setSel({ r: er, c: ec });
    setBusy(true);
    setStatus(null);
    // Instant local apply: the same setValues (+ clear, for a cut) in the client
    // engine, repainted before the server round-trip.
    const localApplied = applyLocal(
      clearSource
        ? [
            { command: "range.setValues", params: { range: origin, values } },
            { command: "edit.clearContents", params: { range: clearSource } },
          ]
        : [{ command: "range.setValues", params: { range: origin, values } }],
    );
    try {
      const paste = await api.runEngine(workbook.id, "range.setValues", { range: origin, values }, version);
      let v = paste.version;
      if (!paste.outcome.ok) {
        setStatus(`paste: ${paste.outcome.message ?? "could not paste here"}`);
        setVersion(v);
        if (localApplied) {
          // We painted a paste the server refused — restore its truth and re-seed.
          localStale.current = true;
          await load();
          await loadCell(origin);
        }
        return;
      }
      if (clearSource) {
        const cleared = await api.runEngine(workbook.id, "edit.clearContents", { range: clearSource }, v);
        v = cleared.version;
        setCutSource(null);
        cutTextRef.current = null;
      }
      setVersion(v);
      onError("");
      // In sync iff we applied the same commands locally; otherwise re-seed later.
      localStale.current = !localApplied;
      if (!localApplied) await load(); // server is the display source otherwise
      await loadCell(origin);
    } catch (e) {
      if (localApplied) {
        localStale.current = true;
        await seedLocal();
        await load();
      }
      onError(e instanceof ApiError ? `paste: ${e.message}` : String(e));
    } finally {
      setBusy(false);
    }
  }

  // Keyboard handling for a selected (non-editing) cell, so the grid behaves like
  // a spreadsheet: arrows move, Enter/F2 edit, Delete/Backspace clear, and typing
  // a printable character starts editing with that character.
  function onGridKeyDown(e: React.KeyboardEvent) {
    if (editing) return;
    if ((e.ctrlKey || e.metaKey) && !e.altKey) {
      const k = e.key.toLowerCase();
      if (k === "c") { e.preventDefault(); copySelection(); return; }
      if (k === "x") { e.preventDefault(); cutSelection(); return; }
      // Undo (Ctrl/Cmd+Z), redo (Ctrl/Cmd+Y or Ctrl/Cmd+Shift+Z).
      if (k === "z" && !e.shiftKey) { e.preventDefault(); history("undo"); return; }
      if (k === "y" || (k === "z" && e.shiftKey)) { e.preventDefault(); history("redo"); return; }
      if (k === "s") { e.preventDefault(); saveCurrent(); return; } // save to the bound file (or Save As)
      // Ctrl/Cmd+V is left to fire the native paste event (onGridPaste), so the OS
      // clipboard — Excel, Sheets, another app — can be read.
    }
    const { r, c } = sel;
    const move = (dr: number, dc: number, extend: boolean) => moveSelection(r, c, dr, dc, extend);
    switch (e.key) {
      case "ArrowUp": e.preventDefault(); move(-1, 0, e.shiftKey); break;
      case "ArrowDown": e.preventDefault(); move(1, 0, e.shiftKey); break;
      case "ArrowLeft": e.preventDefault(); move(0, -1, e.shiftKey); break;
      case "ArrowRight": e.preventDefault(); move(0, 1, e.shiftKey); break;
      // Spreadsheet navigation: Enter moves down, Tab right (Shift reverses). Edit
      // via F2, double-click, or typing a character.
      case "Enter": e.preventDefault(); move(e.shiftKey ? -1 : 1, 0, false); break;
      case "Tab": e.preventDefault(); move(0, e.shiftKey ? -1 : 1, false); break;
      case "F2": e.preventDefault(); startEdit(r, c); break;
      case "Backspace": case "Delete":
        e.preventDefault();
        if (multi) runCommand("edit.clearContents");
        else writeCell(r, c, "");
        break;
      default:
        if (e.key.length === 1 && !e.ctrlKey && !e.metaKey && !e.altKey) {
          e.preventDefault();
          startEdit(r, c, e.key);
        }
    }
  }

  // Grow the loaded window as the scroll nears the far edge (infinite-scroll).
  function onGridScroll(e: React.UIEvent<HTMLDivElement>) {
    const el = e.currentTarget;
    if (el.scrollTop + el.clientHeight > el.scrollHeight - EDGE_PX) {
      setDims((d) => (d.rows < MAX_ROWS ? { ...d, rows: Math.min(MAX_ROWS, d.rows + GROW_ROWS) } : d));
    }
    if (el.scrollLeft + el.clientWidth > el.scrollWidth - EDGE_PX) {
      setDims((d) => (d.cols < MAX_COLS ? { ...d, cols: Math.min(MAX_COLS, d.cols + GROW_COLS) } : d));
    }
  }

  // Run a ribbon command against the selected cell (via its `range` param), plus
  // any picker-supplied params. Report the HONEST outcome: refresh on a real
  // change; otherwise say what actually happened (a dialog v0 can't show, or no
  // change) rather than implying success. A refusal shows the engine's guidance.
  // Update the undo/redo flags from a command response (present only when the
  // command changed the workbook; a read or no-op leaves them untouched).
  function applyHistoryFlags(cu: boolean | undefined, cr: boolean | undefined) {
    if (cu !== undefined) setCanUndo(cu);
    if (cr !== undefined) setCanRedo(cr);
  }

  // Undo or redo the last edit (server-side history). On a real move, reload the
  // grid / catalog / sheets exactly as an edit does; an empty stack is a no-op.
  async function history(dir: "undo" | "redo") {
    if (busy) return;
    if (dir === "undo" ? !canUndo : !canRedo) return;
    setBusy(true);
    setStatus(null);
    try {
      const res =
        dir === "undo"
          ? await api.undo(workbook.id, version)
          : await api.redo(workbook.id, version);
      setVersion(res.version);
      setCanUndo(res.can_undo);
      setCanRedo(res.can_redo);
      if (res.changed) {
        onError("");
        localStale.current = true; // undo/redo bypassed the client engine; re-seed before the next local edit
        await loadCatalog();
        const active = await loadSheets(); // the undone edit may have added/removed a sheet
        if (active !== null && active !== activeSheet) {
          setActiveSheet(active);
        } else {
          await load();
          await loadCell(selRef);
        }
        setStatus(`${dir === "undo" ? "Undid" : "Redid"} ${res.label ?? ""}`.trim());
      } else {
        setStatus(dir === "undo" ? "Nothing to undo" : "Nothing to redo");
      }
    } catch (e) {
      onError(e instanceof ApiError ? `${dir}: ${e.message}` : String(e));
    } finally {
      setBusy(false);
    }
  }

  // Open the header context menu at the cursor, selecting the line it targets.
  function openHeaderMenu(e: ReactMouseEvent, kind: "col" | "row", index: number) {
    e.preventDefault();
    if (kind === "col") selectColumn(index);
    else selectRow(index);
    setHeaderMenu({ x: e.clientX, y: e.clientY, kind, index });
  }

  // Insert or delete a whole column / row, targeting the line explicitly via
  // cols/rows so it does not depend on the (un-synced) server-side selection.
  async function lineOp(op: "insert" | "delete", kind: "col" | "row", index: number) {
    setHeaderMenu(null);
    const command =
      kind === "col"
        ? op === "insert"
          ? "home.insertColumns"
          : "home.deleteColumns"
        : op === "insert"
          ? "home.insertRows"
          : "home.deleteRows";
    const target =
      kind === "col"
        ? { cols: `${colLabel(index)}:${colLabel(index)}` }
        : { rows: `${index + 1}:${index + 1}` };
    await runCommand(command, target);
  }

  async function runCommand(command: string, params: Record<string, unknown> = {}) {
    setBusy(true);
    setStatus(null);
    // Instant local apply: run the same command in the client engine and repaint
    // now, before the server round-trip (ribbon formatting, insert/delete lines, …).
    const localArgs = { range: selRange, ...params };
    const localApplied = applyLocal([{ command, params: localArgs }]);
    try {
      const { version: v, outcome, canUndo: cu, canRedo: cr } = await api.runEngine(
        workbook.id,
        command,
        localArgs,
        version,
      );
      setVersion(v);
      applyHistoryFlags(cu, cr);
      if (outcome.changed) {
        onError("");
        // In sync iff we applied the same command locally; otherwise re-seed later.
        localStale.current = !localApplied;
        await loadCatalog();
        const active = await loadSheets(); // may have added/removed/renamed a sheet
        if (active !== null && active !== activeSheet) {
          // A sheet op changed which sheet is active (e.g. insert) — follow it; the
          // effect keyed on activeSheet reloads the grid and selection.
          setActiveSheet(active);
        } else {
          if (!localApplied) await load(); // server is the display source otherwise
          await loadCell(selRef);
        }
      } else {
        // Server reports no change. If we optimistically painted a local change,
        // the engine now disagrees with the server — restore its truth and re-seed.
        if (localApplied) {
          localStale.current = true;
          await load();
          await loadCell(selRef);
        }
        if (!outcome.ok) {
          setStatus(`${command}: ${outcome.message ?? "could not run here"}`);
        } else if (outcome.ui.some((u) => u.startsWith("dialog"))) {
          setStatus(`${command} opens a dialog — not available in v0 (server-side engine).`);
        } else {
          setStatus(`${command}: no change (view-only or needs the full app).`);
        }
      }
    } catch (e) {
      // The optimistic local state may now disagree with the server; re-seed from it.
      if (localApplied) {
        localStale.current = true;
        await seedLocal();
        await load();
      }
      onError(e instanceof ApiError ? `${command}: ${e.message}` : String(e));
    } finally {
      setBusy(false);
    }
  }

  // Current size of a column / row (px), with the in-progress drag overlaid so the
  // grid tracks the pointer before the change is committed.
  const colW = (c: number): number =>
    resize?.kind === "col" && resize.index === c
      ? resize.size
      : grid?.colWidths?.[c] ?? grid?.defaultColWidth ?? 64;
  const rowH = (r: number): number =>
    resize?.kind === "row" && resize.index === r
      ? resize.size
      : grid?.rowHeights?.[r] ?? grid?.defaultRowHeight ?? 20;

  // Start a column/row resize. The document listeners are attached synchronously
  // here (not via an effect) so even a fast drag's move/up are never missed; the
  // live `size` re-renders the grid under the pointer, and release commits it to
  // the engine. The engine takes pixels (its own unit) and targets whole lines via
  // `cols`/`rows`. The override is held until the reload lands the real size, so
  // the line doesn't flash back.
  function startResize(kind: "col" | "row", index: number, e: ReactMouseEvent) {
    e.preventDefault();
    e.stopPropagation();
    const start = kind === "col" ? colW(index) : rowH(index);
    const startPos = kind === "col" ? e.clientX : e.clientY;
    const min = kind === "col" ? MIN_COL_W : MIN_ROW_H;
    setResize({ kind, index, size: start });
    const onMove = (ev: MouseEvent) => {
      const pos = kind === "col" ? ev.clientX : ev.clientY;
      const size = Math.max(min, Math.round(start + (pos - startPos)));
      setResize({ kind, index, size });
    };
    const onUp = async () => {
      document.removeEventListener("mousemove", onMove);
      document.removeEventListener("mouseup", onUp);
      const size = resizeRef.current?.size ?? start;
      if (size === start) {
        setResize(null);
        return;
      }
      if (kind === "col") {
        const col = colLabel(index);
        await runCommand("home.columnWidth", { cols: `${col}:${col}`, width: size });
      } else {
        await runCommand("home.rowHeight", { rows: `${index + 1}:${index + 1}`, height: size });
      }
      setResize(null);
    };
    document.addEventListener("mousemove", onMove);
    document.addEventListener("mouseup", onUp);
  }

  const rows = Array.from({ length: dims.rows });
  const cols = Array.from({ length: dims.cols });

  return (
    <div className="sheetwrap">
      <Ribbon
        activeCell={selRef}
        cellInfo={cellInfo}
        catalog={catalog}
        busy={busy}
        onRun={runCommand}
      />
      <div className="sheethead">
        <h2>{workbook.title}</h2>
        <span className="muted small">
          {grid?.sheet ?? "…"} · {range} {busy && "· saving…"}
        </span>
        {status && <span className="ribbon-status" title={status}>{status}</span>}
        <span className="spacer" />
        <div className="ribbon-item">
          <button className="download-btn" onClick={() => setExportOpen((o) => !o)}>
            Save ▾
          </button>
          {exportOpen && (
            <>
              <div className="menu-backdrop" onClick={() => setExportOpen(false)} />
              <div className="ribbon-menu menu-right" role="menu">
                {fileHandle && (
                  <>
                    <button
                      role="menuitem"
                      className="ribbon-menu-item"
                      onClick={saveCurrent}
                      title="Write back to the opened file (Ctrl+S)"
                    >
                      Save to {fileHandle.handle.name}
                    </button>
                    <div className="menu-sep" role="separator" />
                  </>
                )}
                {EXPORT_FORMATS.map((f) => (
                  <button
                    key={f}
                    role="menuitem"
                    className="ribbon-menu-item"
                    onClick={() => saveToFile(f)}
                  >
                    Save as .{f}
                  </button>
                ))}
                <div className="menu-sep" role="separator" />
                {/* PDF is export-only (it doesn't round-trip back into the engine),
                    so it always goes through the server's renderer, never the
                    client WASM save. */}
                <button
                  role="menuitem"
                  className="ribbon-menu-item"
                  onClick={() => download("pdf")}
                  title="Render the whole workbook to a PDF (all sheets, charts included)"
                >
                  Export as .pdf
                </button>
              </div>
            </>
          )}
        </div>
      </div>
      <div className="formulabar">
        <button
          className="histbtn"
          title="Undo (Ctrl+Z)"
          aria-label="Undo"
          disabled={!canUndo || busy}
          onClick={() => history("undo")}
        >
          ↶
        </button>
        <button
          className="histbtn"
          title="Redo (Ctrl+Y)"
          aria-label="Redo"
          disabled={!canRedo || busy}
          onClick={() => history("redo")}
        >
          ↷
        </button>
        <span className="namebox" title="Selected cell">{selRef}</span>
        <span className="fxmark">fx</span>
        <input
          className="fx"
          value={fbValue}
          placeholder="value or =formula"
          onChange={(e) => setFbValue(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              commitFormulaBar();
            } else if (e.key === "Escape") {
              e.preventDefault();
              setFbValue(cellStr(grid?.inputs?.[sel.r]?.[sel.c]));
              gridRef.current?.focus();
            }
          }}
        />
      </div>
      <div className="gridscroll" ref={gridRef} tabIndex={0} onKeyDown={onGridKeyDown} onPaste={onGridPaste} onScroll={onGridScroll}>
        <table className={`sheet${resize ? ` resizing-${resize.kind}` : ""}`}>
          <colgroup>
            <col style={{ width: ROWNUM_W }} />
            {cols.map((_, c) => (
              <col key={c} style={{ width: colW(c) }} />
            ))}
          </colgroup>
          <thead>
            <tr>
              <th className="corner" />
              {cols.map((_, c) => (
                <th
                  key={c}
                  className={`colhdr${c >= c0 && c <= c1 ? " selhdr" : ""}`}
                  title="Click to select column · right-click for Insert/Delete"
                  onClick={() => selectColumn(c)}
                  onContextMenu={(e) => openHeaderMenu(e, "col", c)}
                >
                  {colLabel(c)}
                  <span
                    className="col-resize"
                    title="Drag to resize column"
                    onMouseDown={(e) => startResize("col", c, e)}
                    onClick={(e) => e.stopPropagation()}
                    onDoubleClick={(e) => e.stopPropagation()}
                  />
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((_, r) => (
              <tr key={r} style={{ height: rowH(r) }}>
                <th
                  className={`rownum${r >= r0 && r <= r1 ? " selhdr" : ""}`}
                  title="Click to select row · right-click for Insert/Delete"
                  onClick={() => selectRow(r)}
                  onContextMenu={(e) => openHeaderMenu(e, "row", r)}
                >
                  {r + 1}
                  <span
                    className="row-resize"
                    title="Drag to resize row"
                    onMouseDown={(e) => startResize("row", r, e)}
                    onClick={(e) => e.stopPropagation()}
                  />
                </th>
                {cols.map((_, c) => {
                  const isEditing = editing?.r === r && editing?.c === c;
                  const isSel = sel.r === r && sel.c === c;
                  const inRange = multi && !isSel && r >= r0 && r <= r1 && c >= c0 && c <= c1;
                  return (
                    <td
                      key={c}
                      ref={isSel ? selCellRef : undefined}
                      onMouseDown={(e) => {
                        if (isEditing) return;
                        selecting.current = true;
                        // Shift keeps the anchor (extend); otherwise start fresh.
                        select(r, c, e.shiftKey);
                      }}
                      onMouseEnter={() => dragTo(r, c)}
                      onMouseUp={() => {
                        selecting.current = false;
                        loadCell(`${colLabel(c)}${r + 1}`); // active cell after a drag
                      }}
                      onDoubleClick={() => startEdit(r, c)}
                      className={`${isEditing ? "editing" : ""}${isSel ? " selected" : ""}${inRange ? " in-range" : ""}`}
                      style={isEditing ? undefined : cellCss(grid?.styles?.[r]?.[c])}
                    >
                      {isEditing ? (
                        <input
                          autoFocus
                          value={draft}
                          onChange={(e) => setDraft(e.target.value)}
                          onBlur={() => commit(r, c)}
                          onKeyDown={(e) => {
                            if (e.key === "Enter") {
                              e.preventDefault();
                              nextMove.current = { dr: e.shiftKey ? -1 : 1, dc: 0 };
                              e.currentTarget.blur(); // commits via onBlur, then moves
                            } else if (e.key === "Tab") {
                              e.preventDefault();
                              nextMove.current = { dr: 0, dc: e.shiftKey ? -1 : 1 };
                              e.currentTarget.blur();
                            } else if (e.key === "Escape") {
                              e.preventDefault();
                              cancelEdit.current = true;
                              e.currentTarget.blur();
                            }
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
      {headerMenu && (
        <>
          <div className="menu-backdrop" onClick={() => setHeaderMenu(null)} onContextMenu={(e) => { e.preventDefault(); setHeaderMenu(null); }} />
          <div className="header-menu" role="menu" style={{ left: headerMenu.x, top: headerMenu.y }}>
            <button
              role="menuitem"
              className="ribbon-menu-item"
              onClick={() => lineOp("insert", headerMenu.kind, headerMenu.index)}
            >
              Insert {headerMenu.kind === "col" ? "column left" : "row above"}
            </button>
            <button
              role="menuitem"
              className="ribbon-menu-item"
              onClick={() => lineOp("delete", headerMenu.kind, headerMenu.index)}
            >
              Delete {headerMenu.kind === "col" ? `column ${colLabel(headerMenu.index)}` : `row ${headerMenu.index + 1}`}
            </button>
          </div>
        </>
      )}
      <div className="sheettabs" role="tablist">
        {sheets.map((s, i) =>
          renaming === i ? (
            <input
              key={`edit:${i}`}
              className="sheettab-rename"
              autoFocus
              value={renameValue}
              onChange={(e) => setRenameValue(e.target.value)}
              onBlur={() => commitRename(i)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  e.currentTarget.blur();
                } else if (e.key === "Escape") {
                  e.preventDefault();
                  setRenaming(null);
                }
              }}
            />
          ) : (
            <button
              key={`${i}:${s.name}`}
              role="tab"
              aria-selected={i === activeSheet}
              className={`sheettab${i === activeSheet ? " active" : ""}`}
              onClick={() => switchSheet(i)}
              onDoubleClick={() => startRename(i)}
              title={`${s.name} — double-click to rename`}
            >
              {s.name}
            </button>
          ),
        )}
        <button
          className="sheettab-add"
          onClick={addSheet}
          disabled={busy}
          title="Add sheet"
          aria-label="Add sheet"
        >
          +
        </button>
      </div>
    </div>
  );
}
