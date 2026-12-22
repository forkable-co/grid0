/// <reference types="vite/client" />
// The vendored WordCraft icon set, shared with word0 (see icons/ATTRIBUTION.md).
// The SVGs draw with `currentColor`, so they theme with the surrounding text
// colour. Vite inlines them as raw strings at build time via a glob import, so a
// lookup is synchronous and there is no network request per icon.

const raw = import.meta.glob<string>("./icons/*.svg", {
  query: "?raw",
  import: "default",
  eager: true,
});

// Map "bold" -> the file's raw SVG markup, keyed by base name.
const byName: Record<string, string> = {};
for (const [path, svg] of Object.entries(raw)) {
  const name = path.replace(/^.*\/([^/]+)\.svg$/, "$1");
  byName[name] = svg;
}

// GridCraft command ids whose last segment doesn't match an icon file name. The
// id's last segment is tried first (so `home.bold`, `home.alignLeft`, `edit.copy`,
// `edit.undo`, … already resolve); these cover the rest where a good icon exists.
const COMMAND_ICON_OVERRIDES: Record<string, string> = {
  "home.strikethrough": "strike",
  "home.fontColor": "fontcolor",
  "home.fillColor": "highlight",
  "home.increaseFontSize": "grow",
  "home.decreaseFontSize": "shrink",
  "home.mergeCenter": "merge",
  "home.mergeAcross": "merge",
  "home.mergeCells": "merge",
  "home.unmergeCells": "splitCells",
  "home.doubleUnderline": "underline",
  "edit.formatPainter": "painter-fill",
  "edit.pasteSpecial": "paste",
  "home.drawBorder": "borderPainter",
  "home.formatAsTable": "table",
  "home.clearContents": "eraser",
  "home.clearFormats": "eraser",
  "home.clearAll": "eraser",
  "home.clearComments": "eraser",
  "home.clearHyperlinks": "eraser",
  "edit.clearContents": "eraser",
  "edit.clearAll": "eraser",
  "edit.clearFormats": "eraser",
  "edit.clearComments": "eraser",
  "edit.clearHyperlinks": "eraser",
  "data.sortAscending": "sort",
  "data.sortDescending": "sort",
  "data.sort": "sort",
  "home.insertColumns": "columns",
  "home.rowHeight": "rowHeight",
  "home.increaseIndent": "indent",
  "home.decreaseIndent": "outdent",
  "insert.pictures": "picture",
  "insert.onlinePictures": "onlinePicture",
  "insert.shapes": "addShape",
  "insert.function": "formula",
  "formulas.insertFunction": "formula",
  "formulas.autoSum": "formula",
  "review.newComment": "comment",
  "view.freezePanes": "arrangeAll",
};

/** The raw SVG markup for a name, or null. */
export function iconSvg(name: string): string | null {
  return byName[name] ?? null;
}

/** The best icon name for a command id: an override, else its last segment if
 *  that names an icon, else null (the caller falls back to a text label). */
export function iconForCommand(commandId: string): string | null {
  const override = COMMAND_ICON_OVERRIDES[commandId];
  if (override && byName[override]) return override;
  const seg = commandId.split(".").pop() ?? commandId;
  return byName[seg] ? seg : null;
}
