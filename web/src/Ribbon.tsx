// The GridCraft-style command ribbon, styled after word0's ribbon. A fixed tab
// strip over each tab's groups of buttons (full layout generated from the engine
// catalog — ribbonLayout.ts).
//
// Enablement is NOT a hand-maintained allow-list: every button is lit (or greyed,
// with the engine's own reason) straight from the live `engine.commands` catalog
// for the current workbook, so the ribbon can never drift from what the engine can
// actually do. Clicking runs the command through `engine.execute`; the honest
// outcome (changed / dialog-only / refused) is reported by the caller.
//
// A handful of Home commands need one parameter the engine can't guess (font
// name/size, font/fill colour, number format, row height, column width, …). Those
// render a small word0-style dropdown/picker that supplies the parameter, turning
// a would-be dialog into a working action.

import { useEffect, useRef, useState } from "react";
import type { CellInfo, EngineCmd } from "./api";
import { RIBBON } from "./ribbonLayout";
import { Icon } from "./Icon";
import { iconForCommand } from "./icons";

type Picker =
  | { kind: "options"; paramKey: string; options: { label: string; value: string | number }[] }
  | { kind: "color"; paramKey: string }
  | { kind: "text"; paramKey: string; placeholder: string }
  | { kind: "number"; paramKey: string; placeholder: string };

const FONTS = [
  "Calibri",
  "Arial",
  "Times New Roman",
  "Courier New",
  "Georgia",
  "Verdana",
  "Trebuchet MS",
];
const SIZES = [8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 36, 48, 72];
const NUMBER_FORMATS = [
  "General",
  "Number",
  "Currency",
  "Accounting",
  "Short Date",
  "Long Date",
  "Time",
  "Percentage",
  "Fraction",
  "Scientific",
  "Text",
];
// A compact Office-ish swatch palette; the engine takes any #RRGGBB hex.
const SWATCHES = [
  "#000000", "#444444", "#888888", "#CCCCCC", "#FFFFFF", "#C00000",
  "#E11D48", "#F97316", "#F59E0B", "#10B981", "#0EA5E9", "#2563EB",
  "#6366F1", "#8B5CF6", "#EC4899", "#64748B", "#22C55E", "#EAB308",
];

// Commands whose single missing parameter a picker supplies. Everything else
// dispatches directly (its target is the selected range).
const PICKERS: Record<string, Picker> = {
  "home.fontName": { kind: "options", paramKey: "name", options: FONTS.map((f) => ({ label: f, value: f })) },
  "home.fontSize": { kind: "options", paramKey: "size", options: SIZES.map((n) => ({ label: String(n), value: n })) },
  "home.fontColor": { kind: "color", paramKey: "color" },
  "home.fillColor": { kind: "color", paramKey: "color" },
  "sheet.tabColor": { kind: "color", paramKey: "color" },
  "home.numberFormat": {
    kind: "options",
    paramKey: "format",
    options: NUMBER_FORMATS.map((f) => ({ label: f, value: f })),
  },
  "home.rowHeight": { kind: "number", paramKey: "points", placeholder: "Row height (points)" },
  "home.columnWidth": { kind: "number", paramKey: "chars", placeholder: "Column width (chars)" },
  "home.defaultWidth": { kind: "number", paramKey: "width", placeholder: "Default width (chars)" },
  "view.zoom": { kind: "number", paramKey: "percent", placeholder: "Zoom %" },
  "sheet.rename": { kind: "text", paramKey: "name", placeholder: "New sheet name" },
  "home.newCellStyle": { kind: "text", paramKey: "name", placeholder: "Cell style name" },
  "edit.find": { kind: "text", paramKey: "what", placeholder: "Find what" },
  "edit.goTo": { kind: "text", paramKey: "reference", placeholder: "Reference e.g. B5" },
};

// Toggle buttons whose "on" state the toolbar reflects from the active cell. The
// engine serialises its enums by variant name (Underline = "None" | "Single" |
// "Double" | "SingleAccounting" | "DoubleAccounting"; horizontal align
// capitalised), so match those, not lower-case guesses.
function activeState(command: string, info: CellInfo | null): boolean {
  const f = info?.style?.font;
  const u = typeof f?.underline === "string" ? f.underline : "None";
  const h = String(info?.style?.align?.h ?? "").toLowerCase();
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
  catalog,
  busy,
  onRun,
}: {
  activeCell: string;
  cellInfo: CellInfo | null;
  catalog: Record<string, EngineCmd>;
  busy: boolean;
  onRun: (command: string, params?: Record<string, unknown>) => void;
}) {
  const [tab, setTab] = useState("Home");
  const [openPicker, setOpenPicker] = useState<string | null>(null);
  const ribbonRef = useRef<HTMLDivElement>(null);
  const current = RIBBON.find((t) => t.name === tab) ?? RIBBON[0];
  const catalogLoaded = Object.keys(catalog).length > 0;

  // Close an open picker on an outside click or Escape.
  useEffect(() => {
    if (!openPicker) return;
    const onDoc = (e: MouseEvent) => {
      if (!ribbonRef.current?.contains(e.target as Node)) setOpenPicker(null);
    };
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && setOpenPicker(null);
    document.addEventListener("mousedown", onDoc);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDoc);
      document.removeEventListener("keydown", onKey);
    };
  }, [openPicker]);

  function fire(command: string, params?: Record<string, unknown>) {
    setOpenPicker(null);
    onRun(command, params);
  }

  return (
    <div className="ribbon" ref={ribbonRef}>
      <div className="ribbon-tabs">
        {RIBBON.map((t) => (
          <button key={t.name} className={t.name === tab ? "on" : ""} onClick={() => setTab(t.name)}>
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
                const info = catalog[it.command];
                const picker = PICKERS[it.command];
                // Enabled straight from the engine: unknown-until-loaded ⇒ disabled.
                const enabled = catalogLoaded && (info?.enabled ?? false);
                const armed = enabled && activeState(it.command, cellInfo);
                const reason = !catalogLoaded
                  ? "loading…"
                  : info
                    ? info.disabled_reason || `${it.label} (${it.command})`
                    : `${it.label} — not in this engine build`;
                const title = enabled ? `${it.label} (${it.command})` : `${it.label} — ${reason}`;
                const icon = iconForCommand(it.command);
                return (
                  <span className="ribbon-item" key={it.command}>
                    <button
                      className={`ribbon-btn has-icon${armed ? " armed" : ""}${picker ? " rb-has-menu" : ""}`}
                      disabled={!enabled || busy}
                      title={title}
                      aria-haspopup={picker ? "menu" : undefined}
                      aria-expanded={picker ? openPicker === it.command : undefined}
                      onClick={() =>
                        picker
                          ? setOpenPicker(openPicker === it.command ? null : it.command)
                          : fire(it.command)
                      }
                    >
                      {icon && <Icon name={icon} className="rb-icon" />}
                      <span className="rb-label">
                        {it.label}
                        {picker && <span className="rb-caret">▾</span>}
                      </span>
                    </button>
                    {picker && openPicker === it.command && (
                      <PickerMenu
                        picker={picker}
                        onPick={(value) => fire(it.command, { [picker.paramKey]: value })}
                      />
                    )}
                  </span>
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

function PickerMenu({
  picker,
  onPick,
}: {
  picker: Picker;
  onPick: (value: string | number) => void;
}) {
  const [text, setText] = useState("");

  if (picker.kind === "color") {
    return (
      <div className="ribbon-menu ribbon-swatches" role="menu">
        {SWATCHES.map((c) => (
          <button
            key={c}
            className="ribbon-swatch"
            style={{ background: c }}
            title={c}
            onClick={() => onPick(c)}
          />
        ))}
      </div>
    );
  }

  if (picker.kind === "options") {
    return (
      <div className="ribbon-menu" role="menu">
        {picker.options.map((o) => (
          <button key={String(o.value)} className="ribbon-menu-item" onClick={() => onPick(o.value)}>
            {o.label}
          </button>
        ))}
      </div>
    );
  }

  // text / number: a one-field form.
  const numeric = picker.kind === "number";
  return (
    <form
      className="ribbon-menu ribbon-input"
      onSubmit={(e) => {
        e.preventDefault();
        const v = text.trim();
        if (!v) return;
        onPick(numeric ? Number(v) : v);
      }}
    >
      <input
        autoFocus
        type={numeric ? "number" : "text"}
        placeholder={picker.placeholder}
        value={text}
        onChange={(e) => setText(e.target.value)}
      />
      <button type="submit">Apply</button>
    </form>
  );
}
