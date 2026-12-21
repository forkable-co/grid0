// The GridCraft-style command ribbon, styled after word0's ribbon. A fixed tab
// strip over each tab's groups of buttons (full layout generated from the engine
// catalog — ribbonLayout.ts). A button runs its engine command against the
// selected cell via the command's `range` param. Only the commands in WIRED are
// enabled in this slice (Home's self-contained format/align/number commands);
// everything else renders disabled until wired (see docs/ribbon-parity.md).
//
// Commands that need session continuity (clipboard copy/paste, undo/redo) or a
// picker/dialog (font name/size, colours, borders, number-format menu) are NOT in
// WIRED yet — v0 runs each command in a fresh stateless engine session, so a
// cross-request clipboard/history can't work until the live-session slice lands.

import { useState } from "react";
import type { CellInfo } from "./api";
import { RIBBON } from "./ribbonLayout";

// Commands this slice knows how to run: self-contained (they carry their target
// as `range`) and stateless-safe. Each runs with `{ range: <selected cell> }`.
const WIRED = new Set<string>([
  // Font
  "home.bold",
  "home.italic",
  "home.underline",
  "home.doubleUnderline",
  "home.strikethrough",
  "home.superscript",
  "home.subscript",
  "home.increaseFontSize",
  "home.decreaseFontSize",
  // Alignment
  "home.alignTop",
  "home.alignMiddle",
  "home.alignBottom",
  "home.alignLeft",
  "home.alignCenter",
  "home.alignRight",
  "home.wrapText",
  "home.mergeCenter",
  "home.mergeAcross",
  "home.mergeCells",
  "home.unmergeCells",
  "home.increaseIndent",
  "home.decreaseIndent",
  // Number
  "home.accounting",
  "home.percent",
  "home.comma",
  "home.increaseDecimal",
  "home.decreaseDecimal",
  // Editing — Clear
  "edit.clearContents",
  "edit.clearFormats",
  "edit.clearAll",
]);

// Toggle buttons whose "on" state the toolbar reflects from the active cell.
// The engine serialises its enums by variant name (Underline = "None" | "Single"
// | "Double" | "SingleAccounting" | "DoubleAccounting"; horizontal align
// capitalised), so match those, not lower-case guesses.
function activeState(command: string, info: CellInfo | null): boolean {
  const f = info?.style?.font;
  const u = typeof f?.underline === "string" ? f.underline : "None";
  const h = String(info?.style?.align?.horizontal ?? "").toLowerCase();
  switch (command) {
    case "home.bold":
      return f?.bold === true;
    case "home.italic":
      return f?.italic === true;
    case "home.underline":
      return u === "Single" || u === "SingleAccounting";
    case "home.doubleUnderline":
      return u === "Double" || u === "DoubleAccounting";
    case "home.strikethrough":
      return f?.strike === true;
    case "home.alignLeft":
      return h === "left";
    case "home.alignCenter":
      return h === "center";
    case "home.alignRight":
      return h === "right";
    default:
      return false;
  }
}

export function Ribbon({
  activeCell,
  cellInfo,
  busy,
  onRun,
}: {
  activeCell: string;
  cellInfo: CellInfo | null;
  busy: boolean;
  onRun: (command: string) => void;
}) {
  const [tab, setTab] = useState("Home");
  const current = RIBBON.find((t) => t.name === tab) ?? RIBBON[0];

  return (
    <div className="ribbon">
      <div className="ribbon-tabs">
        {RIBBON.map((t) => (
          <button
            key={t.name}
            className={t.name === tab ? "on" : ""}
            onClick={() => setTab(t.name)}
          >
            {t.name}
          </button>
        ))}
        <span className="ribbon-cellref" title="Selected cell">
          {activeCell}
        </span>
      </div>

      <div className="ribbon-groups">
        {current.groups.map((g) => (
          <div className="ribbon-group" key={g.name}>
            <div className="ribbon-buttons">
              {g.items.map((it) => {
                const wired = WIRED.has(it.command);
                const armed = wired && activeState(it.command, cellInfo);
                return (
                  <button
                    key={it.command}
                    className={`ribbon-btn${armed ? " armed" : ""}`}
                    disabled={!wired || busy}
                    title={
                      wired
                        ? `${it.label} (${it.command})`
                        : `${it.label} — not wired yet`
                    }
                    onClick={() => onRun(it.command)}
                  >
                    <span className="rb-label">{it.label}</span>
                  </button>
                );
              })}
            </div>
            <div className="ribbon-group-name">{g.name}</div>
          </div>
        ))}
      </div>
    </div>
  );
}
