# ADR 0004 — Scaling the editable grid: virtualized DOM, not a canvas

- **Status:** Proposed (design pass; no code yet)
- **Date:** 2026-12-23
- **Deciders:** grid0 maintainers
- **Context tags:** grid, rendering, performance, accessibility, frontend

## Context

The editable grid (`web/src/App.tsx`) renders a real DOM `<table class="sheet">`
inside a scroll container (`.gridscroll`). Every loaded cell is a live `<td>`:
there is **no node recycling**. To keep that bounded it loads a window anchored at
**A1** (`viewRange` → `A1:<col><row>`) that grows lazily on scroll / arrow / paste,
hard-capped at **`MAX_ROWS = 500` × `MAX_COLS = 52`** (through column AZ). At the
cap that is ~26,000 `<td>` nodes plus their styles — already enough to make scroll
and re-render sluggish — and a spreadsheet goes to **1,048,576 × 16,384**. So the
cap is a visible product ceiling, and the full-DOM render is why the cap has to be
low.

The grid reads its data from the engine through `api.readGrid` → `workbook.read`
(`sheet.read`), returning `GridData` (values / inputs / per-cell `styles`, plus
`colWidths` / `rowHeights` / `defaultColWidth` / `defaultRowHeight`). Since ADR
0003 the read is served **locally from the WASM engine** when it is live, so a
viewport read is already cheap and off the network.

The roadmap names this slice "interactive canvas grid." But **ADR 0003 explicitly
deferred a canvas** — *"Phase 3, only if needed, should the DOM grid not keep up at
scale — likely unnecessary since grid0 does not rasterise."* This ADR takes that
question head-on: the thing we actually need is **cell virtualization** (render only
what's visible and lift the cap); the open decision is *how* — recycle DOM, or
draw to a `<canvas>`.

## Decision

**Virtualize the existing DOM grid; do not move to a canvas.** Render only the
cells in (and just around) the viewport, recycling DOM nodes as the user scrolls,
and read only the visible range from the engine. Remove the 500×52 cap in favour of
the true sheet bounds. A canvas renderer stays deferred behind a measured trigger
(see *Options*), not adopted up front.

### Why virtualized DOM over canvas

- **Accessibility is a correctness requirement here** (`accessibility.md`,
  WCAG 2.2 AA): native semantics (`role="grid"`/`gridcell`, focus, labels) and
  keyboard operation come for free with DOM and must be *rebuilt from scratch* on a
  canvas (which is opaque to assistive tech). A canvas grid would regress a shipped
  guarantee.
- **Reuse / least mechanism** (`core.md` reuse principle): grid0 deliberately does
  **not** rasterise (ADR 0003) — it has no font bundle, text-layout or canvas
  stack, and the whole point of the DOM grid was to avoid word0's rasteriser. Cell
  styling, text wrapping, borders, number formats and the in-cell editor are
  already CSS/DOM; a canvas re-implements all of it (text metrics, clipping,
  hit-testing, IME/editor overlay) for no functional gain at the sizes a virtualized
  DOM comfortably handles.
- **The expensive part is node count, not pixels.** Today's cost is ~26k persistent
  nodes; virtualization cuts the live set to the viewport (~a few hundred cells) +
  a small overscan, which is the actual fix. Canvas only wins once *per-frame draw of
  a few hundred DOM cells* can't hit the frame budget — a regime grid0 is nowhere
  near.
- **It composes with what exists:** the windowed read, the WASM engine, sticky
  headers, resize drags and selection are all already DOM; virtualization changes
  *which* rows/cols are mounted, not the rendering model.

## Comparison with word0 (the sibling that *does* rasterise)

word0 is the app that took the "render surface" route, so it's the sharpest
reference — and it *supports* this decision rather than contradicting it.

- **word0's model:** WordCraft lays out and **rasterises each page to a PNG on the
  server** (`GET /v1/documents/{id}/pages/{page}` → `render_page_png`); the SPA shows
  them as `<img src={api.pageUrl(id, page, version, scale)}>`. Page images are keyed
  on a per-page content fingerprint so an unchanged page keeps an identical,
  HTTP-cached URL, and re-rasters happen in a burst once editing pauses — never
  blocking the visible page. It virtualizes **by page**: an IntersectionObserver
  mounts only the pages in/near the viewport (`activePages` + overscan).
- **Why word0 rasterises:** a word processor is **WYSIWYG paginated print** — exact
  fonts, kerning, justification and page breaks. That fidelity can only come from the
  layout/raster engine, so word0 pays for it: a ~52 MB wasm (fonts + rasteriser), a
  server PNG endpoint, an image cache, and a separate text view for accessibility
  (an `<img>` is opaque to a screen reader).
- **Why grid0 doesn't:** a spreadsheet grid is a **regular lattice of cells** whose
  styling (fonts, fills, borders, number formats, alignment, wrap) is fully
  CSS-expressible, with no pagination and no print-fidelity requirement on the
  editing surface. So grid0 renders **structured cell data as DOM**, and keeps native
  grid semantics for free.
- **The shared lesson:** *both* apps virtualize the viewport with overscan — the
  disagreement is only the **unit** (word0: a page image; grid0: a cell/row-col
  window), and that unit is dictated by the render model, not by preference. And
  crucially, **neither sibling draws text to an HTML5 `<canvas>`**: the house
  patterns are "DOM for structured content" and "server-rasterised images for
  print-fidelity pages." A browser-side drawing-canvas grid would be a *third*,
  net-new rendering model for the suite — taking on word0's rasterisation-style costs
  (custom text/clip/hit-test + an a11y regression) without word0's forcing function
  (print fidelity). That's the case against option B in one line.
- **What grid0 borrows from word0:** the viewport-virtualization discipline
  (observer/offset + overscan + an `active` set), and the "re-read only what changed,
  once edits settle" caching stance — grid0's analogue is the WASM engine serving
  viewport reads locally and versioned reads, so it needs no image cache at all.

## Approach (for the build slices that follow)

1. **Viewport → visible range.** Maintain cumulative pixel offsets for columns and
   rows (prefix sums over sizes; defaults past the known region). From
   `scrollTop/scrollLeft` + viewport size, binary-search the first/last visible
   line and render that span plus an overscan margin. This replaces the A1-anchored
   `viewRange` + `MAX_ROWS/COLS` cap with a *viewport-anchored* window.
2. **Read contract.** `workbook.read` must serve an **arbitrary** range (not
   A1-origin) and the client must know the window's **pixel origin**. Two sub-parts:
   (a) `sheet.read {range}` already takes any range — confirm/extend it to return
   sizes for the window's lines; (b) the client needs each sheet's size overrides to
   build the prefix sums without reading the whole sheet — add a cheap
   `sheet.lineSizes` (or fold non-default col/row sizes into `workbook.inspect`) so
   offsets are exact without materialising 1M rows. Keep the change in the shared
   `grid0-sheet` bridge so server and WASM stay one source of truth.
3. **Rendering.** Render the visible block as absolutely-positioned rows/cells
   (translate by the window origin) inside a spacer sized to the full sheet, so the
   native scrollbar reflects true extent. Keep `<table>`/`role=grid` semantics (an
   ARIA grid does not require a contiguous DOM table; set `aria-rowcount`/
   `aria-colcount` + per-cell `aria-rowindex`/`aria-colindex`). Sticky header
   strips (column letters / row numbers) render as their own virtualized strips,
   scroll-synced to the body.
4. **Selection & editor as overlays.** Draw the selection rectangle and the active
   in-cell editor as **absolutely-positioned overlays** over the cell layer, keyed
   to logical (r,c) → pixel rect, not to a specific `<td>`. This decouples them from
   node recycling (a selected cell scrolled out of view keeps a correct overlay) and
   removes the `selCellRef.scrollIntoView` coupling.
5. **Keyboard / a11y pass.** Arrow/Tab/Enter/Page nav drives the viewport (scroll
   the target into view by offset math, not by relying on a mounted node); focus
   management and a screen-reader pass are part of the slice, per `accessibility.md`.
6. **Library vs hand-roll.** Prefer a thin hand-rolled windowing layer (the offset
   math above) over a grid framework, to keep rendering/styling in-house and avoid a
   heavy dep. **TanStack Virtual** (MIT; 2-axis, variable sizes) is the fallback to
   evaluate if the hand-rolled version gets fiddly — decide in the first slice, not
   now.

## Options considered

- **A. Virtualized DOM (chosen).** Recycle viewport nodes; keep CSS/DOM rendering,
  native a11y and the editor overlay. Handles the realistic ceiling; incremental on
  the current grid.
- **B. Canvas (`<canvas>`) renderer.** Draw cells directly; custom text/clip/
  hit-test/editor/a11y. Highest raw scroll throughput, but re-implements the entire
  render + accessibility stack grid0 intentionally doesn't have, and regresses WCAG.
  **Deferred**, with an explicit trigger: adopt only if profiling a virtualized DOM
  shows it cannot hold the frame budget at realistic density/scroll speed on target
  hardware (e.g. dense styled viewports, fast fling scroll) — measured, not assumed.
- **C. Hybrid (canvas cell layer + DOM overlay for editor/selection).** Splits the
  difference but still carries the canvas text/style/draw cost and a second
  rendering path. Not worth it unless B's trigger fires.

## Phasing

- **Slice 1 — windowing spine (no cap).** Offset index + viewport→range math +
  recycled row/cell rendering + viewport-anchored read; lift `MAX_ROWS/COLS` to the
  true bounds. Sticky headers and selection/editor overlays move onto the offset
  model. Ship behind the existing grid's behaviour (no visual change at small
  sizes), proven on a large seeded sheet.
- **Slice 2 — read contract.** `sheet.lineSizes` / inspect-sizes + arbitrary-range
  read in `grid0-sheet`; exact offsets without materialising the whole sheet.
- **Slice 3 — a11y + keyboard parity.** `role=grid` indices, focus, SR pass; Page
  Up/Down, Ctrl+Arrow jumps on the offset model.
- **Slice 4 (only if B's trigger fires).** Prototype a canvas cell layer behind a
  flag and compare against the virtualized DOM on the measured workload.
- **Later / orthogonal:** frozen panes and column/row freeze ride naturally on the
  offset model (two more sticky strips); not required for the cap removal.

## Consequences

- **Removes the 500×52 ceiling**; large sheets scroll with a bounded live node set
  (~viewport + overscan) instead of ~26k nodes, so both memory and re-render cost
  stop growing with the loaded window.
- **Keeps DOM semantics, CSS styling, the in-cell editor and native accessibility** —
  no font bundle, text-layout engine or canvas stack enters the frontend (consistent
  with ADR 0003's "grid0 does not rasterise").
- **Read-contract change** (arbitrary-range read + a line-sizes source) is the main
  new surface; it lands in the shared `grid0-sheet` bridge, so server and WASM stay
  one source of truth, and is drift-guarded by the contract/typecheck gates.
- **Complexity moves into offset math and overlay positioning** (prefix sums,
  binary search, recycling, scroll-sync) — real, but contained, well-trodden, and
  far less than a canvas text/a11y stack.
- **Canvas stays a live option** with a concrete, measured trigger rather than a
  speculative rewrite — honest about when the DOM approach would actually stop
  paying off.
