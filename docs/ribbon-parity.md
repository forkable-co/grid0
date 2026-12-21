# grid0 ribbon parity — status

> Generated from GridCraft v0.20.0 `crates/engine/src/catalog.rs`. The engine implements
> **282 / 296** of these commands. **Every wireable button is now wired** through one honest path;
> the per-button status below is derived from how each command actually behaves headlessly.

**Buttons: 306 · wired: 292 · skipped (OS/online/engine-gap): 14.** Of the 292:

- **152 work now** — 138 direct actions/toggles + 14 via a parameter picker (✅).
- **58 are contextual** — need a table / PivotTable / chart / shape selected first; wired, and the
  engine's own guidance is surfaced until that object exists (▣).
- **53 are view / front-end only** — no headless-workbook effect in a server-authoritative v0 (◐).
- **19 open a dialog** — reported honestly ("opens a dialog — not available in v0"), never faked (⊘).
- **10 need multi-field input** — wired, but have no v0 picker yet (◧).

## How every button is wired (one path, no per-button backend)

- **Dispatch** → `POST /v1/workbooks/{id}/commands` with
  `{ "command": "engine.execute", "params": { "command": "<id>", "params": {…} }, "expected_version": N }`.
- **Honest outcome** → `engine.execute` returns `{ ok, changed, ui, result, message }`. The grid
  refreshes only on `changed`; a dialog-only / no-op / refused command reports what really happened
  and the server mints no spurious version (`crates/server/src/commands.rs`).
- **Enablement** → the SPA reads the live `engine.commands` catalog (each command's own
  `enabled`/`disabled_reason`) for the open workbook, so buttons grey out exactly as the engine says
  and can never drift. No hand-maintained allow-list.
- **Pickers** → Home commands that need one parameter (font name/size, font/fill/tab colour, number
  format, row height, column width, zoom, rename, find, go to) render a word0-style dropdown
  (`web/src/Ribbon.tsx`) that supplies it.
- **Grid styles** → `workbook.read` returns a per-cell `styles` grid, so bold / colour / fill /
  alignment visibly take effect.

## Tested

- No-drift coverage: every non-skipped `catalog::CATALOG` id resolves to a registered engine command.
- Effect tests: one representative per action family mutates the workbook; every Home picker lands a
  change; the grid read carries per-cell styles.
- Honest-state tests: a dialog command reports `changed:false` + its dropped dialog; a front-end-only
  toggle reports no change; a contextual command is refused with the engine's guidance.
- Verified in-browser end to end (see the PR).

## Legend

`- [x] wire · [x] test — \`id\` Label — status` · ~~skip~~ = not headless (reason).
Status: ✅ works · ▣ contextual (needs an object) · ◐ view/front-end only · ⊘ dialog · ◧ wired, needs input.

---

## File  (11 wireable / 11)

### File
- [x] wire · [x] test — `file.new` New — ✅ works
- [x] wire · [ ] test — `file.open` Open — ⊘ opens a dialog — reported honestly, not run in v0
- [x] wire · [ ] test — `file.save` Save — ⊘ opens a dialog — reported honestly, not run in v0
- [x] wire · [ ] test — `file.saveAs` Save As — ⊘ opens a dialog — reported honestly, not run in v0
- [x] wire · [ ] test — `file.close` Close — ⊘ opens a dialog — reported honestly, not run in v0
- [x] wire · [ ] test — `file.print` Print — ◐ view / front-end only — no headless effect

### Export
- [x] wire · [ ] test — `file.exportPdf` Export to PDF — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `file.exportCsv` CSV — ◧ wired; needs multi-field input (no v0 picker yet)
- [x] wire · [ ] test — `file.exportHtml` Web Page — ◧ wired; needs multi-field input (no v0 picker yet)

### Info
- [x] wire · [x] test — `file.properties` Properties — ✅ works

### Options
- [x] wire · [ ] test — `file.options` Options — ⊘ opens a dialog — reported honestly, not run in v0

## Home  (94 wireable / 94)

### Clipboard
- [x] wire · [ ] test — `edit.paste` Paste — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [ ] test — `edit.pasteSpecial` Paste Special — ◐ state-gated (engine disables until applicable)
- [x] wire · [ ] test — `edit.cut` Cut — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `edit.copy` Copy — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `edit.formatPainter` Format Painter — ◐ view / front-end only — no headless effect

### Font
- [x] wire · [x] test — `home.fontName` Font — ✅ works via picker
- [x] wire · [x] test — `home.fontSize` Font Size — ✅ works via picker
- [x] wire · [x] test — `home.increaseFontSize` Increase Font Size — ✅ works
- [x] wire · [x] test — `home.decreaseFontSize` Decrease Font Size — ✅ works
- [x] wire · [x] test — `home.bold` Bold — ✅ works
- [x] wire · [x] test — `home.italic` Italic — ✅ works
- [x] wire · [x] test — `home.underline` Underline — ✅ works
- [x] wire · [x] test — `home.doubleUnderline` Double Underline — ✅ works
- [x] wire · [x] test — `home.strikethrough` Strikethrough — ✅ works
- [x] wire · [x] test — `home.superscript` Superscript — ✅ works
- [x] wire · [x] test — `home.subscript` Subscript — ✅ works
- [x] wire · [x] test — `home.borders` Borders — ✅ works
- [x] wire · [x] test — `home.drawBorder` Draw Border — ✅ works
- [x] wire · [x] test — `home.fillColor` Fill Color — ✅ works via picker
- [x] wire · [x] test — `home.fontColor` Font Color — ✅ works via picker

### Alignment
- [x] wire · [x] test — `home.alignTop` Top Align — ✅ works
- [x] wire · [x] test — `home.alignMiddle` Middle Align — ✅ works
- [x] wire · [x] test — `home.alignBottom` Bottom Align — ✅ works
- [x] wire · [x] test — `home.orientation` Orientation — ✅ works
- [x] wire · [x] test — `home.alignLeft` Align Left — ✅ works
- [x] wire · [x] test — `home.alignCenter` Center — ✅ works
- [x] wire · [x] test — `home.alignRight` Align Right — ✅ works
- [x] wire · [x] test — `home.decreaseIndent` Decrease Indent — ✅ works
- [x] wire · [x] test — `home.increaseIndent` Increase Indent — ✅ works
- [x] wire · [x] test — `home.wrapText` Wrap Text — ✅ works
- [x] wire · [x] test — `home.mergeCenter` Merge & Center — ✅ works
- [x] wire · [x] test — `home.mergeAcross` Merge Across — ✅ works
- [x] wire · [x] test — `home.mergeCells` Merge Cells — ✅ works
- [x] wire · [x] test — `home.unmergeCells` Unmerge Cells — ✅ works

### Number
- [x] wire · [x] test — `home.numberFormat` Number Format — ✅ works via picker
- [x] wire · [x] test — `home.accounting` Accounting Number Format — ✅ works
- [x] wire · [x] test — `home.percent` Percent Style — ✅ works
- [x] wire · [x] test — `home.comma` Comma Style — ✅ works
- [x] wire · [x] test — `home.increaseDecimal` Increase Decimal — ✅ works
- [x] wire · [x] test — `home.decreaseDecimal` Decrease Decimal — ✅ works

### Styles
- [x] wire · [ ] test — `home.conditionalFormat` Conditional Formatting — ⊘ opens a dialog — reported honestly, not run in v0
- [x] wire · [x] test — `home.clearRules` Clear Rules — ✅ works
- [x] wire · [ ] test — `home.manageRules` Manage Rules — ◐ view / front-end only — no headless effect
- [x] wire · [x] test — `home.formatAsTable` Format as Table — ✅ works
- [x] wire · [x] test — `home.cellStyle` Cell Styles — ✅ works
- [x] wire · [x] test — `home.newCellStyle` New Cell Style — ✅ works via picker

### Cells
- [x] wire · [x] test — `home.insertCells` Insert Cells — ✅ works
- [x] wire · [x] test — `home.insertRows` Insert Sheet Rows — ✅ works (ribbon + right-click a row header)
- [x] wire · [x] test — `home.insertColumns` Insert Sheet Columns — ✅ works (ribbon + right-click a column header)
- [x] wire · [x] test — `home.insertSheet` Insert Sheet — ✅ works
- [x] wire · [x] test — `home.deleteCells` Delete Cells — ✅ works
- [x] wire · [x] test — `home.deleteRows` Delete Sheet Rows — ✅ works (ribbon + right-click a row header)
- [x] wire · [x] test — `home.deleteColumns` Delete Sheet Columns — ✅ works (ribbon + right-click a column header)
- [x] wire · [ ] test — `home.deleteSheet` Delete Sheet — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [x] test — `home.rowHeight` Row Height — ✅ works via picker + drag the row-header border
- [x] wire · [x] test — `home.autofitRowHeight` AutoFit Row Height — ✅ works
- [x] wire · [x] test — `home.columnWidth` Column Width — ✅ works via picker + drag the column-header border
- [x] wire · [x] test — `home.autofitColumnWidth` AutoFit Column Width — ✅ works
- [x] wire · [x] test — `home.defaultWidth` Default Width — ✅ works via picker
- [x] wire · [x] test — `home.hideRows` Hide Rows — ✅ works
- [x] wire · [x] test — `home.hideColumns` Hide Columns — ✅ works
- [x] wire · [x] test — `home.unhideRows` Unhide Rows — ✅ works
- [x] wire · [x] test — `home.unhideColumns` Unhide Columns — ✅ works
- [x] wire · [ ] test — `sheet.hide` Hide Sheet — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [ ] test — `sheet.unhide` Unhide Sheet — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [x] test — `sheet.rename` Rename Sheet — ✅ works via picker
- [x] wire · [ ] test — `sheet.move` Move or Copy Sheet — ◧ wired; needs multi-field input (no v0 picker yet)
- [x] wire · [x] test — `sheet.tabColor` Tab Color — ✅ works via picker
- [x] wire · [x] test — `review.protectSheet` Protect Sheet — ✅ works
- [x] wire · [x] test — `home.lockCell` Lock Cell — ✅ works
- [x] wire · [ ] test — `home.formatCells` Format Cells — ⊘ opens a dialog — reported honestly, not run in v0

### Editing
- [x] wire · [x] test — `formulas.autoSum` AutoSum — ✅ works
- [x] wire · [x] test — `edit.fillDown` Fill Down — ✅ works
- [x] wire · [x] test — `edit.fillRight` Fill Right — ✅ works
- [x] wire · [x] test — `edit.fillUp` Fill Up — ✅ works
- [x] wire · [x] test — `edit.fillLeft` Fill Left — ✅ works
- [x] wire · [x] test — `edit.fillSeries` Series — ✅ works
- [x] wire · [ ] test — `edit.flashFill` Flash Fill — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [x] test — `edit.clearAll` Clear All — ✅ works
- [x] wire · [x] test — `edit.clearFormats` Clear Formats — ✅ works
- [x] wire · [x] test — `edit.clearContents` Clear Contents — ✅ works
- [x] wire · [x] test — `edit.clearComments` Clear Comments — ✅ works
- [x] wire · [x] test — `edit.clearHyperlinks` Clear Hyperlinks — ✅ works
- [x] wire · [x] test — `data.sortAscending` Sort A to Z — ✅ works
- [x] wire · [x] test — `data.sortDescending` Sort Z to A — ✅ works
- [x] wire · [ ] test — `data.sort` Custom Sort — ⊘ opens a dialog — reported honestly, not run in v0
- [x] wire · [x] test — `data.filter` Filter — ✅ works
- [x] wire · [x] test — `data.clearFilter` Clear Filter — ✅ works
- [x] wire · [x] test — `data.reapply` Reapply — ✅ works
- [x] wire · [x] test — `edit.find` Find — ✅ works via picker
- [x] wire · [ ] test — `edit.replace` Replace — ◧ wired; needs multi-field input (no v0 picker yet)
- [x] wire · [x] test — `edit.goTo` Go To — ✅ works via picker
- [x] wire · [ ] test — `edit.goToSpecial` Go To Special — ▣ contextual — needs a table/pivot/chart/shape selected

### Add-ins
- [x] wire · [ ] test — `home.addIns` Add-ins — ◐ view / front-end only — no headless effect

## Insert  (19 wireable / 25)

### Tables
- [x] wire · [x] test — `insert.pivotTable` PivotTable — ✅ works
- [x] wire · [ ] test — `insert.recommendedPivotTables` Recommended PivotTables — ◐ view / front-end only — no headless effect
- [x] wire · [x] test — `insert.table` Table — ✅ works

### Illustrations
- [x] wire · [ ] test — `insert.picture` Pictures — ⊘ opens a dialog — reported honestly, not run in v0
- [x] wire · [x] test — `insert.shape` Shapes — ✅ works
- [x] wire · [x] test — `insert.icons` Icons — ✅ works
- ~~`insert.smartArt` Diagram~~ — _skip: engine-gap_
- ~~`insert.screenshot` Screenshot~~ — _skip: os_

### Charts
- [x] wire · [x] test — `insert.recommendedCharts` Recommended Charts — ✅ works
- [x] wire · [x] test — `insert.chart` Charts — ✅ works
- [x] wire · [ ] test — `insert.pivotChart` PivotChart — ▣ contextual — needs a table/pivot/chart/shape selected
- ~~`insert.map` Maps~~ — _skip: os_

### Sparklines
- [x] wire · [ ] test — `insert.sparkline` Sparklines — ◧ wired; needs multi-field input (no v0 picker yet)

### Filters
- [x] wire · [ ] test — `insert.slicer` Slicer — ▣ contextual — needs a table/pivot/chart/shape selected
- ~~`insert.timeline` Timeline~~ — _skip: engine-gap_

### Links
- [x] wire · [ ] test — `insert.link` Link — ⊘ opens a dialog — reported honestly, not run in v0

### Comments
- [x] wire · [x] test — `review.newComment` Comment — ✅ works

### Text
- [x] wire · [x] test — `insert.textBox` Text Box — ✅ works
- [x] wire · [x] test — `pageLayout.headerFooter` Header & Footer — ✅ works
- [x] wire · [x] test — `insert.wordArt` Decorative Text — ✅ works
- ~~`insert.signatureLine` Signature Line~~ — _skip: engine-gap_
- ~~`insert.object` Object~~ — _skip: os_

### Symbols
- [x] wire · [ ] test — `insert.equation` Equation — ◧ wired; needs multi-field input (no v0 picker yet)
- [x] wire · [x] test — `insert.symbol` Symbol — ✅ works

### Cell Controls
- [x] wire · [x] test — `insert.checkbox` Checkbox — ✅ works

## Draw  (4 wireable / 4)

### Tools
- [x] wire · [ ] test — `draw.pen` Pen — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `draw.eraser` Eraser — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `draw.lasso` Lasso Select — ◐ view / front-end only — no headless effect

### Convert
- [x] wire · [ ] test — `draw.inkToShape` Ink to Shape — ▣ contextual — needs a table/pivot/chart/shape selected

## Page Layout  (23 wireable / 23)

### Themes
- [x] wire · [x] test — `pageLayout.theme` Themes — ✅ works
- [x] wire · [x] test — `pageLayout.themeColors` Colors — ✅ works
- [x] wire · [x] test — `pageLayout.themeFonts` Fonts — ✅ works
- [x] wire · [ ] test — `pageLayout.themeEffects` Effects — ◐ view / front-end only — no headless effect

### Page Setup
- [x] wire · [x] test — `pageLayout.margins` Margins — ✅ works
- [x] wire · [x] test — `pageLayout.orientation` Orientation — ✅ works
- [x] wire · [x] test — `pageLayout.size` Size — ✅ works
- [x] wire · [x] test — `pageLayout.printArea` Print Area — ✅ works
- [x] wire · [x] test — `pageLayout.breaks` Breaks — ✅ works
- [x] wire · [ ] test — `pageLayout.background` Background — ⊘ opens a dialog — reported honestly, not run in v0
- [x] wire · [x] test — `pageLayout.printTitles` Print Titles — ✅ works
- [x] wire · [x] test — `pageLayout.pageSetup` Page Setup — ✅ works

### Scale to Fit
- [x] wire · [x] test — `pageLayout.scaleToFit` Scale to Fit — ✅ works

### Sheet Options
- [x] wire · [x] test — `view.gridlines` View Gridlines — ✅ works
- [x] wire · [x] test — `pageLayout.printGridlines` Print Gridlines — ✅ works
- [x] wire · [x] test — `view.headings` View Headings — ✅ works
- [x] wire · [x] test — `pageLayout.printHeadings` Print Headings — ✅ works

### Arrange
- [x] wire · [ ] test — `arrange.bringForward` Bring Forward — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [ ] test — `arrange.sendBackward` Send Backward — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [ ] test — `arrange.selectionPane` Selection Pane — ◐ view / front-end only — no headless effect
- [x] wire · [x] test — `arrange.align` Align — ✅ works
- [x] wire · [x] test — `arrange.group` Group — ✅ works
- [x] wire · [ ] test — `arrange.rotate` Rotate — ▣ contextual — needs a table/pivot/chart/shape selected

## Formulas  (23 wireable / 23)

### Function Library
- [x] wire · [ ] test — `formulas.insertFunction` Insert Function — ⊘ opens a dialog — reported honestly, not run in v0
- [x] wire · [ ] test — `formulas.recentlyUsed` Recently Used — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `formulas.financial` Financial — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `formulas.logical` Logical — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `formulas.text` Text — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `formulas.dateTime` Date & Time — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `formulas.lookupReference` Lookup & Reference — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `formulas.mathTrig` Math & Trig — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `formulas.moreFunctions` More Functions — ◐ view / front-end only — no headless effect

### Defined Names
- [x] wire · [ ] test — `formulas.nameManager` Name Manager — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `formulas.defineName` Define Name — ⊘ opens a dialog — reported honestly, not run in v0
- [x] wire · [ ] test — `formulas.useInFormula` Use in Formula — ◧ wired; needs multi-field input (no v0 picker yet)
- [x] wire · [x] test — `formulas.createFromSelection` Create from Selection — ✅ works

### Formula Auditing
- [x] wire · [ ] test — `formulas.tracePrecedents` Trace Precedents — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `formulas.traceDependents` Trace Dependents — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `formulas.removeArrows` Remove Arrows — ◐ view / front-end only — no headless effect
- [x] wire · [x] test — `formulas.showFormulas` Show Formulas — ✅ works
- [x] wire · [ ] test — `formulas.errorChecking` Error Checking — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `formulas.evaluateFormula` Evaluate Formula — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [ ] test — `formulas.watchWindow` Watch Window — ◐ view / front-end only — no headless effect

### Calculation
- [x] wire · [x] test — `formulas.calculationOptions` Calculation Options — ✅ works
- [x] wire · [x] test — `formulas.calculateNow` Calculate Now — ✅ works
- [x] wire · [x] test — `formulas.calculateSheet` Calculate Sheet — ✅ works

## Data  (29 wireable / 34)

### Get & Transform Data
- [x] wire · [ ] test — `data.getData` Get Data — ⊘ opens a dialog — reported honestly, not run in v0
- [x] wire · [ ] test — `data.fromTextCsv` From Text/CSV — ⊘ opens a dialog — reported honestly, not run in v0
- ~~`data.fromWeb` From Web~~ — _skip: os_
- [x] wire · [x] test — `data.fromTableRange` From Table/Range — ✅ works

### Queries & Connections
- [x] wire · [x] test — `data.refreshAll` Refresh All — ✅ works
- [x] wire · [ ] test — `data.queriesConnections` Queries & Connections — ◐ view / front-end only — no headless effect

### Data Types
- ~~`data.stocks` Stocks~~ — _skip: os_
- ~~`data.geography` Geography~~ — _skip: os_

### Sort & Filter
- [x] wire · [x] test — `data.sortAscending` Sort A to Z — ✅ works
- [x] wire · [x] test — `data.sortDescending` Sort Z to A — ✅ works
- [x] wire · [ ] test — `data.sort` Sort — ⊘ opens a dialog — reported honestly, not run in v0
- [x] wire · [x] test — `data.filter` Filter — ✅ works
- [x] wire · [x] test — `data.clearFilter` Clear — ✅ works
- [x] wire · [x] test — `data.reapply` Reapply — ✅ works
- [x] wire · [x] test — `data.advancedFilter` Advanced — ✅ works

### Data Tools
- [x] wire · [x] test — `data.textToColumns` Text to Columns — ✅ works
- [x] wire · [ ] test — `data.flashFill` Flash Fill — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [x] test — `data.removeDuplicates` Remove Duplicates — ✅ works
- [x] wire · [ ] test — `data.validation` Data Validation — ⊘ opens a dialog — reported honestly, not run in v0
- [x] wire · [ ] test — `data.circleInvalid` Circle Invalid Data — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `data.consolidate` Consolidate — ◧ wired; needs multi-field input (no v0 picker yet)
- ~~`data.relationships` Relationships~~ — _skip: engine-gap_

### Forecast
- [x] wire · [ ] test — `data.scenarioManager` Scenario Manager — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `data.goalSeek` Goal Seek — ◧ wired; needs multi-field input (no v0 picker yet)
- [x] wire · [ ] test — `data.dataTable` Data Table — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [ ] test — `data.forecastSheet` Forecast Sheet — ▣ contextual — needs a table/pivot/chart/shape selected

### Outline
- [x] wire · [x] test — `data.group` Group — ✅ works
- [x] wire · [x] test — `data.ungroup` Ungroup — ✅ works
- [x] wire · [x] test — `data.subtotal` Subtotal — ✅ works
- [x] wire · [x] test — `data.showDetail` Show Detail — ✅ works
- [x] wire · [x] test — `data.hideDetail` Hide Detail — ✅ works

### Analysis
- ~~`data.analyzeData` Analyze Data~~ — _skip: os_
- [x] wire · [ ] test — `data.solver` Solver — ⊘ opens a dialog — reported honestly, not run in v0
- [x] wire · [ ] test — `data.analysisToolPak` Data Analysis — ⊘ opens a dialog — reported honestly, not run in v0

## Review  (17 wireable / 20)

### Proofing
- [x] wire · [ ] test — `review.spelling` Spelling — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [ ] test — `review.thesaurus` Thesaurus — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `review.workbookStatistics` Workbook Statistics — ◐ view / front-end only — no headless effect

### Accessibility
- [x] wire · [ ] test — `review.checkAccessibility` Check Accessibility — ◐ view / front-end only — no headless effect

### Insights
- ~~`review.smartLookup` Smart Lookup~~ — _skip: os_

### Language
- ~~`review.translate` Translate~~ — _skip: os_

### Comments
- [x] wire · [x] test — `review.newComment` New Comment — ✅ works
- [x] wire · [x] test — `review.deleteComment` Delete Comment — ✅ works
- [x] wire · [ ] test — `review.previousComment` Previous Comment — ◐ state-gated (engine disables until applicable)
- [x] wire · [ ] test — `review.nextComment` Next Comment — ◐ state-gated (engine disables until applicable)
- [x] wire · [ ] test — `review.showComments` Show Comments — ◐ view / front-end only — no headless effect

### Notes
- [x] wire · [x] test — `review.newNote` New Note — ✅ works
- [x] wire · [x] test — `review.showNote` Show/Hide Note — ✅ works
- [x] wire · [ ] test — `review.showAllNotes` Show All Notes — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `review.convertToComments` Convert to Comments — ◐ view / front-end only — no headless effect

### Protect
- [x] wire · [x] test — `review.protectSheet` Protect Sheet — ✅ works
- [x] wire · [x] test — `review.unprotectSheet` Unprotect Sheet — ✅ works
- [x] wire · [x] test — `review.protectWorkbook` Protect Workbook — ✅ works
- [x] wire · [ ] test — `review.allowEditRanges` Allow Edit Ranges — ◐ view / front-end only — no headless effect

### Changes
- ~~`review.showChanges` Show Changes~~ — _skip: os_

## View  (23 wireable / 23)

### Workbook Views
- [x] wire · [x] test — `view.normal` Normal — ✅ works
- [x] wire · [x] test — `view.pageBreakPreview` Page Break Preview — ✅ works
- [x] wire · [x] test — `view.pageLayout` Page Layout — ✅ works
- [x] wire · [ ] test — `view.customViews` Custom Views — ◐ view / front-end only — no headless effect

### Show
- [x] wire · [ ] test — `view.ruler` Ruler — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `view.formulaBar` Formula Bar — ◐ view / front-end only — no headless effect
- [x] wire · [x] test — `view.gridlines` Gridlines — ✅ works
- [x] wire · [x] test — `view.headings` Headings — ✅ works

### Zoom
- [x] wire · [x] test — `view.zoom` Zoom — ✅ works via picker
- [x] wire · [x] test — `view.zoom100` 100% — ✅ works
- [x] wire · [x] test — `view.zoomToSelection` Zoom to Selection — ✅ works

### Window
- [x] wire · [ ] test — `view.newWindow` New Window — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `view.arrangeAll` Arrange All — ◐ view / front-end only — no headless effect
- [x] wire · [x] test — `view.freezePanes` Freeze Panes — ✅ works
- [x] wire · [x] test — `view.freezeTopRow` Freeze Top Row — ✅ works
- [x] wire · [x] test — `view.freezeFirstColumn` Freeze First Column — ✅ works
- [x] wire · [x] test — `view.unfreezePanes` Unfreeze Panes — ✅ works
- [x] wire · [x] test — `view.split` Split — ✅ works
- [x] wire · [ ] test — `view.hideWindow` Hide — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `view.unhideWindow` Unhide — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `view.switchWindows` Switch Windows — ◐ view / front-end only — no headless effect

### Macros
- [x] wire · [ ] test — `view.macros` Macros — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `macro.record` Record Macro — ◐ view / front-end only — no headless effect

## Automate  (4 wireable / 4)

### Scripting Tools
- [x] wire · [ ] test — `automate.newScript` New Script — ◧ wired; needs multi-field input (no v0 picker yet)
- [x] wire · [ ] test — `automate.allScripts` All Scripts — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `automate.recordActions` Record Actions — ◐ view / front-end only — no headless effect
- [x] wire · [ ] test — `automate.trustScripts` Trust Scripts — ◐ view / front-end only — no headless effect

## Developer  (4 wireable / 4)

### Controls
- [x] wire · [x] test — `insert.button` Button (Form Control) — ✅ works
- [x] wire · [x] test — `insert.spinButton` Spin Button (Form Control) — ✅ works
- [x] wire · [x] test — `insert.slider` Scroll Bar (Form Control) — ✅ works
- [x] wire · [ ] test — `control.format` Properties — ▣ contextual — needs a table/pivot/chart/shape selected

## Table Design  (13 wireable / 13)

### Properties
- [x] wire · [ ] test — `table.rename` Table Name — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [ ] test — `table.resize` Resize Table — ▣ contextual — needs a table/pivot/chart/shape selected

### Tools
- [x] wire · [ ] test — `table.summarizePivot` Summarize with PivotTable — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [x] test — `table.removeDuplicates` Remove Duplicates — ✅ works
- [x] wire · [ ] test — `table.convertToRange` Convert to Range — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [ ] test — `table.insertSlicer` Insert Slicer — ▣ contextual — needs a table/pivot/chart/shape selected

### Table Style Options
- [x] wire · [ ] test — `table.headerRow` Header Row — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [ ] test — `table.totalRow` Total Row — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [ ] test — `table.bandedRows` Banded Rows — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [ ] test — `table.firstColumn` First Column — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [ ] test — `table.lastColumn` Last Column — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [ ] test — `table.bandedColumns` Banded Columns — ▣ contextual — needs a table/pivot/chart/shape selected

### Table Styles
- [x] wire · [ ] test — `table.style` Table Styles — ▣ contextual — needs a table/pivot/chart/shape selected

## Chart Design  (8 wireable / 8)

### Chart Layouts
- [x] wire · [ ] test — `chart.addElement` Add Chart Element — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [ ] test — `chart.quickLayout` Quick Layout — ▣ contextual — needs a table/pivot/chart/shape selected

### Chart Styles
- [x] wire · [ ] test — `chart.changeColors` Change Colors — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [ ] test — `chart.set` Chart Styles — ▣ contextual — needs a table/pivot/chart/shape selected

### Data
- [x] wire · [ ] test — `chart.switchRowColumn` Switch Row/Column — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [ ] test — `chart.selectData` Select Data — ▣ contextual — needs a table/pivot/chart/shape selected

### Type
- [x] wire · [ ] test — `chart.changeType` Change Chart Type — ▣ contextual — needs a table/pivot/chart/shape selected

### Location
- [x] wire · [ ] test — `chart.move` Move Chart — ▣ contextual — needs a table/pivot/chart/shape selected

## Format  (3 wireable / 3)

### Current Selection
- [x] wire · [ ] test — `chart.formatSelection` Format Selection — ▣ contextual — needs a table/pivot/chart/shape selected

### Shape Styles
- [x] wire · [ ] test — `chart.shapeFill` Shape Fill — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [ ] test — `chart.shapeOutline` Shape Outline — ▣ contextual — needs a table/pivot/chart/shape selected

## PivotTable Analyze  (13 wireable / 13)

### Show
- [x] wire · [ ] test — `pivot.fieldList` Field List — ▣ contextual — needs a table/pivot/chart/shape selected

### Data
- [x] wire · [ ] test — `pivot.refresh` Refresh — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [ ] test — `pivot.changeSource` Change Data Source — ▣ contextual — needs a table/pivot/chart/shape selected

### Calculations
- [x] wire · [ ] test — `pivot.calculatedField` Fields, Items & Sets — ▣ contextual — needs a table/pivot/chart/shape selected

### Fields
- [x] wire · [ ] test — `pivot.addField` Add Field — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [ ] test — `pivot.removeField` Remove Field — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [ ] test — `pivot.moveField` Move Field — ▣ contextual — needs a table/pivot/chart/shape selected

### Active Field
- [x] wire · [ ] test — `pivot.valueSettings` Value Field Settings — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [ ] test — `pivot.collapse` Collapse Field — ▣ contextual — needs a table/pivot/chart/shape selected

### Filter
- [x] wire · [ ] test — `pivot.filter` Filter — ▣ contextual — needs a table/pivot/chart/shape selected

### Sort
- [x] wire · [ ] test — `pivot.sort` Sort — ▣ contextual — needs a table/pivot/chart/shape selected

### Group
- [x] wire · [ ] test — `pivot.group` Group Field — ▣ contextual — needs a table/pivot/chart/shape selected

### Actions
- [x] wire · [ ] test — `pivot.delete` Clear All — ▣ contextual — needs a table/pivot/chart/shape selected

## PivotTable Design  (4 wireable / 4)

### Layout
- [x] wire · [ ] test — `pivot.grandTotals` Grand Totals — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [ ] test — `pivot.subtotals` Subtotals — ▣ contextual — needs a table/pivot/chart/shape selected
- [x] wire · [ ] test — `pivot.reportLayout` Report Layout — ▣ contextual — needs a table/pivot/chart/shape selected

### PivotTable Styles
- [x] wire · [ ] test — `pivot.style` PivotTable Styles — ▣ contextual — needs a table/pivot/chart/shape selected

