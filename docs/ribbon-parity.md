# grid0 ribbon parity — working checklist

> Generated from GridCraft v0.20.0 `crates/engine/src/catalog.rs` + its parity checklist.
> The engine implements **282 / 296** of these commands; grid0's job is to **wire each button
> into the ribbon and test it**. Edit the checkboxes as we go.

**Buttons: 306 · wireable now: 292 · skipped (OS/online/engine-gap): 14.**

## How to wire a button

Each button runs its engine command through the existing bridge — no new backend per button:

- **Action/toggle** → `POST /v1/workbooks/{id}/commands` with
  `{ "command": "engine.execute", "params": { "command": "<id>", "params": {…} }, "expected_version": N }`.
- **Live state** (is Bold on? is a command disabled?) → `engine.commands` (carries each command's
  `enabled`) and `cell.get` / `selection.stats` via `workbook.inspect`/`workbook.read`.
- **Grid refresh** after a write → re-run `workbook.read` and bump the version.
- A command the headless engine can't run (marked _skip_ below) renders **disabled**, like word0.

**Test** each: a unit test at the command layer (dispatch the id, assert the engine effect) and,
for the high-traffic Home controls, an end-to-end check through `/v1/workbooks/{id}/commands`.

## Ribbon styling — follow word0

Mirror word0's ribbon (`web/src/Ribbon.tsx`, `ribbonLayout.ts`, and the `.ribbon-*` CSS):

- A **tab strip** (`.ribbon-tabs`, File + the tabs below) over **groups** (`.ribbon-group`,
  `.ribbon-group-name`, `.ribbon-buttons`) of **buttons** (`.ribbon-btn`, `.has-icon`,
  `.rb-small`, `.rb-icon`, `.rb-label`, `.rb-caret`).
- **Home** is a live **FormatBar** (dense Font/Alignment/Number toolbar reflecting the active
  cell's state); the other tabs render a curated group/button layout (`RIBBON_LAYOUT`).
- Dropdowns are portalled menus (`.ribbon-menu`); pickers for colour / borders / number format.
- Button labels/shortcuts/enabled come from `engine.commands` so they can't drift from the engine.

Layout types to port: `RibbonChoice`, `RibbonItemDef {label, command, icon?, big?, choices?,
picker?, dialog?, pane?}`, `RibbonGroupDef`, `RibbonTabDef`.

## Legend

`- [ ] wire · [ ] test — \`id\` Label` · ~~skip~~ = not headless (reason).

---

## File  (11 wireable / 11)

### File
- [ ] wire · [ ] test — `file.new` New
- [ ] wire · [ ] test — `file.open` Open
- [ ] wire · [ ] test — `file.save` Save
- [ ] wire · [ ] test — `file.saveAs` Save As
- [ ] wire · [ ] test — `file.close` Close
- [ ] wire · [ ] test — `file.print` Print

### Export
- [ ] wire · [ ] test — `file.exportPdf` Export to PDF
- [ ] wire · [ ] test — `file.exportCsv` CSV
- [ ] wire · [ ] test — `file.exportHtml` Web Page

### Info
- [ ] wire · [ ] test — `file.properties` Properties

### Options
- [ ] wire · [ ] test — `file.options` Options

## Home  (94 wireable / 94)

### Clipboard
- [ ] wire · [ ] test — `edit.paste` Paste
- [ ] wire · [ ] test — `edit.pasteSpecial` Paste Special
- [ ] wire · [ ] test — `edit.cut` Cut
- [ ] wire · [ ] test — `edit.copy` Copy
- [ ] wire · [ ] test — `edit.formatPainter` Format Painter

### Font
- [ ] wire · [ ] test — `home.fontName` Font
- [ ] wire · [ ] test — `home.fontSize` Font Size
- [ ] wire · [ ] test — `home.increaseFontSize` Increase Font Size
- [ ] wire · [ ] test — `home.decreaseFontSize` Decrease Font Size
- [ ] wire · [ ] test — `home.bold` Bold
- [ ] wire · [ ] test — `home.italic` Italic
- [ ] wire · [ ] test — `home.underline` Underline
- [ ] wire · [ ] test — `home.doubleUnderline` Double Underline
- [ ] wire · [ ] test — `home.strikethrough` Strikethrough
- [ ] wire · [ ] test — `home.superscript` Superscript
- [ ] wire · [ ] test — `home.subscript` Subscript
- [ ] wire · [ ] test — `home.borders` Borders
- [ ] wire · [ ] test — `home.drawBorder` Draw Border
- [ ] wire · [ ] test — `home.fillColor` Fill Color
- [ ] wire · [ ] test — `home.fontColor` Font Color

### Alignment
- [ ] wire · [ ] test — `home.alignTop` Top Align
- [ ] wire · [ ] test — `home.alignMiddle` Middle Align
- [ ] wire · [ ] test — `home.alignBottom` Bottom Align
- [ ] wire · [ ] test — `home.orientation` Orientation
- [ ] wire · [ ] test — `home.alignLeft` Align Left
- [ ] wire · [ ] test — `home.alignCenter` Center
- [ ] wire · [ ] test — `home.alignRight` Align Right
- [ ] wire · [ ] test — `home.decreaseIndent` Decrease Indent
- [ ] wire · [ ] test — `home.increaseIndent` Increase Indent
- [ ] wire · [ ] test — `home.wrapText` Wrap Text
- [ ] wire · [ ] test — `home.mergeCenter` Merge & Center
- [ ] wire · [ ] test — `home.mergeAcross` Merge Across
- [ ] wire · [ ] test — `home.mergeCells` Merge Cells
- [ ] wire · [ ] test — `home.unmergeCells` Unmerge Cells

### Number
- [ ] wire · [ ] test — `home.numberFormat` Number Format
- [ ] wire · [ ] test — `home.accounting` Accounting Number Format
- [ ] wire · [ ] test — `home.percent` Percent Style
- [ ] wire · [ ] test — `home.comma` Comma Style
- [ ] wire · [ ] test — `home.increaseDecimal` Increase Decimal
- [ ] wire · [ ] test — `home.decreaseDecimal` Decrease Decimal

### Styles
- [ ] wire · [ ] test — `home.conditionalFormat` Conditional Formatting
- [ ] wire · [ ] test — `home.clearRules` Clear Rules
- [ ] wire · [ ] test — `home.manageRules` Manage Rules
- [ ] wire · [ ] test — `home.formatAsTable` Format as Table
- [ ] wire · [ ] test — `home.cellStyle` Cell Styles
- [ ] wire · [ ] test — `home.newCellStyle` New Cell Style

### Cells
- [ ] wire · [ ] test — `home.insertCells` Insert Cells
- [ ] wire · [ ] test — `home.insertRows` Insert Sheet Rows
- [ ] wire · [ ] test — `home.insertColumns` Insert Sheet Columns
- [ ] wire · [ ] test — `home.insertSheet` Insert Sheet
- [ ] wire · [ ] test — `home.deleteCells` Delete Cells
- [ ] wire · [ ] test — `home.deleteRows` Delete Sheet Rows
- [ ] wire · [ ] test — `home.deleteColumns` Delete Sheet Columns
- [ ] wire · [ ] test — `home.deleteSheet` Delete Sheet
- [ ] wire · [ ] test — `home.rowHeight` Row Height
- [ ] wire · [ ] test — `home.autofitRowHeight` AutoFit Row Height
- [ ] wire · [ ] test — `home.columnWidth` Column Width
- [ ] wire · [ ] test — `home.autofitColumnWidth` AutoFit Column Width
- [ ] wire · [ ] test — `home.defaultWidth` Default Width
- [ ] wire · [ ] test — `home.hideRows` Hide Rows
- [ ] wire · [ ] test — `home.hideColumns` Hide Columns
- [ ] wire · [ ] test — `home.unhideRows` Unhide Rows
- [ ] wire · [ ] test — `home.unhideColumns` Unhide Columns
- [ ] wire · [ ] test — `sheet.hide` Hide Sheet
- [ ] wire · [ ] test — `sheet.unhide` Unhide Sheet
- [ ] wire · [ ] test — `sheet.rename` Rename Sheet
- [ ] wire · [ ] test — `sheet.move` Move or Copy Sheet
- [ ] wire · [ ] test — `sheet.tabColor` Tab Color
- [ ] wire · [ ] test — `review.protectSheet` Protect Sheet
- [ ] wire · [ ] test — `home.lockCell` Lock Cell
- [ ] wire · [ ] test — `home.formatCells` Format Cells

### Editing
- [ ] wire · [ ] test — `formulas.autoSum` AutoSum
- [ ] wire · [ ] test — `edit.fillDown` Fill Down
- [ ] wire · [ ] test — `edit.fillRight` Fill Right
- [ ] wire · [ ] test — `edit.fillUp` Fill Up
- [ ] wire · [ ] test — `edit.fillLeft` Fill Left
- [ ] wire · [ ] test — `edit.fillSeries` Series
- [ ] wire · [ ] test — `edit.flashFill` Flash Fill
- [ ] wire · [ ] test — `edit.clearAll` Clear All
- [ ] wire · [ ] test — `edit.clearFormats` Clear Formats
- [ ] wire · [ ] test — `edit.clearContents` Clear Contents
- [ ] wire · [ ] test — `edit.clearComments` Clear Comments
- [ ] wire · [ ] test — `edit.clearHyperlinks` Clear Hyperlinks
- [ ] wire · [ ] test — `data.sortAscending` Sort A to Z
- [ ] wire · [ ] test — `data.sortDescending` Sort Z to A
- [ ] wire · [ ] test — `data.sort` Custom Sort
- [ ] wire · [ ] test — `data.filter` Filter
- [ ] wire · [ ] test — `data.clearFilter` Clear Filter
- [ ] wire · [ ] test — `data.reapply` Reapply
- [ ] wire · [ ] test — `edit.find` Find
- [ ] wire · [ ] test — `edit.replace` Replace
- [ ] wire · [ ] test — `edit.goTo` Go To
- [ ] wire · [ ] test — `edit.goToSpecial` Go To Special

### Add-ins
- [ ] wire · [ ] test — `home.addIns` Add-ins

## Insert  (19 wireable / 25)

### Tables
- [ ] wire · [ ] test — `insert.pivotTable` PivotTable
- [ ] wire · [ ] test — `insert.recommendedPivotTables` Recommended PivotTables
- [ ] wire · [ ] test — `insert.table` Table

### Illustrations
- [ ] wire · [ ] test — `insert.picture` Pictures
- [ ] wire · [ ] test — `insert.shape` Shapes
- [ ] wire · [ ] test — `insert.icons` Icons
- ~~`insert.smartArt` Diagram~~ — _skip: engine-gap_
- ~~`insert.screenshot` Screenshot~~ — _skip: os_

### Charts
- [ ] wire · [ ] test — `insert.recommendedCharts` Recommended Charts
- [ ] wire · [ ] test — `insert.chart` Charts
- [ ] wire · [ ] test — `insert.pivotChart` PivotChart
- ~~`insert.map` Maps~~ — _skip: os_

### Sparklines
- [ ] wire · [ ] test — `insert.sparkline` Sparklines

### Filters
- [ ] wire · [ ] test — `insert.slicer` Slicer
- ~~`insert.timeline` Timeline~~ — _skip: engine-gap_

### Links
- [ ] wire · [ ] test — `insert.link` Link

### Comments
- [ ] wire · [ ] test — `review.newComment` Comment

### Text
- [ ] wire · [ ] test — `insert.textBox` Text Box
- [ ] wire · [ ] test — `pageLayout.headerFooter` Header & Footer
- [ ] wire · [ ] test — `insert.wordArt` Decorative Text
- ~~`insert.signatureLine` Signature Line~~ — _skip: engine-gap_
- ~~`insert.object` Object~~ — _skip: os_

### Symbols
- [ ] wire · [ ] test — `insert.equation` Equation
- [ ] wire · [ ] test — `insert.symbol` Symbol

### Cell Controls
- [ ] wire · [ ] test — `insert.checkbox` Checkbox

## Draw  (4 wireable / 4)

### Tools
- [ ] wire · [ ] test — `draw.pen` Pen
- [ ] wire · [ ] test — `draw.eraser` Eraser
- [ ] wire · [ ] test — `draw.lasso` Lasso Select

### Convert
- [ ] wire · [ ] test — `draw.inkToShape` Ink to Shape

## Page Layout  (23 wireable / 23)

### Themes
- [ ] wire · [ ] test — `pageLayout.theme` Themes
- [ ] wire · [ ] test — `pageLayout.themeColors` Colors
- [ ] wire · [ ] test — `pageLayout.themeFonts` Fonts
- [ ] wire · [ ] test — `pageLayout.themeEffects` Effects

### Page Setup
- [ ] wire · [ ] test — `pageLayout.margins` Margins
- [ ] wire · [ ] test — `pageLayout.orientation` Orientation
- [ ] wire · [ ] test — `pageLayout.size` Size
- [ ] wire · [ ] test — `pageLayout.printArea` Print Area
- [ ] wire · [ ] test — `pageLayout.breaks` Breaks
- [ ] wire · [ ] test — `pageLayout.background` Background
- [ ] wire · [ ] test — `pageLayout.printTitles` Print Titles
- [ ] wire · [ ] test — `pageLayout.pageSetup` Page Setup

### Scale to Fit
- [ ] wire · [ ] test — `pageLayout.scaleToFit` Scale to Fit

### Sheet Options
- [ ] wire · [ ] test — `view.gridlines` View Gridlines
- [ ] wire · [ ] test — `pageLayout.printGridlines` Print Gridlines
- [ ] wire · [ ] test — `view.headings` View Headings
- [ ] wire · [ ] test — `pageLayout.printHeadings` Print Headings

### Arrange
- [ ] wire · [ ] test — `arrange.bringForward` Bring Forward
- [ ] wire · [ ] test — `arrange.sendBackward` Send Backward
- [ ] wire · [ ] test — `arrange.selectionPane` Selection Pane
- [ ] wire · [ ] test — `arrange.align` Align
- [ ] wire · [ ] test — `arrange.group` Group
- [ ] wire · [ ] test — `arrange.rotate` Rotate

## Formulas  (23 wireable / 23)

### Function Library
- [ ] wire · [ ] test — `formulas.insertFunction` Insert Function
- [ ] wire · [ ] test — `formulas.recentlyUsed` Recently Used
- [ ] wire · [ ] test — `formulas.financial` Financial
- [ ] wire · [ ] test — `formulas.logical` Logical
- [ ] wire · [ ] test — `formulas.text` Text
- [ ] wire · [ ] test — `formulas.dateTime` Date & Time
- [ ] wire · [ ] test — `formulas.lookupReference` Lookup & Reference
- [ ] wire · [ ] test — `formulas.mathTrig` Math & Trig
- [ ] wire · [ ] test — `formulas.moreFunctions` More Functions

### Defined Names
- [ ] wire · [ ] test — `formulas.nameManager` Name Manager
- [ ] wire · [ ] test — `formulas.defineName` Define Name
- [ ] wire · [ ] test — `formulas.useInFormula` Use in Formula
- [ ] wire · [ ] test — `formulas.createFromSelection` Create from Selection

### Formula Auditing
- [ ] wire · [ ] test — `formulas.tracePrecedents` Trace Precedents
- [ ] wire · [ ] test — `formulas.traceDependents` Trace Dependents
- [ ] wire · [ ] test — `formulas.removeArrows` Remove Arrows
- [ ] wire · [ ] test — `formulas.showFormulas` Show Formulas
- [ ] wire · [ ] test — `formulas.errorChecking` Error Checking
- [ ] wire · [ ] test — `formulas.evaluateFormula` Evaluate Formula
- [ ] wire · [ ] test — `formulas.watchWindow` Watch Window

### Calculation
- [ ] wire · [ ] test — `formulas.calculationOptions` Calculation Options
- [ ] wire · [ ] test — `formulas.calculateNow` Calculate Now
- [ ] wire · [ ] test — `formulas.calculateSheet` Calculate Sheet

## Data  (29 wireable / 34)

### Get & Transform Data
- [ ] wire · [ ] test — `data.getData` Get Data
- [ ] wire · [ ] test — `data.fromTextCsv` From Text/CSV
- ~~`data.fromWeb` From Web~~ — _skip: os_
- [ ] wire · [ ] test — `data.fromTableRange` From Table/Range

### Queries & Connections
- [ ] wire · [ ] test — `data.refreshAll` Refresh All
- [ ] wire · [ ] test — `data.queriesConnections` Queries & Connections

### Data Types
- ~~`data.stocks` Stocks~~ — _skip: os_
- ~~`data.geography` Geography~~ — _skip: os_

### Sort & Filter
- [ ] wire · [ ] test — `data.sortAscending` Sort A to Z
- [ ] wire · [ ] test — `data.sortDescending` Sort Z to A
- [ ] wire · [ ] test — `data.sort` Sort
- [ ] wire · [ ] test — `data.filter` Filter
- [ ] wire · [ ] test — `data.clearFilter` Clear
- [ ] wire · [ ] test — `data.reapply` Reapply
- [ ] wire · [ ] test — `data.advancedFilter` Advanced

### Data Tools
- [ ] wire · [ ] test — `data.textToColumns` Text to Columns
- [ ] wire · [ ] test — `data.flashFill` Flash Fill
- [ ] wire · [ ] test — `data.removeDuplicates` Remove Duplicates
- [ ] wire · [ ] test — `data.validation` Data Validation
- [ ] wire · [ ] test — `data.circleInvalid` Circle Invalid Data
- [ ] wire · [ ] test — `data.consolidate` Consolidate
- ~~`data.relationships` Relationships~~ — _skip: engine-gap_

### Forecast
- [ ] wire · [ ] test — `data.scenarioManager` Scenario Manager
- [ ] wire · [ ] test — `data.goalSeek` Goal Seek
- [ ] wire · [ ] test — `data.dataTable` Data Table
- [ ] wire · [ ] test — `data.forecastSheet` Forecast Sheet

### Outline
- [ ] wire · [ ] test — `data.group` Group
- [ ] wire · [ ] test — `data.ungroup` Ungroup
- [ ] wire · [ ] test — `data.subtotal` Subtotal
- [ ] wire · [ ] test — `data.showDetail` Show Detail
- [ ] wire · [ ] test — `data.hideDetail` Hide Detail

### Analysis
- ~~`data.analyzeData` Analyze Data~~ — _skip: os_
- [ ] wire · [ ] test — `data.solver` Solver
- [ ] wire · [ ] test — `data.analysisToolPak` Data Analysis

## Review  (17 wireable / 20)

### Proofing
- [ ] wire · [ ] test — `review.spelling` Spelling
- [ ] wire · [ ] test — `review.thesaurus` Thesaurus
- [ ] wire · [ ] test — `review.workbookStatistics` Workbook Statistics

### Accessibility
- [ ] wire · [ ] test — `review.checkAccessibility` Check Accessibility

### Insights
- ~~`review.smartLookup` Smart Lookup~~ — _skip: os_

### Language
- ~~`review.translate` Translate~~ — _skip: os_

### Comments
- [ ] wire · [ ] test — `review.newComment` New Comment
- [ ] wire · [ ] test — `review.deleteComment` Delete Comment
- [ ] wire · [ ] test — `review.previousComment` Previous Comment
- [ ] wire · [ ] test — `review.nextComment` Next Comment
- [ ] wire · [ ] test — `review.showComments` Show Comments

### Notes
- [ ] wire · [ ] test — `review.newNote` New Note
- [ ] wire · [ ] test — `review.showNote` Show/Hide Note
- [ ] wire · [ ] test — `review.showAllNotes` Show All Notes
- [ ] wire · [ ] test — `review.convertToComments` Convert to Comments

### Protect
- [ ] wire · [ ] test — `review.protectSheet` Protect Sheet
- [ ] wire · [ ] test — `review.unprotectSheet` Unprotect Sheet
- [ ] wire · [ ] test — `review.protectWorkbook` Protect Workbook
- [ ] wire · [ ] test — `review.allowEditRanges` Allow Edit Ranges

### Changes
- ~~`review.showChanges` Show Changes~~ — _skip: os_

## View  (23 wireable / 23)

### Workbook Views
- [ ] wire · [ ] test — `view.normal` Normal
- [ ] wire · [ ] test — `view.pageBreakPreview` Page Break Preview
- [ ] wire · [ ] test — `view.pageLayout` Page Layout
- [ ] wire · [ ] test — `view.customViews` Custom Views

### Show
- [ ] wire · [ ] test — `view.ruler` Ruler
- [ ] wire · [ ] test — `view.formulaBar` Formula Bar
- [ ] wire · [ ] test — `view.gridlines` Gridlines
- [ ] wire · [ ] test — `view.headings` Headings

### Zoom
- [ ] wire · [ ] test — `view.zoom` Zoom
- [ ] wire · [ ] test — `view.zoom100` 100%
- [ ] wire · [ ] test — `view.zoomToSelection` Zoom to Selection

### Window
- [ ] wire · [ ] test — `view.newWindow` New Window
- [ ] wire · [ ] test — `view.arrangeAll` Arrange All
- [ ] wire · [ ] test — `view.freezePanes` Freeze Panes
- [ ] wire · [ ] test — `view.freezeTopRow` Freeze Top Row
- [ ] wire · [ ] test — `view.freezeFirstColumn` Freeze First Column
- [ ] wire · [ ] test — `view.unfreezePanes` Unfreeze Panes
- [ ] wire · [ ] test — `view.split` Split
- [ ] wire · [ ] test — `view.hideWindow` Hide
- [ ] wire · [ ] test — `view.unhideWindow` Unhide
- [ ] wire · [ ] test — `view.switchWindows` Switch Windows

### Macros
- [ ] wire · [ ] test — `view.macros` Macros
- [ ] wire · [ ] test — `macro.record` Record Macro

## Automate  (4 wireable / 4)

### Scripting Tools
- [ ] wire · [ ] test — `automate.newScript` New Script
- [ ] wire · [ ] test — `automate.allScripts` All Scripts
- [ ] wire · [ ] test — `automate.recordActions` Record Actions
- [ ] wire · [ ] test — `automate.trustScripts` Trust Scripts

## Developer  (4 wireable / 4)

### Controls
- [ ] wire · [ ] test — `insert.button` Button (Form Control)
- [ ] wire · [ ] test — `insert.spinButton` Spin Button (Form Control)
- [ ] wire · [ ] test — `insert.slider` Scroll Bar (Form Control)
- [ ] wire · [ ] test — `control.format` Properties

## Table Design  (13 wireable / 13)

### Properties
- [ ] wire · [ ] test — `table.rename` Table Name
- [ ] wire · [ ] test — `table.resize` Resize Table

### Tools
- [ ] wire · [ ] test — `table.summarizePivot` Summarize with PivotTable
- [ ] wire · [ ] test — `table.removeDuplicates` Remove Duplicates
- [ ] wire · [ ] test — `table.convertToRange` Convert to Range
- [ ] wire · [ ] test — `table.insertSlicer` Insert Slicer

### Table Style Options
- [ ] wire · [ ] test — `table.headerRow` Header Row
- [ ] wire · [ ] test — `table.totalRow` Total Row
- [ ] wire · [ ] test — `table.bandedRows` Banded Rows
- [ ] wire · [ ] test — `table.firstColumn` First Column
- [ ] wire · [ ] test — `table.lastColumn` Last Column
- [ ] wire · [ ] test — `table.bandedColumns` Banded Columns

### Table Styles
- [ ] wire · [ ] test — `table.style` Table Styles

## Chart Design  (8 wireable / 8)

### Chart Layouts
- [ ] wire · [ ] test — `chart.addElement` Add Chart Element
- [ ] wire · [ ] test — `chart.quickLayout` Quick Layout

### Chart Styles
- [ ] wire · [ ] test — `chart.changeColors` Change Colors
- [ ] wire · [ ] test — `chart.set` Chart Styles

### Data
- [ ] wire · [ ] test — `chart.switchRowColumn` Switch Row/Column
- [ ] wire · [ ] test — `chart.selectData` Select Data

### Type
- [ ] wire · [ ] test — `chart.changeType` Change Chart Type

### Location
- [ ] wire · [ ] test — `chart.move` Move Chart

## Format  (3 wireable / 3)

### Current Selection
- [ ] wire · [ ] test — `chart.formatSelection` Format Selection

### Shape Styles
- [ ] wire · [ ] test — `chart.shapeFill` Shape Fill
- [ ] wire · [ ] test — `chart.shapeOutline` Shape Outline

## PivotTable Analyze  (13 wireable / 13)

### Show
- [ ] wire · [ ] test — `pivot.fieldList` Field List

### Data
- [ ] wire · [ ] test — `pivot.refresh` Refresh
- [ ] wire · [ ] test — `pivot.changeSource` Change Data Source

### Calculations
- [ ] wire · [ ] test — `pivot.calculatedField` Fields, Items & Sets

### Fields
- [ ] wire · [ ] test — `pivot.addField` Add Field
- [ ] wire · [ ] test — `pivot.removeField` Remove Field
- [ ] wire · [ ] test — `pivot.moveField` Move Field

### Active Field
- [ ] wire · [ ] test — `pivot.valueSettings` Value Field Settings
- [ ] wire · [ ] test — `pivot.collapse` Collapse Field

### Filter
- [ ] wire · [ ] test — `pivot.filter` Filter

### Sort
- [ ] wire · [ ] test — `pivot.sort` Sort

### Group
- [ ] wire · [ ] test — `pivot.group` Group Field

### Actions
- [ ] wire · [ ] test — `pivot.delete` Clear All

## PivotTable Design  (4 wireable / 4)

### Layout
- [ ] wire · [ ] test — `pivot.grandTotals` Grand Totals
- [ ] wire · [ ] test — `pivot.subtotals` Subtotals
- [ ] wire · [ ] test — `pivot.reportLayout` Report Layout

### PivotTable Styles
- [ ] wire · [ ] test — `pivot.style` PivotTable Styles

