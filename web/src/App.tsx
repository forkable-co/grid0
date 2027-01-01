import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { CSSProperties, MouseEvent as ReactMouseEvent } from "react";
import {
  Backstage,
  BackstageCard,
  BackstageCards,
  BackstageDoc,
  BackstageDocs,
  BackstageSectionHead,
  Button,
  ContextMenu,
  CyclingGreeting,
  IconButton,
  Menu,
  TextField,
} from "@forkable-co/ui";
import {
  ApiError,
  api,
  setUnauthorizedHandler,
  type CellGridStyle,
  type CellInfo,
  type CellValue,
  type ChangedRegion,
  type EngineCmd,
  type GridData,
  type Identity,
  type SizesData,
  type Workbook,
} from "./api";
import { Ribbon } from "./Ribbon";
import { ClientEngine } from "./engine";
import { t, tn, LocalePicker } from "./i18n";

// When grid0 runs inside the suite shell (the gateway renders it in an iframe), the
// shell already provides the suite brand + account/sign-out; rendering our own
// stacks a second header bar (the "janky double shell"). Detect embedding and hide
// those duplicated bits, keeping grid0's own Open/New actions. Standalone grid0 (its
// own login, no shell) shows everything.
const EMBEDDED = (() => {
  try {
    return window.self !== window.top;
  } catch {
    // Cross-origin access to window.top throws — that only happens when embedded.
    return true;
  }
})();

// The grid virtualizes rows (ADR 0004): only the rows in (and just around) the
// viewport are mounted, inside a spacer sized to the sheet's true extent from
// `workbook.sizes`, so a tall sheet scrolls with a bounded number of DOM nodes.
// Row DATA is still read as an A1-origin window that grows as you scroll (served
// instantly by the WASM engine); columns are not yet virtualized (follow-up).
const INIT_ROWS = 60;
const INIT_COLS = 18;
const MAX_ROWS = 1_048_576; // Excel's row maximum — the virtual row extent ceiling
const MAX_COLS = 16384; // Excel's column maximum (XFD) — the virtual column extent ceiling
const GROW_ROWS = 60; // how many rows the loaded data window grows by at a time
const GROW_COLS = 12;
const MIN_VIRTUAL_ROWS = 200; // always offer at least this many rows to scroll
const MIN_VIRTUAL_COLS = 26; // always offer at least this many columns to scroll
const OVERSCAN_ROWS = 8; // rows rendered beyond the viewport, each side
const OVERSCAN_COLS = 4; // columns rendered beyond the viewport, each side
const LOAD_MARGIN = 40; // rows of data loaded beyond the render band, each side
const COL_LOAD_MARGIN = 8; // columns of data loaded beyond the render band, each side
const ROWNUM_W = 44; // width of the row-number gutter (px)
const MIN_COL_W = 24; // smallest a column can be dragged to (px)
const MIN_ROW_H = 16; // smallest a row can be dragged to (px)
// Quiet period after the last live patch before the client engine is re-seeded
// from the server, so a burst of peer edits collapses to one full re-pull (ADR
// 0005 Phase 2). Display already updates per-patch off the warm server session.
const RESEED_DEBOUNCE_MS = 600;
// Above this stored size, the client WASM engine is NOT seeded with the whole
// document (ADR 0005 Phase 3 / ADR 0003): the full-document download + parse is
// the one O(document) client cost left, so past the threshold the grid runs
// purely off server viewport reads (O(viewport)). Instant local editing is the
// small/medium-document optimisation; large documents round-trip to the server
// per edit, which is already a supported path. In bytes of the stored workbook.
const LARGE_DOC_BYTES = 2 * 1024 * 1024;

// A live column/row resize drag.
interface Resize {
  kind: "col" | "row";
  index: number;
  size: number;
}

// The File System Access API (showOpen/SaveFilePicker) is blocked inside a
// cross-origin iframe — e.g. grid0 running in the suite shell on its own subdomain —
// where it throws a SecurityError. Detect that so Open/Save use the <input> / Blob
// fallbacks instead of surfacing the error.
function inCrossOriginFrame(): boolean {
  try {
    return window.self !== window.top && window.top!.location.origin !== window.location.origin;
  } catch {
    return true; // reading top.location.origin threw => cross-origin
  }
}

// An open header context menu: its screen position and the line it acts on.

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

// Inverse of `colLabel`: "A" → 0, "B" → 1, "AA" → 26.
function colIndex(letters: string): number {
  let n = 0;
  for (const ch of letters) n = n * 26 + (ch.charCodeAt(0) - 64);
  return n - 1;
}

// A 0-based inclusive cell rectangle.
type Rect = { top: number; left: number; bottom: number; right: number };

// Parse an A1 ref or range ("B5" or "B5:C9") into a 0-based inclusive `Rect`;
// `null` if it isn't a plain A1 rectangle (so the caller falls back to a full read).
function parseA1Range(a1: string): Rect | null {
  const one = (ref: string): { r: number; c: number } | null => {
    const m = /^([A-Z]+)(\d+)$/.exec(ref.trim().toUpperCase());
    return m ? { r: parseInt(m[2], 10) - 1, c: colIndex(m[1]) } : null;
  };
  const [p0, p1] = a1.split(":");
  const a = one(p0);
  const b = p1 ? one(p1) : a;
  if (!a || !b) return null;
  return {
    top: Math.min(a.r, b.r),
    left: Math.min(a.c, b.c),
    bottom: Math.max(a.r, b.r),
    right: Math.max(a.c, b.c),
  };
}

function unionRect(a: Rect, b: Rect): Rect {
  return {
    top: Math.min(a.top, b.top),
    left: Math.min(a.left, b.left),
    bottom: Math.max(a.bottom, b.bottom),
    right: Math.max(a.right, b.right),
  };
}

// A sheet keeps at most this many pending changed rectangles between reconciles;
// past it they collapse to their bounding box, so a long patch burst can't grow the
// pending set without bound (the server already caps rects per patch).
const MAX_PENDING_RECTS = 32;

// Overlay the cells of a freshly-read sub-rectangle `patch` (its top-left at
// absolute (patchTop, patchLeft)) onto a copy of the loaded band `base` (top-left
// at (baseTop, baseLeft)), returning a new `GridData`. Cells outside the band are
// ignored. Only the cell layers move; per-line sizes are unchanged by a cell edit
// (a size change reports a `null` region and takes the full-read path instead).
function mergeGrid(
  base: GridData,
  baseTop: number,
  baseLeft: number,
  patch: GridData,
  patchTop: number,
  patchLeft: number,
): GridData {
  const overlay = <T,>(b: T[][], p: T[][]): T[][] => {
    const out = b.map((row) => row.slice());
    for (let i = 0; i < p.length; i++) {
      const R = patchTop + i - baseTop;
      if (R < 0 || R >= out.length) continue;
      const prow = p[i];
      for (let j = 0; j < prow.length; j++) {
        const C = patchLeft + j - baseLeft;
        if (C < 0 || C >= out[R].length) continue;
        out[R][C] = prow[j];
      }
    }
    return out;
  };
  return {
    ...base,
    values: overlay(base.values, patch.values),
    inputs: overlay(base.inputs, patch.inputs),
    styles: overlay(base.styles, patch.styles),
  };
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

  if (loading) return <div className="center muted">{t("Loading…")}</div>;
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
      setError(err instanceof ApiError ? err.message : t("Something went wrong"));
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
        t(
          "Signed in, but your browser didn't keep the session cookie. Enable cookies for this site (and leave private mode if the browser blocks them there), then try again.",
        ),
      );
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="center">
      <form className="card" onSubmit={submit}>
        <h1 className="brand">{t("grid0")}</h1>
        <p className="muted">{mode === "login" ? t("Sign in") : t("Create your organization")}</p>
        {mode === "signup" && (
          <>
            <TextField placeholder={t("Organization name")} value={orgName} onChange={(e) => setOrgName(e.target.value)} required />
            <TextField placeholder={t("Your name")} value={displayName} onChange={(e) => setDisplayName(e.target.value)} required />
          </>
        )}
        <TextField type="email" placeholder={t("Email")} value={email} onChange={(e) => setEmail(e.target.value)} required />
        <TextField type="password" placeholder={t("Password (min 8)")} value={password} onChange={(e) => setPassword(e.target.value)} required />
        {error && <div className="error">{error}</div>}
        <Button variant="primary" type="submit" loading={busy}>
          {mode === "login" ? t("Sign in") : t("Sign up")}
        </Button>
        <Button
          variant="link"
          type="button"
          onClick={() => {
            setMode(mode === "login" ? "signup" : "login");
            setError(null);
          }}
        >
          {mode === "login" ? t("Need an organization? Sign up") : t("Have an account? Sign in")}
        </Button>
      </form>
    </div>
  );
}

// A document in the shared suite library (file0), as grid0 lists it.
type File0Doc = { id: string; title: string; created_at: string };

// The suite library (file0), surfaced in grid0's sidebar so you can open a
// spreadsheet that lives in the content plane — not just grid0's own. Opening
// imports a copy into grid0 (the server reads file0's `original` rendition and
// stores it as a new grid0 workbook), then grid0 opens it. Hidden when file0 is
// unreachable or the session carries no suite token (the fetch returns empty).
function File0Library({
  onOpen,
  onError,
}: {
  onOpen: (workbookId: string) => void;
  onError: (msg: string) => void;
}) {
  const [items, setItems] = useState<File0Doc[] | null>(null);
  const [busy, setBusy] = useState<string | null>(null);

  useEffect(() => {
    let live = true;
    fetch("/v1/file0/documents", { credentials: "include" })
      .then((r) => (r.ok ? (r.json() as Promise<File0Doc[]>) : []))
      .then((d) => live && setItems(d))
      .catch(() => live && setItems([]));
    return () => {
      live = false;
    };
  }, []);

  const open = async (docId: string) => {
    setBusy(docId);
    try {
      const r = await fetch(`/v1/file0/documents/${docId}/open`, {
        method: "POST",
        credentials: "include",
      });
      if (!r.ok) {
        onError(t("Couldn't open that document in grid0 — it may not be a spreadsheet."));
        return;
      }
      const created = (await r.json()) as { id: string };
      onOpen(created.id);
    } catch {
      onError(t("Couldn't open that document in grid0."));
    } finally {
      setBusy(null);
    }
  };

  if (!items || items.length === 0) return null;
  return (
    <>
      <h2 className="small muted">{t("Suite library (file0)")}</h2>
      <ul>
        {items.map((d) => (
          <li key={d.id}>
            <Button variant="link" onClick={() => void open(d.id)}>
              {d.title}
            </Button>
            <span className="muted small">
              {busy === d.id ? t("Opening…") : t("Open a copy in grid0")}
            </span>
          </li>
        ))}
      </ul>
    </>
  );
}

function Workspace({ identity, onLogout }: { identity: Identity; onLogout: () => void }) {
  const [workbooks, setWorkbooks] = useState<Workbook[]>([]);
  const [active, setActive] = useState<Workbook | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  // The shared Backstage (File-menu start screen). Open on demand, and whenever no
  // workbook is active — so the start screen is the backstage, like word0.
  const [menu, setMenu] = useState(false);
  const [menuPane, setMenuPane] = useState<"home" | "new" | "open">("home");
  // The local file a workbook was opened from (File System Access), so Save can
  // write straight back to it. Tracked per workbook id; null for others.
  const [openedHandle, setOpenedHandle] = useState<{ id: string; handle: FileSystemFileHandle } | null>(null);

  const refresh = useCallback(() => {
    api.listWorkbooks().then(setWorkbooks).catch((e) => setError(String(e)));
  }, []);

  useEffect(refresh, [refresh]);

  // Deep-link from the suite shell: `/app/?open=<file0-doc-id>` (clicking a .xlsx in
  // file0 routes here). Import that file0 document into grid0 and open it — the same
  // path File0Library uses — then strip the param so a reload doesn't re-import.
  useEffect(() => {
    const fileId = new URLSearchParams(window.location.search).get("open");
    if (!fileId) return;
    window.history.replaceState(null, "", window.location.pathname);
    void (async () => {
      try {
        const r = await fetch(`/v1/file0/documents/${encodeURIComponent(fileId)}/open`, {
          method: "POST",
          credentials: "include",
        });
        if (!r.ok) {
          setError(t("Couldn't open that document from the suite library."));
          return;
        }
        const created = (await r.json()) as { id: string };
        const list = await api.listWorkbooks();
        setWorkbooks(list);
        const wb = list.find((w) => w.id === created.id);
        if (wb) setActive(wb);
      } catch (e) {
        setError(String(e));
      }
    })();
  }, []);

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
      setMenu(false);
    } catch (e) {
      setError(String(e));
    }
  }

  // Write the open workbook's current bytes back onto the file0 document it was
  // opened from (edit in place over the content plane). Only offered when the
  // workbook has a `file0_id`; file0 enforces `edit` on the target.
  async function saveToSuite() {
    if (!active) return;
    setError(null);
    setNotice(null);
    try {
      await api.saveToSuite(active.id);
      setNotice(t("Saved to the suite library."));
    } catch (e) {
      setError(
        e instanceof ApiError
          ? e.status === 403
            ? t("You don't have permission to edit that document in the suite library.")
            : e.message
          : t("Couldn't save to the suite library."),
      );
    }
  }

  // While a file0-linked workbook is open, edit it in place: hold file0's edit lock
  // for the session (so a second editor is turned away), autosave the current bytes
  // back to the suite library periodically — not only on demand — and heartbeat the
  // lease. Closing the workbook (or unmount) flushes a final save and releases.
  const activeId = active?.id;
  const activeFile0Id = active?.file0_id;
  useEffect(() => {
    if (!activeId || !activeFile0Id) return;
    let alive = true;
    void api.lockSuite(activeId).catch((e) => {
      if (alive && e instanceof ApiError && e.status === 409) {
        setError(
          t(
            "Someone else is editing this workbook in the suite library; your changes won't be saved back until they finish.",
          ),
        );
      }
    });
    const heartbeat = window.setInterval(() => void api.lockSuite(activeId).catch(() => {}), 30000);
    const autosave = window.setInterval(() => void api.saveToSuite(activeId).catch(() => {}), 15000);
    return () => {
      alive = false;
      window.clearInterval(heartbeat);
      window.clearInterval(autosave);
      void api.saveToSuite(activeId).catch(() => {});
      void api.unlockSuite(activeId).catch(() => {});
    };
  }, [activeId, activeFile0Id]);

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
      setMenu(false);
    } catch (err) {
      setError(err instanceof ApiError ? `Import failed: ${err.message}` : String(err));
    }
  }

  // Open a local file through the File System Access API, keeping its handle so a
  // later Save writes back to the same file. Falls back to the hidden <input>
  // (import only, no handle) where the API is absent (Firefox/Safari).
  async function openFromDisk() {
    const picker = (window as unknown as { showOpenFilePicker?: OpenFilePicker }).showOpenFilePicker;
    if (!picker || inCrossOriginFrame()) {
      fileInput.current?.click();
      return;
    }
    let handle: FileSystemFileHandle;
    try {
      [handle] = await picker({
        types: [{ description: t("Spreadsheet"), accept: { "application/octet-stream": IMPORT_EXTS } }],
      });
    } catch (e) {
      if (e instanceof DOMException && e.name === "AbortError") return; // dismissed
      // The API exists but is blocked here (e.g. an iframe) — fall back to <input>.
      if (e instanceof DOMException && e.name === "SecurityError") {
        fileInput.current?.click();
        return;
      }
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
      setMenu(false);
    } catch (err) {
      setError(err instanceof ApiError ? `Open failed: ${err.message}` : String(err));
    }
  }

  async function logout() {
    await api.logout();
    onLogout();
  }

  const openWb = (wb: Workbook) => { setActive(wb); setMenu(false); };
  const showMenu = menu || !active;
  const openFromLibrary = async (id: string) => {
    try {
      const list = await api.listWorkbooks();
      setWorkbooks(list);
      const wb = list.find((w) => w.id === id);
      if (wb) openWb(wb);
    } catch (e) {
      setError(String(e));
    }
  };
  const recents = (
    <BackstageDocs>
      {workbooks.length === 0 && <li className="muted small">{t("None yet.")}</li>}
      {workbooks.map((wb) => (
        <BackstageDoc
          key={wb.id}
          title={wb.title}
          meta={`${wb.format} · ${tn("{n} sheet", "{n} sheets", wb.sheet_count, { n: wb.sheet_count })}`}
          active={active?.id === wb.id}
          onClick={() => openWb(wb)}
        />
      ))}
    </BackstageDocs>
  );

  return (
    <div className="app">
      {/* Match word0/pdf0: the topbar belongs to the workbook view. With no
          workbook open (or the File menu requested) the whole view is the
          shared Backstage rail — no chrome strip above it. */}
      {!showMenu && (
      <header className="topbar">
        {!EMBEDDED && (
          <>
            <span className="brand">{t("grid0")}</span>
            <span className="muted small">{t("org")} {identity.tenant_id.slice(0, 8)}</span>
            {/* Standalone only: in the suite shell the gateway owns the account
                chrome and the language setting, so we don't repeat the picker. */}
            <LocalePicker className="locale-picker" />
          </>
        )}
        <span className="spacer" />
        <input
          ref={fileInput}
          type="file"
          accept={IMPORT_EXTS.join(",")}
          style={{ display: "none" }}
          onChange={onImportFile}
        />
        <Button variant="ghost" size="sm" onClick={() => { setMenuPane("home"); setMenu(true); }}>{t("File")}</Button>
        {active?.file0_id && (
          <Button variant="ghost" size="sm" onClick={saveToSuite}>{t("Save to suite")}</Button>
        )}
        {!EMBEDDED && (
          <Button variant="link" onClick={logout}>
            {t("Sign out")}
          </Button>
        )}
      </header>
      )}
      {showMenu ? (
        <Backstage
          product={t("grid0")}
          accent="#16a34a"
          greeting={<CyclingGreeting />}
          sections={[
            { key: "home", label: t("Home") },
            { key: "new", label: t("New") },
            { key: "open", label: t("Open") },
          ]}
          active={menuPane}
          onSelect={(k) => setMenuPane(k as "home" | "new" | "open")}
          onBack={active ? () => setMenu(false) : undefined}
          backLabel={t("Back to workbook")}
        >
          {error && <div className="error">{error}</div>}
          {notice && <div className="notice">{notice}</div>}
          {menuPane === "home" && (
            <>
              <BackstageSectionHead title={t("New")} />
              <BackstageCards>
                <BackstageCard label={t("Blank workbook")} onClick={create} />
              </BackstageCards>
              <BackstageSectionHead title={t("Recent")} />
              {recents}
            </>
          )}
          {menuPane === "new" && (
            <>
              <BackstageSectionHead title={t("New workbook")} />
              <BackstageCards>
                <BackstageCard label={t("Blank workbook")} onClick={create} />
              </BackstageCards>
            </>
          )}
          {menuPane === "open" && (
            <>
              <div className="ui-backstage-actions">
                <Button variant="ghost" onClick={openFromDisk}>{t("Browse your computer…")}</Button>
              </div>
              <BackstageSectionHead title={t("Recent")} />
              {recents}
              <File0Library onOpen={openFromLibrary} onError={setError} />
            </>
          )}
        </Backstage>
      ) : (
        <main className="gridpane">
          {error && <div className="error">{error}</div>}
          {notice && <div className="notice">{notice}</div>}
          <Sheet
            key={active!.id}
            workbook={active!}
            onError={setError}
            fileHandle={openedHandle?.id === active!.id ? openedHandle.handle : null}
          />
        </main>
      )}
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
  // The current version, mirrored synchronously so the long-lived live-patch
  // handler (ADR 0005 Phase 2) sees our own writes immediately and skips the echo
  // for an edit we just made, rather than racing React's render. Every version
  // change goes through `applyVersion`.
  const versionRef = useRef(workbook.version);
  const applyVersion = useCallback((v: number) => {
    versionRef.current = v;
    setVersion(v);
  }, []);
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
  // The row/column bands the grid data is currently loaded for (inclusive,
  // absolute 0-based). Both track the viewport (see the band effects below), so a
  // deep scroll reads only the rows AND columns in view — 2-D O(viewport).
  const [loadBand, setLoadBand] = useState({ top: 0, bottom: INIT_ROWS - 1 });
  const [colBand, setColBand] = useState({ left: 0, right: INIT_COLS - 1 });
  // The sheet's scroll geometry (used extent + sparse line sizes, `workbook.sizes`),
  // the source of truth for the virtual row extent and row offsets.
  const [sizes, setSizes] = useState<SizesData | null>(null);
  // The scroll container's current scrollTop + measured height, which drive the
  // visible row band.
  const [scrollTop, setScrollTop] = useState(0);
  const [scrollLeft, setScrollLeft] = useState(0);
  const [viewportH, setViewportH] = useState(600);
  const [viewportW, setViewportW] = useState(800);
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

  const selRef = `${colLabel(sel.c)}${sel.r + 1}`;
  // The grid data is loaded for the 2-D band rows [loadBand.top..bottom] ×
  // columns [colBand.left..right], so an absolute cell (r, c) is at index
  // (r - gridTop, c - gridLeft) in it.
  const gridTop = loadBand.top;
  const gridLeft = colBand.left;
  const range = `${colLabel(colBand.left)}${loadBand.top + 1}:${colLabel(colBand.right)}${loadBand.bottom + 1}`;
  // The selection rectangle (bounding box of anchor + active cell).
  const r0 = Math.min(anchor.r, sel.r);
  const r1 = Math.max(anchor.r, sel.r);
  const c0 = Math.min(anchor.c, sel.c);
  const c1 = Math.max(anchor.c, sel.c);
  const multi = r0 !== r1 || c0 !== c1;
  // What ribbon commands act on: the whole rectangle when multi-cell, else the cell.
  const selRange = multi ? `${colLabel(c0)}${r0 + 1}:${colLabel(c1)}${r1 + 1}` : selRef;

  // ---- Virtual row model (ADR 0004) ----
  // The default row height and the sparse per-row overrides from `workbook.sizes`.
  const dRH = sizes?.defaultRowHeight || 20;
  const rowOverrides = sizes?.rowHeights ?? {};
  // How many rows to scroll over: the used extent plus room to grow, never fewer
  // than a screenful, capped at Excel's row maximum.
  const rowCount = Math.min(MAX_ROWS, Math.max((sizes?.rows ?? 0) + GROW_ROWS, MIN_VIRTUAL_ROWS));
  // Overrides sorted by index, so cumulative offsets take one pass.
  const sortedRowOv = useMemo(
    () =>
      Object.entries(rowOverrides)
        .map(([k, v]) => [Number(k), v] as [number, number])
        .sort((a, b) => a[0] - b[0]),
    [rowOverrides],
  );
  // A row's height (px): a live resize drag wins, else the sheet's size.
  const rowHeightAt = (r: number): number =>
    resize?.kind === "row" && resize.index === r ? resize.size : rowOverrides[r] ?? dRH;
  // Pixel offset of row r's top = r·default + Σ(override − default) for rows above r.
  const rowTop = (r: number): number => {
    let extra = 0;
    for (const [idx, h] of sortedRowOv) {
      if (idx < r) extra += h - dRH;
      else break;
    }
    return r * dRH + extra;
  };
  const totalHeight = rowTop(rowCount);
  // The row whose band contains pixel offset y, clamped to the extent.
  const rowAtOffset = (y: number): number => {
    let lo = 0;
    let hi = rowCount - 1;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (rowTop(mid + 1) <= y) lo = mid + 1;
      else hi = mid;
    }
    return lo;
  };
  // The rows to actually mount: the viewport band plus an overscan margin.
  const renderStart = Math.max(0, rowAtOffset(scrollTop) - OVERSCAN_ROWS);
  const renderEnd = Math.min(rowCount - 1, rowAtOffset(scrollTop + viewportH) + OVERSCAN_ROWS);

  // ---- Virtual column model (ADR 0004), mirroring the row model ----
  const dCW = sizes?.defaultColWidth || 64;
  const colOverrides = sizes?.colWidths ?? {};
  const colCount = Math.min(MAX_COLS, Math.max((sizes?.cols ?? 0) + GROW_COLS, MIN_VIRTUAL_COLS));
  const sortedColOv = useMemo(
    () =>
      Object.entries(colOverrides)
        .map(([k, v]) => [Number(k), v] as [number, number])
        .sort((a, b) => a[0] - b[0]),
    [colOverrides],
  );
  // A column's width (px): a live resize drag wins, else the sheet's size.
  const colW = (c: number): number =>
    resize?.kind === "col" && resize.index === c ? resize.size : colOverrides[c] ?? dCW;
  // Pixel offset of column c's left edge (within the grid, after the row gutter).
  const colLeft = (c: number): number => {
    let extra = 0;
    for (const [idx, w] of sortedColOv) {
      if (idx < c) extra += w - dCW;
      else break;
    }
    return c * dCW + extra;
  };
  const totalWidth = colLeft(colCount);
  const colAtOffset = (x: number): number => {
    let lo = 0;
    let hi = colCount - 1;
    while (lo < hi) {
      const mid = (lo + hi) >> 1;
      if (colLeft(mid + 1) <= x) lo = mid + 1;
      else hi = mid;
    }
    return lo;
  };
  // Columns to mount: the viewport band (scrollLeft is past the row gutter) + overscan.
  const cRenderStart = Math.max(0, colAtOffset(Math.max(0, scrollLeft - ROWNUM_W)) - OVERSCAN_COLS);
  const cRenderEnd = Math.min(colCount - 1, colAtOffset(Math.max(0, scrollLeft - ROWNUM_W) + viewportW) + OVERSCAN_COLS);

  // Grid data is loaded for the 2-D band at (gridTop, gridLeft), so absolute cell
  // (r, c) reads from (r - gridTop, c - gridLeft). A cell outside the band reads
  // as undefined (briefly, while a scroll's band re-read lands).
  const inputAt = (r: number, c: number): CellValue | undefined => grid?.inputs?.[r - gridTop]?.[c - gridLeft];
  const valueAt = (r: number, c: number): CellValue | undefined => grid?.values?.[r - gridTop]?.[c - gridLeft];
  const styleAt = (r: number, c: number): CellGridStyle | null | undefined => grid?.styles?.[r - gridTop]?.[c - gridLeft];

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
  //
  // Past `LARGE_DOC_BYTES` this is skipped entirely (ADR 0005 Phase 3): seeding
  // means downloading + parsing the whole workbook, the last O(document) client
  // cost. Large documents instead stay `localStale` and run off server viewport
  // reads — display, sizes, edits and undo all already fall back to the server on
  // that flag — so a big workbook opens in O(viewport), trading instant local
  // edits (a small/medium-doc optimisation) for a per-edit server round-trip.
  const seedLocal = useCallback(async () => {
    if (workbook.byte_len > LARGE_DOC_BYTES) {
      localStale.current = true; // never seed a large doc; serve it from the server
      return;
    }
    try {
      const bytes = await api.rawBytes(workbook.id);
      const ok = await engineRef.current!.load(workbook.format, bytes);
      localStale.current = !ok;
    } catch {
      localStale.current = true;
    }
  }, [workbook.id, workbook.format, workbook.byte_len]);

  // Workbook identity (or an external version bump): reset to the first sheet and
  // reload the workbook-wide bits (catalog, sheet list, client engine).
  useEffect(() => {
    applyVersion(workbook.version);
    setCanUndo(workbook.can_undo);
    setCanRedo(workbook.can_redo);
    setActiveSheet(0);
    loadCatalog();
    loadSheets();
    localStale.current = true;
    seedLocal();
  }, [workbook.id, workbook.version, workbook.can_undo, workbook.can_redo, loadCatalog, loadSheets, seedLocal, applyVersion]);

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

  // Drop the server's warm editing session when leaving this workbook, so it is
  // released promptly rather than waiting for the idle sweeper.
  useEffect(() => {
    const id = workbook.id;
    return () => {
      api.closeSession(id);
    };
  }, [workbook.id]);

  // The sheet's scroll geometry: from the local engine when live, else the server.
  // Reloaded on a version bump, so a resize or a row-extending edit updates the
  // virtual extent and offsets.
  const loadSizes = useCallback(async () => {
    const eng = engineRef.current;
    if (eng?.ready && !localStale.current) {
      const z = eng.sizes(activeSheet);
      if (z) {
        setSizes(z);
        return;
      }
    }
    try {
      setSizes(await api.sizes(workbook.id, activeSheet));
    } catch {
      /* keep the prior geometry */
    }
  }, [workbook.id, activeSheet]);
  useEffect(() => {
    loadSizes();
  }, [loadSizes, version]);

  // ---- Live multi-writer reconciliation (ADR 0005 Phase 2) ----
  // A peer's write (or an undo/redo) moves the workbook; the server publishes the
  // new version on the SSE stream and we re-pull its state here, keeping the
  // user's current sheet, selection and any in-progress edit. `expected_version`
  // is a hint now, so we simply re-base and re-read.
  //
  // The per-patch work stays O(viewport): we re-read the viewport/catalog/sheets
  // off the warm server session and mark the local WASM engine stale, but do NOT
  // re-pull the whole document on every patch. The full re-seed (needed to keep
  // instant local editing working, since the engine's change signal is
  // whole-workbook, not a cell region) is debounced, so a burst of peer edits
  // collapses to a single re-seed once it settles rather than one per patch.
  // (Lazy viewport hydration — dropping the full re-seed entirely — is Phase 3.)
  const reconciling = useRef(false);
  const pendingV = useRef(0);
  // The changed regions across patches not yet reconciled. `full` means a
  // structural/non-cell change (or a resync) landed, so the viewport is re-read
  // whole; otherwise `sheets` maps a sheet index to the list of tight rectangles its
  // edits touched (kept separate, not unioned, so disjoint edits re-read tightly).
  const pendingRegion = useRef<{ full: boolean; sheets: Map<number, Rect[]> }>({
    full: false,
    sheets: new Map(),
  });
  const reseedTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const scheduleReseed = useCallback(() => {
    if (reseedTimer.current !== undefined) clearTimeout(reseedTimer.current);
    reseedTimer.current = setTimeout(() => {
      reseedTimer.current = undefined;
      void (async () => {
        await seedLocal(); // re-sync the client engine so local editing is instant again
        await loadSizes(); // now prefers the fresh local engine
      })();
    }, RESEED_DEBOUNCE_MS);
  }, [seedLocal, loadSizes]);
  const reconcileRef = useRef<(v: number, force: boolean, region: ChangedRegion | null) => void>(
    () => {},
  );
  reconcileRef.current = (v, force, region) => {
    if (!force && v <= versionRef.current) return; // our own echo, or stale
    pendingV.current = Math.max(pendingV.current, v);
    // Fold this patch's region into the pending union. A resync or a `null` region
    // (structural / non-cell change) is absorbing — it forces a full re-read.
    const acc = pendingRegion.current;
    if (force || !region) {
      acc.full = true;
      acc.sheets.clear();
    } else if (!acc.full) {
      for (const s of region.sheets) {
        const rects: Rect[] = [];
        let bad = false;
        for (const r of s.ranges) {
          const rect = parseA1Range(r);
          if (!rect) {
            bad = true;
            break;
          }
          rects.push(rect);
        }
        if (bad) {
          acc.full = true;
          acc.sheets.clear();
          break;
        }
        const merged = (acc.sheets.get(s.sheet) ?? []).concat(rects);
        // Keep the rects separate, but collapse to one box past the cap so a long
        // burst can't grow the pending set without bound.
        acc.sheets.set(
          s.sheet,
          merged.length > MAX_PENDING_RECTS ? [merged.reduce(unionRect)] : merged,
        );
      }
    }
    if (reconciling.current) return; // a reconcile is running; it will pick up pendingV + region
    reconciling.current = true;
    // Re-read just what moved: the whole viewport on a full patch, else each changed
    // rectangle on the viewed sheet (clipped to the loaded band, read in parallel and
    // merged in), and nothing when every change is off-sheet or off-screen. Uses the
    // base band's own `range` to place each overlay, so a scroll mid-flight can't
    // misalign it.
    const reloadViewport = async (pass: { full: boolean; sheets: Map<number, Rect[]> }) => {
      if (pass.full) {
        await load();
        return;
      }
      const rects = pass.sheets.get(activeSheet);
      if (!rects || rects.length === 0) return; // nothing on the sheet in view changed
      const clipped = rects
        .map((rect) => ({
          top: Math.max(rect.top, loadBand.top),
          bottom: Math.min(rect.bottom, loadBand.bottom),
          left: Math.max(rect.left, colBand.left),
          right: Math.min(rect.right, colBand.right),
        }))
        .filter((r) => r.top <= r.bottom && r.left <= r.right); // drop fully off-screen rects
      if (clipped.length === 0) return; // every change is outside the loaded band
      try {
        const patches = await Promise.all(
          clipped.map(async (r) => ({
            r,
            patch: await api.readGrid(
              workbook.id,
              activeSheet,
              `${colLabel(r.left)}${r.top + 1}:${colLabel(r.right)}${r.bottom + 1}`,
            ),
          })),
        );
        setGrid((base) => {
          if (!base) return base;
          const origin = parseA1Range(base.range);
          if (!origin) return base;
          return patches.reduce(
            (acc, { r, patch }) => mergeGrid(acc, origin.top, origin.left, patch, r.top, r.left),
            base,
          );
        });
      } catch (e) {
        onError(String(e));
      }
    };
    void (async () => {
      try {
        let done = -1;
        while (pendingV.current > done) {
          done = pendingV.current;
          // Take and reset the accumulator for this pass; patches arriving during
          // it fold into a fresh one and the loop picks them up on the next turn.
          const pass = pendingRegion.current;
          pendingRegion.current = { full: false, sheets: new Map() };
          applyVersion(done);
          localStale.current = true; // local engine no longer matches; re-seeded (debounced) below
          await loadCatalog();
          if (pass.full) await loadSheets(); // only a full patch can be structural
          await reloadViewport(pass); // the viewport (narrowed to the changed region)
          await loadCell(selRef); // the ribbon's active-cell state
        }
      } finally {
        reconciling.current = false;
        scheduleReseed(); // one coalesced full re-seed once the patch burst settles
      }
    })();
  };

  // Subscribe to the workbook's live patch stream for its whole lifetime. Keyed
  // only on the workbook id so the connection isn't torn down as unrelated state
  // changes; the handler reads the latest reconcile via the ref.
  useEffect(() => {
    const id = workbook.id;
    const stop = api.watchVersions(
      id,
      (v, region) => reconcileRef.current(v, false, region),
      () => {
        // Fell behind the buffer: ask the server for the current version and
        // re-read from scratch regardless of what we last saw.
        api
          .openSession(id)
          .then((s) => reconcileRef.current(s.version, true, null))
          .catch(() => {});
      },
    );
    return () => {
      stop();
      // Don't let a debounced re-seed fire against a workbook we've left.
      if (reseedTimer.current !== undefined) clearTimeout(reseedTimer.current);
    };
  }, [workbook.id]);

  // Keep the loaded data band covering the rendered rows (+margin), re-reading
  // only when the viewport moves outside it — so row data stays O(viewport) and a
  // deep scroll reads the rows in view, not A1 outward.
  useEffect(() => {
    if (renderStart < loadBand.top || renderEnd > loadBand.bottom) {
      const top = Math.max(0, renderStart - LOAD_MARGIN);
      const bottom = Math.min(rowCount - 1, renderEnd + LOAD_MARGIN);
      if (top !== loadBand.top || bottom !== loadBand.bottom) setLoadBand({ top, bottom });
    }
  }, [renderStart, renderEnd, rowCount, loadBand.top, loadBand.bottom]);

  // The same, for columns: keep the loaded column band covering the rendered
  // columns (+margin), so a wide sheet reads only the columns in view.
  useEffect(() => {
    if (cRenderStart < colBand.left || cRenderEnd > colBand.right) {
      const left = Math.max(0, cRenderStart - COL_LOAD_MARGIN);
      const right = Math.min(colCount - 1, cRenderEnd + COL_LOAD_MARGIN);
      if (left !== colBand.left || right !== colBand.right) setColBand({ left, right });
    }
  }, [cRenderStart, cRenderEnd, colCount, colBand.left, colBand.right]);

  // Track the scroll container's height so the visible band is right.
  useEffect(() => {
    const el = gridRef.current;
    if (!el) return;
    const update = () => setViewportH(el.clientHeight);
    update();
    const ro = new ResizeObserver(update);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  // Keep the selected cell scrolled into view. The cell may be unmounted (outside
  // the virtual band) or below the loaded window, so this scrolls by the offset
  // model rather than relying on the DOM node.
  useEffect(() => {
    const el = gridRef.current;
    if (!el) return;
    const headH = dRH; // the sticky column-header strip is ~one row tall
    const top = rowTop(sel.r);
    const bottom = top + rowHeightAt(sel.r);
    if (top - headH < el.scrollTop) el.scrollTop = Math.max(0, top - headH);
    else if (bottom > el.scrollTop + el.clientHeight) el.scrollTop = bottom - el.clientHeight;
    let left = ROWNUM_W;
    for (let k = 0; k < sel.c; k++) left += colW(k);
    const right = left + colW(sel.c);
    if (left - ROWNUM_W < el.scrollLeft) el.scrollLeft = Math.max(0, left - ROWNUM_W);
    else if (right > el.scrollLeft + el.clientWidth) el.scrollLeft = right - el.clientWidth;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [sel.r, sel.c]);

  // Keep the formula bar showing the selected cell's raw input — but not while an
  // in-grid edit is open (that input owns the draft then).
  useEffect(() => {
    if (!editing) setFbValue(cellStr(inputAt(sel.r, sel.c)));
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
    const nr = Math.min(rowCount - 1, Math.max(0, fromR + dr));
    const nc = Math.min(colCount - 1, Math.max(0, fromC + dc));
    if (nr === fromR && nc === fromC) return;
    // Both loaded bands follow the render bands via their effects; the
    // selection-scroll effect brings the new active cell into view.
    select(nr, nc, extend);
  }

  // Select a whole column / row by clicking its header: the selection spans the
  // loaded window, the active cell is its first cell, and ribbon ops (and Delete)
  // then act on the line. Line insert/delete use explicit cols/rows, not this.
  function selectColumn(c: number) {
    // Active cell at the top of the column (anchor at the bottom), so the whole
    // loaded column highlights without the view jumping to the far row.
    setSel({ r: 0, c });
    setAnchor({ r: rowCount - 1, c });
    loadCell(`${colLabel(c)}1`);
    gridRef.current?.focus();
  }
  function selectRow(r: number) {
    setSel({ r, c: 0 });
    setAnchor({ r, c: colCount - 1 });
    loadCell(`A${r + 1}`);
    gridRef.current?.focus();
  }

  // Begin editing a cell. `seed` is the first character when editing starts by
  // typing (spreadsheet behaviour: select a cell and type to overwrite it);
  // omitted, editing opens on the cell's existing input (double-click / F2).
  function startEdit(r: number, c: number, seed?: string) {
    setSel({ r, c });
    setDraft(seed !== undefined ? seed : cellStr(inputAt(r, c)));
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
    const prev = cellStr(inputAt(r, c));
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
      applyVersion(v);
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
      applyVersion(v);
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
    const bytes = await exportBytes(format);
    if (!bytes) {
      download(format);
      return;
    }
    const name = `${workbook.title}.${format}`;
    const picker = (window as unknown as { showSaveFilePicker?: SaveFilePicker }).showSaveFilePicker;
    if (!picker || inCrossOriginFrame()) {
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
      for (let cc = c0; cc <= c1; cc++) row.push(inputAt(rr, cc) ?? "");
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
    const er = Math.min(rowCount - 1, or + h - 1);
    const ec = Math.min(colCount - 1, oc + w - 1);
    // The loaded bands follow the selection via their band effects.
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
        applyVersion(v);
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
      applyVersion(v);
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
    // Drive both virtual bands off the scroll position; the loaded data bands
    // follow via the band effects.
    setScrollTop(el.scrollTop);
    setScrollLeft(el.scrollLeft);
    setViewportH(el.clientHeight);
    setViewportW(el.clientWidth);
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
      applyVersion(res.version);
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
        setStatus(`${dir === "undo" ? t("Undid") : t("Redid")} ${res.label ?? ""}`.trim());
      } else {
        setStatus(dir === "undo" ? t("Nothing to undo") : t("Nothing to redo"));
      }
    } catch (e) {
      onError(e instanceof ApiError ? `${dir}: ${e.message}` : String(e));
    } finally {
      setBusy(false);
    }
  }

  // Insert or delete a whole column / row, targeting the line explicitly via
  // cols/rows so it does not depend on the (un-synced) server-side selection.
  async function lineOp(op: "insert" | "delete", kind: "col" | "row", index: number) {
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
      applyVersion(v);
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

  // (`colW` and the row-height model `rowHeightAt` are defined above, next to the
  // virtual row model, so the scroll-into-view effect can use them.)

  // Start a column/row resize. The document listeners are attached synchronously
  // here (not via an effect) so even a fast drag's move/up are never missed; the
  // live `size` re-renders the grid under the pointer, and release commits it to
  // the engine. The engine takes pixels (its own unit) and targets whole lines via
  // `cols`/`rows`. The override is held until the reload lands the real size, so
  // the line doesn't flash back.
  function startResize(kind: "col" | "row", index: number, e: ReactMouseEvent) {
    e.preventDefault();
    e.stopPropagation();
    const start = kind === "col" ? colW(index) : rowHeightAt(index);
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

  // The rows actually rendered: the virtual band [renderStart, renderEnd]. Rows
  // above/below are represented by spacer <tr>s so the scrollbar spans the full
  // extent while the DOM holds only the viewport.
  const visibleRows = Array.from({ length: renderEnd - renderStart + 1 }, (_, i) => renderStart + i);
  // The columns actually rendered: the virtual band [cRenderStart, cRenderEnd],
  // with left/right spacer cells (sized to the off-screen columns) so the
  // horizontal scrollbar spans the full extent while the DOM holds only the
  // viewport. The row spacers span all of these: gutter + left + visible + right.
  const visibleCols = Array.from({ length: cRenderEnd - cRenderStart + 1 }, (_, i) => cRenderStart + i);
  const leftColSpacer = colLeft(cRenderStart);
  const rightColSpacer = Math.max(0, totalWidth - colLeft(cRenderEnd + 1));
  const rowSpacerSpan = visibleCols.length + 3;
  const topSpacer = rowTop(renderStart);
  const bottomSpacer = Math.max(0, totalHeight - rowTop(renderEnd + 1));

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
          <Menu.Root>
            <Menu.Trigger className="download-btn">{t("Save ▾")}</Menu.Trigger>
            <Menu.Content align="end">
              {fileHandle && (
                <>
                  <Menu.Item onClick={saveCurrent} title={t("Write back to the opened file (Ctrl+S)")}>
                    {t("Save to {name}", { name: fileHandle.handle.name })}
                  </Menu.Item>
                  <Menu.Separator />
                </>
              )}
              {EXPORT_FORMATS.map((f) => (
                <Menu.Item key={f} onClick={() => saveToFile(f)}>
                  {t("Save as .{ext}", { ext: f })}
                </Menu.Item>
              ))}
              <Menu.Separator />
              {/* PDF is export-only (it doesn't round-trip back into the engine),
                  so it always goes through the server's renderer, never the
                  client WASM save. */}
              <Menu.Item onClick={() => download("pdf")} title={t("Render the whole workbook to a PDF (all sheets, charts included)")}>
                {t("Export as .pdf")}
              </Menu.Item>
            </Menu.Content>
          </Menu.Root>
        </div>
      </div>
      <div className="formulabar">
        <IconButton
          className="histbtn"
          icon={<span>↶</span>}
          label={t("Undo")}
          title={t("Undo (Ctrl+Z)")}
          disabled={!canUndo || busy}
          onClick={() => history("undo")}
        />
        <IconButton
          className="histbtn"
          icon={<span>↷</span>}
          label={t("Redo")}
          title={t("Redo (Ctrl+Y)")}
          disabled={!canRedo || busy}
          onClick={() => history("redo")}
        />
        <span className="namebox" title={t("Selected cell")}>{selRef}</span>
        <span className="fxmark">{t("fx")}</span>
        <TextField
          className="fx"
          value={fbValue}
          placeholder={t("value or =formula")}
          onChange={(e) => setFbValue(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              commitFormulaBar();
            } else if (e.key === "Escape") {
              e.preventDefault();
              setFbValue(cellStr(inputAt(sel.r, sel.c)));
              gridRef.current?.focus();
            }
          }}
        />
      </div>
      <div className="gridscroll" ref={gridRef} tabIndex={0} onKeyDown={onGridKeyDown} onPaste={onGridPaste} onScroll={onGridScroll}>
        <table
          className={`sheet${resize ? ` resizing-${resize.kind}` : ""}`}
          style={{ width: ROWNUM_W + totalWidth }}
        >
          <colgroup>
            <col style={{ width: ROWNUM_W }} />
            <col style={{ width: leftColSpacer }} />
            {visibleCols.map((c) => (
              <col key={c} style={{ width: colW(c) }} />
            ))}
            <col style={{ width: rightColSpacer }} />
          </colgroup>
          <thead>
            <tr>
              <th className="corner" />
              <th aria-hidden="true" className="hspacer" style={{ padding: 0, border: 0 }} />
              {visibleCols.map((c) => (
                <ContextMenu.Root key={c}>
                  <ContextMenu.Trigger
                    render={
                      <th
                        className={`colhdr${c >= c0 && c <= c1 ? " selhdr" : ""}`}
                        title={t("Click to select column · right-click for Insert/Delete")}
                        onClick={() => selectColumn(c)}
                        onContextMenu={() => selectColumn(c)}
                      >
                        {colLabel(c)}
                        <span
                          className="col-resize"
                          title={t("Drag to resize column")}
                          onMouseDown={(e) => startResize("col", c, e)}
                          onClick={(e) => e.stopPropagation()}
                          onDoubleClick={(e) => e.stopPropagation()}
                        />
                      </th>
                    }
                  />
                  <ContextMenu.Content>
                    <ContextMenu.Item onClick={() => lineOp("insert", "col", c)}>
                      {t("Insert column left")}
                    </ContextMenu.Item>
                    <ContextMenu.Item danger onClick={() => lineOp("delete", "col", c)}>
                      {t("Delete column {col}", { col: colLabel(c) })}
                    </ContextMenu.Item>
                  </ContextMenu.Content>
                </ContextMenu.Root>
              ))}
              <th aria-hidden="true" className="hspacer" style={{ padding: 0, border: 0 }} />
            </tr>
          </thead>
          <tbody>
            {topSpacer > 0 && (
              <tr aria-hidden="true" className="vspacer">
                <td colSpan={rowSpacerSpan} style={{ height: topSpacer, padding: 0, border: 0 }} />
              </tr>
            )}
            {visibleRows.map((r) => (
              <tr key={r} style={{ height: rowHeightAt(r) }}>
                <ContextMenu.Root>
                  <ContextMenu.Trigger
                    render={
                      <th
                        className={`rownum${r >= r0 && r <= r1 ? " selhdr" : ""}`}
                        title={t("Click to select row · right-click for Insert/Delete")}
                        onClick={() => selectRow(r)}
                        onContextMenu={() => selectRow(r)}
                      >
                        {r + 1}
                        <span
                          className="row-resize"
                          title={t("Drag to resize row")}
                          onMouseDown={(e) => startResize("row", r, e)}
                          onClick={(e) => e.stopPropagation()}
                        />
                      </th>
                    }
                  />
                  <ContextMenu.Content>
                    <ContextMenu.Item onClick={() => lineOp("insert", "row", r)}>
                      {t("Insert row above")}
                    </ContextMenu.Item>
                    <ContextMenu.Item danger onClick={() => lineOp("delete", "row", r)}>
                      {t("Delete row {n}", { n: r + 1 })}
                    </ContextMenu.Item>
                  </ContextMenu.Content>
                </ContextMenu.Root>
                <td aria-hidden="true" className="hspacer" style={{ padding: 0, border: 0 }} />
                {visibleCols.map((c) => {
                  const isEditing = editing?.r === r && editing?.c === c;
                  const isSel = sel.r === r && sel.c === c;
                  const inRange = multi && !isSel && r >= r0 && r <= r1 && c >= c0 && c <= c1;
                  return (
                    <td
                      key={c}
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
                      style={isEditing ? undefined : cellCss(styleAt(r, c))}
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
                        cellStr(valueAt(r, c))
                      )}
                    </td>
                  );
                })}
                <td aria-hidden="true" className="hspacer" style={{ padding: 0, border: 0 }} />
              </tr>
            ))}
            {bottomSpacer > 0 && (
              <tr aria-hidden="true" className="vspacer">
                <td colSpan={rowSpacerSpan} style={{ height: bottomSpacer, padding: 0, border: 0 }} />
              </tr>
            )}
          </tbody>
        </table>
      </div>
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
        <IconButton
          className="sheettab-add"
          icon={<span>+</span>}
          label={t("Add sheet")}
          onClick={addSheet}
          disabled={busy}
        />
      </div>
    </div>
  );
}
