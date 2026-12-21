// Generated from the pinned GridCraft engine's ribbon catalog
// (forkable-co/gridcraft `crates/engine/src/catalog.rs`): every ribbon
// tab/group/button, with its engine command id. Do not hand-edit — regenerate
// when the engine pin moves. Which buttons are ENABLED is decided at runtime by
// the live `engine.commands` catalog (each command's own `enabled` flag for the
// current workbook), not by a hand-maintained list here or in Ribbon.tsx, so the
// shell can never drift from what the engine can do (see docs/ribbon-parity.md).

export type RibbonItem = { label: string; command: string };
export type RibbonGroup = { name: string; items: RibbonItem[] };
export type RibbonTab = { name: string; groups: RibbonGroup[] };

export const RIBBON: RibbonTab[] = [
  { name: "File", groups: [
    { name: "File", items: [
      { label: "New", command: "file.new" },
      { label: "Open", command: "file.open" },
      { label: "Save", command: "file.save" },
      { label: "Save As", command: "file.saveAs" },
      { label: "Close", command: "file.close" },
      { label: "Print", command: "file.print" },
    ] },
    { name: "Export", items: [
      { label: "Export to PDF", command: "file.exportPdf" },
      { label: "CSV", command: "file.exportCsv" },
      { label: "Web Page", command: "file.exportHtml" },
    ] },
    { name: "Info", items: [
      { label: "Properties", command: "file.properties" },
    ] },
    { name: "Options", items: [
      { label: "Options", command: "file.options" },
    ] },
  ] },
  { name: "Home", groups: [
    { name: "Clipboard", items: [
      { label: "Paste", command: "edit.paste" },
      { label: "Paste Special", command: "edit.pasteSpecial" },
      { label: "Cut", command: "edit.cut" },
      { label: "Copy", command: "edit.copy" },
      { label: "Format Painter", command: "edit.formatPainter" },
    ] },
    { name: "Font", items: [
      { label: "Font", command: "home.fontName" },
      { label: "Font Size", command: "home.fontSize" },
      { label: "Increase Font Size", command: "home.increaseFontSize" },
      { label: "Decrease Font Size", command: "home.decreaseFontSize" },
      { label: "Bold", command: "home.bold" },
      { label: "Italic", command: "home.italic" },
      { label: "Underline", command: "home.underline" },
      { label: "Double Underline", command: "home.doubleUnderline" },
      { label: "Strikethrough", command: "home.strikethrough" },
      { label: "Superscript", command: "home.superscript" },
      { label: "Subscript", command: "home.subscript" },
      { label: "Borders", command: "home.borders" },
      { label: "Draw Border", command: "home.drawBorder" },
      { label: "Fill Color", command: "home.fillColor" },
      { label: "Font Color", command: "home.fontColor" },
    ] },
    { name: "Alignment", items: [
      { label: "Top Align", command: "home.alignTop" },
      { label: "Middle Align", command: "home.alignMiddle" },
      { label: "Bottom Align", command: "home.alignBottom" },
      { label: "Orientation", command: "home.orientation" },
      { label: "Align Left", command: "home.alignLeft" },
      { label: "Center", command: "home.alignCenter" },
      { label: "Align Right", command: "home.alignRight" },
      { label: "Decrease Indent", command: "home.decreaseIndent" },
      { label: "Increase Indent", command: "home.increaseIndent" },
      { label: "Wrap Text", command: "home.wrapText" },
      { label: "Merge & Center", command: "home.mergeCenter" },
      { label: "Merge Across", command: "home.mergeAcross" },
      { label: "Merge Cells", command: "home.mergeCells" },
      { label: "Unmerge Cells", command: "home.unmergeCells" },
    ] },
    { name: "Number", items: [
      { label: "Number Format", command: "home.numberFormat" },
      { label: "Accounting Number Format", command: "home.accounting" },
      { label: "Percent Style", command: "home.percent" },
      { label: "Comma Style", command: "home.comma" },
      { label: "Increase Decimal", command: "home.increaseDecimal" },
      { label: "Decrease Decimal", command: "home.decreaseDecimal" },
    ] },
    { name: "Styles", items: [
      { label: "Conditional Formatting", command: "home.conditionalFormat" },
      { label: "Clear Rules", command: "home.clearRules" },
      { label: "Manage Rules", command: "home.manageRules" },
      { label: "Format as Table", command: "home.formatAsTable" },
      { label: "Cell Styles", command: "home.cellStyle" },
      { label: "New Cell Style", command: "home.newCellStyle" },
    ] },
    { name: "Cells", items: [
      { label: "Insert Cells", command: "home.insertCells" },
      { label: "Insert Sheet Rows", command: "home.insertRows" },
      { label: "Insert Sheet Columns", command: "home.insertColumns" },
      { label: "Insert Sheet", command: "home.insertSheet" },
      { label: "Delete Cells", command: "home.deleteCells" },
      { label: "Delete Sheet Rows", command: "home.deleteRows" },
      { label: "Delete Sheet Columns", command: "home.deleteColumns" },
      { label: "Delete Sheet", command: "home.deleteSheet" },
      { label: "Row Height", command: "home.rowHeight" },
      { label: "AutoFit Row Height", command: "home.autofitRowHeight" },
      { label: "Column Width", command: "home.columnWidth" },
      { label: "AutoFit Column Width", command: "home.autofitColumnWidth" },
      { label: "Default Width", command: "home.defaultWidth" },
      { label: "Hide Rows", command: "home.hideRows" },
      { label: "Hide Columns", command: "home.hideColumns" },
      { label: "Unhide Rows", command: "home.unhideRows" },
      { label: "Unhide Columns", command: "home.unhideColumns" },
      { label: "Hide Sheet", command: "sheet.hide" },
      { label: "Unhide Sheet", command: "sheet.unhide" },
      { label: "Rename Sheet", command: "sheet.rename" },
      { label: "Move or Copy Sheet", command: "sheet.move" },
      { label: "Tab Color", command: "sheet.tabColor" },
      { label: "Protect Sheet", command: "review.protectSheet" },
      { label: "Lock Cell", command: "home.lockCell" },
      { label: "Format Cells", command: "home.formatCells" },
    ] },
    { name: "Editing", items: [
      { label: "AutoSum", command: "formulas.autoSum" },
      { label: "Fill Down", command: "edit.fillDown" },
      { label: "Fill Right", command: "edit.fillRight" },
      { label: "Fill Up", command: "edit.fillUp" },
      { label: "Fill Left", command: "edit.fillLeft" },
      { label: "Series", command: "edit.fillSeries" },
      { label: "Flash Fill", command: "edit.flashFill" },
      { label: "Clear All", command: "edit.clearAll" },
      { label: "Clear Formats", command: "edit.clearFormats" },
      { label: "Clear Contents", command: "edit.clearContents" },
      { label: "Clear Comments", command: "edit.clearComments" },
      { label: "Clear Hyperlinks", command: "edit.clearHyperlinks" },
      { label: "Sort A to Z", command: "data.sortAscending" },
      { label: "Sort Z to A", command: "data.sortDescending" },
      { label: "Custom Sort", command: "data.sort" },
      { label: "Filter", command: "data.filter" },
      { label: "Clear Filter", command: "data.clearFilter" },
      { label: "Reapply", command: "data.reapply" },
      { label: "Find", command: "edit.find" },
      { label: "Replace", command: "edit.replace" },
      { label: "Go To", command: "edit.goTo" },
      { label: "Go To Special", command: "edit.goToSpecial" },
    ] },
    { name: "Add-ins", items: [
      { label: "Add-ins", command: "home.addIns" },
    ] },
  ] },
  { name: "Insert", groups: [
    { name: "Tables", items: [
      { label: "PivotTable", command: "insert.pivotTable" },
      { label: "Recommended PivotTables", command: "insert.recommendedPivotTables" },
      { label: "Table", command: "insert.table" },
    ] },
    { name: "Illustrations", items: [
      { label: "Pictures", command: "insert.picture" },
      { label: "Shapes", command: "insert.shape" },
      { label: "Icons", command: "insert.icons" },
      { label: "Diagram", command: "insert.smartArt" },
      { label: "Screenshot", command: "insert.screenshot" },
    ] },
    { name: "Charts", items: [
      { label: "Recommended Charts", command: "insert.recommendedCharts" },
      { label: "Charts", command: "insert.chart" },
      { label: "PivotChart", command: "insert.pivotChart" },
      { label: "Maps", command: "insert.map" },
    ] },
    { name: "Sparklines", items: [
      { label: "Sparklines", command: "insert.sparkline" },
    ] },
    { name: "Filters", items: [
      { label: "Slicer", command: "insert.slicer" },
      { label: "Timeline", command: "insert.timeline" },
    ] },
    { name: "Links", items: [
      { label: "Link", command: "insert.link" },
    ] },
    { name: "Comments", items: [
      { label: "Comment", command: "review.newComment" },
    ] },
    { name: "Text", items: [
      { label: "Text Box", command: "insert.textBox" },
      { label: "Header & Footer", command: "pageLayout.headerFooter" },
      { label: "Decorative Text", command: "insert.wordArt" },
      { label: "Signature Line", command: "insert.signatureLine" },
      { label: "Object", command: "insert.object" },
    ] },
    { name: "Symbols", items: [
      { label: "Equation", command: "insert.equation" },
      { label: "Symbol", command: "insert.symbol" },
    ] },
    { name: "Cell Controls", items: [
      { label: "Checkbox", command: "insert.checkbox" },
    ] },
  ] },
  { name: "Draw", groups: [
    { name: "Tools", items: [
      { label: "Pen", command: "draw.pen" },
      { label: "Eraser", command: "draw.eraser" },
      { label: "Lasso Select", command: "draw.lasso" },
    ] },
    { name: "Convert", items: [
      { label: "Ink to Shape", command: "draw.inkToShape" },
    ] },
  ] },
  { name: "Page Layout", groups: [
    { name: "Themes", items: [
      { label: "Themes", command: "pageLayout.theme" },
      { label: "Colors", command: "pageLayout.themeColors" },
      { label: "Fonts", command: "pageLayout.themeFonts" },
      { label: "Effects", command: "pageLayout.themeEffects" },
    ] },
    { name: "Page Setup", items: [
      { label: "Margins", command: "pageLayout.margins" },
      { label: "Orientation", command: "pageLayout.orientation" },
      { label: "Size", command: "pageLayout.size" },
      { label: "Print Area", command: "pageLayout.printArea" },
      { label: "Breaks", command: "pageLayout.breaks" },
      { label: "Background", command: "pageLayout.background" },
      { label: "Print Titles", command: "pageLayout.printTitles" },
      { label: "Page Setup", command: "pageLayout.pageSetup" },
    ] },
    { name: "Scale to Fit", items: [
      { label: "Scale to Fit", command: "pageLayout.scaleToFit" },
    ] },
    { name: "Sheet Options", items: [
      { label: "View Gridlines", command: "view.gridlines" },
      { label: "Print Gridlines", command: "pageLayout.printGridlines" },
      { label: "View Headings", command: "view.headings" },
      { label: "Print Headings", command: "pageLayout.printHeadings" },
    ] },
    { name: "Arrange", items: [
      { label: "Bring Forward", command: "arrange.bringForward" },
      { label: "Send Backward", command: "arrange.sendBackward" },
      { label: "Selection Pane", command: "arrange.selectionPane" },
      { label: "Align", command: "arrange.align" },
      { label: "Group", command: "arrange.group" },
      { label: "Rotate", command: "arrange.rotate" },
    ] },
  ] },
  { name: "Formulas", groups: [
    { name: "Function Library", items: [
      { label: "Insert Function", command: "formulas.insertFunction" },
      { label: "Recently Used", command: "formulas.recentlyUsed" },
      { label: "Financial", command: "formulas.financial" },
      { label: "Logical", command: "formulas.logical" },
      { label: "Text", command: "formulas.text" },
      { label: "Date & Time", command: "formulas.dateTime" },
      { label: "Lookup & Reference", command: "formulas.lookupReference" },
      { label: "Math & Trig", command: "formulas.mathTrig" },
      { label: "More Functions", command: "formulas.moreFunctions" },
    ] },
    { name: "Defined Names", items: [
      { label: "Name Manager", command: "formulas.nameManager" },
      { label: "Define Name", command: "formulas.defineName" },
      { label: "Use in Formula", command: "formulas.useInFormula" },
      { label: "Create from Selection", command: "formulas.createFromSelection" },
    ] },
    { name: "Formula Auditing", items: [
      { label: "Trace Precedents", command: "formulas.tracePrecedents" },
      { label: "Trace Dependents", command: "formulas.traceDependents" },
      { label: "Remove Arrows", command: "formulas.removeArrows" },
      { label: "Show Formulas", command: "formulas.showFormulas" },
      { label: "Error Checking", command: "formulas.errorChecking" },
      { label: "Evaluate Formula", command: "formulas.evaluateFormula" },
      { label: "Watch Window", command: "formulas.watchWindow" },
    ] },
    { name: "Calculation", items: [
      { label: "Calculation Options", command: "formulas.calculationOptions" },
      { label: "Calculate Now", command: "formulas.calculateNow" },
      { label: "Calculate Sheet", command: "formulas.calculateSheet" },
    ] },
  ] },
  { name: "Data", groups: [
    { name: "Get & Transform Data", items: [
      { label: "Get Data", command: "data.getData" },
      { label: "From Text/CSV", command: "data.fromTextCsv" },
      { label: "From Web", command: "data.fromWeb" },
      { label: "From Table/Range", command: "data.fromTableRange" },
    ] },
    { name: "Queries & Connections", items: [
      { label: "Refresh All", command: "data.refreshAll" },
      { label: "Queries & Connections", command: "data.queriesConnections" },
    ] },
    { name: "Data Types", items: [
      { label: "Stocks", command: "data.stocks" },
      { label: "Geography", command: "data.geography" },
    ] },
    { name: "Sort & Filter", items: [
      { label: "Sort A to Z", command: "data.sortAscending" },
      { label: "Sort Z to A", command: "data.sortDescending" },
      { label: "Sort", command: "data.sort" },
      { label: "Filter", command: "data.filter" },
      { label: "Clear", command: "data.clearFilter" },
      { label: "Reapply", command: "data.reapply" },
      { label: "Advanced", command: "data.advancedFilter" },
    ] },
    { name: "Data Tools", items: [
      { label: "Text to Columns", command: "data.textToColumns" },
      { label: "Flash Fill", command: "data.flashFill" },
      { label: "Remove Duplicates", command: "data.removeDuplicates" },
      { label: "Data Validation", command: "data.validation" },
      { label: "Circle Invalid Data", command: "data.circleInvalid" },
      { label: "Consolidate", command: "data.consolidate" },
      { label: "Relationships", command: "data.relationships" },
    ] },
    { name: "Forecast", items: [
      { label: "Scenario Manager", command: "data.scenarioManager" },
      { label: "Goal Seek", command: "data.goalSeek" },
      { label: "Data Table", command: "data.dataTable" },
      { label: "Forecast Sheet", command: "data.forecastSheet" },
    ] },
    { name: "Outline", items: [
      { label: "Group", command: "data.group" },
      { label: "Ungroup", command: "data.ungroup" },
      { label: "Subtotal", command: "data.subtotal" },
      { label: "Show Detail", command: "data.showDetail" },
      { label: "Hide Detail", command: "data.hideDetail" },
    ] },
    { name: "Analysis", items: [
      { label: "Analyze Data", command: "data.analyzeData" },
      { label: "Solver", command: "data.solver" },
      { label: "Data Analysis", command: "data.analysisToolPak" },
    ] },
  ] },
  { name: "Review", groups: [
    { name: "Proofing", items: [
      { label: "Spelling", command: "review.spelling" },
      { label: "Thesaurus", command: "review.thesaurus" },
      { label: "Workbook Statistics", command: "review.workbookStatistics" },
    ] },
    { name: "Accessibility", items: [
      { label: "Check Accessibility", command: "review.checkAccessibility" },
    ] },
    { name: "Insights", items: [
      { label: "Smart Lookup", command: "review.smartLookup" },
    ] },
    { name: "Language", items: [
      { label: "Translate", command: "review.translate" },
    ] },
    { name: "Comments", items: [
      { label: "New Comment", command: "review.newComment" },
      { label: "Delete Comment", command: "review.deleteComment" },
      { label: "Previous Comment", command: "review.previousComment" },
      { label: "Next Comment", command: "review.nextComment" },
      { label: "Show Comments", command: "review.showComments" },
    ] },
    { name: "Notes", items: [
      { label: "New Note", command: "review.newNote" },
      { label: "Show/Hide Note", command: "review.showNote" },
      { label: "Show All Notes", command: "review.showAllNotes" },
      { label: "Convert to Comments", command: "review.convertToComments" },
    ] },
    { name: "Protect", items: [
      { label: "Protect Sheet", command: "review.protectSheet" },
      { label: "Unprotect Sheet", command: "review.unprotectSheet" },
      { label: "Protect Workbook", command: "review.protectWorkbook" },
      { label: "Allow Edit Ranges", command: "review.allowEditRanges" },
    ] },
    { name: "Changes", items: [
      { label: "Show Changes", command: "review.showChanges" },
    ] },
  ] },
  { name: "View", groups: [
    { name: "Workbook Views", items: [
      { label: "Normal", command: "view.normal" },
      { label: "Page Break Preview", command: "view.pageBreakPreview" },
      { label: "Page Layout", command: "view.pageLayout" },
      { label: "Custom Views", command: "view.customViews" },
    ] },
    { name: "Show", items: [
      { label: "Ruler", command: "view.ruler" },
      { label: "Formula Bar", command: "view.formulaBar" },
      { label: "Gridlines", command: "view.gridlines" },
      { label: "Headings", command: "view.headings" },
    ] },
    { name: "Zoom", items: [
      { label: "Zoom", command: "view.zoom" },
      { label: "100%", command: "view.zoom100" },
      { label: "Zoom to Selection", command: "view.zoomToSelection" },
    ] },
    { name: "Window", items: [
      { label: "New Window", command: "view.newWindow" },
      { label: "Arrange All", command: "view.arrangeAll" },
      { label: "Freeze Panes", command: "view.freezePanes" },
      { label: "Freeze Top Row", command: "view.freezeTopRow" },
      { label: "Freeze First Column", command: "view.freezeFirstColumn" },
      { label: "Unfreeze Panes", command: "view.unfreezePanes" },
      { label: "Split", command: "view.split" },
      { label: "Hide", command: "view.hideWindow" },
      { label: "Unhide", command: "view.unhideWindow" },
      { label: "Switch Windows", command: "view.switchWindows" },
    ] },
    { name: "Macros", items: [
      { label: "Macros", command: "view.macros" },
      { label: "Record Macro", command: "macro.record" },
    ] },
  ] },
  { name: "Automate", groups: [
    { name: "Scripting Tools", items: [
      { label: "New Script", command: "automate.newScript" },
      { label: "All Scripts", command: "automate.allScripts" },
      { label: "Record Actions", command: "automate.recordActions" },
      { label: "Trust Scripts", command: "automate.trustScripts" },
    ] },
  ] },
  { name: "Developer", groups: [
    { name: "Controls", items: [
      { label: "Button (Form Control)", command: "insert.button" },
      { label: "Spin Button (Form Control)", command: "insert.spinButton" },
      { label: "Scroll Bar (Form Control)", command: "insert.slider" },
      { label: "Properties", command: "control.format" },
    ] },
  ] },
  { name: "Table Design", groups: [
    { name: "Properties", items: [
      { label: "Table Name", command: "table.rename" },
      { label: "Resize Table", command: "table.resize" },
    ] },
    { name: "Tools", items: [
      { label: "Summarize with PivotTable", command: "table.summarizePivot" },
      { label: "Remove Duplicates", command: "table.removeDuplicates" },
      { label: "Convert to Range", command: "table.convertToRange" },
      { label: "Insert Slicer", command: "table.insertSlicer" },
    ] },
    { name: "Table Style Options", items: [
      { label: "Header Row", command: "table.headerRow" },
      { label: "Total Row", command: "table.totalRow" },
      { label: "Banded Rows", command: "table.bandedRows" },
      { label: "First Column", command: "table.firstColumn" },
      { label: "Last Column", command: "table.lastColumn" },
      { label: "Banded Columns", command: "table.bandedColumns" },
    ] },
    { name: "Table Styles", items: [
      { label: "Table Styles", command: "table.style" },
    ] },
  ] },
  { name: "Chart Design", groups: [
    { name: "Chart Layouts", items: [
      { label: "Add Chart Element", command: "chart.addElement" },
      { label: "Quick Layout", command: "chart.quickLayout" },
    ] },
    { name: "Chart Styles", items: [
      { label: "Change Colors", command: "chart.changeColors" },
      { label: "Chart Styles", command: "chart.set" },
    ] },
    { name: "Data", items: [
      { label: "Switch Row/Column", command: "chart.switchRowColumn" },
      { label: "Select Data", command: "chart.selectData" },
    ] },
    { name: "Type", items: [
      { label: "Change Chart Type", command: "chart.changeType" },
    ] },
    { name: "Location", items: [
      { label: "Move Chart", command: "chart.move" },
    ] },
  ] },
  { name: "Format", groups: [
    { name: "Current Selection", items: [
      { label: "Format Selection", command: "chart.formatSelection" },
    ] },
    { name: "Shape Styles", items: [
      { label: "Shape Fill", command: "chart.shapeFill" },
      { label: "Shape Outline", command: "chart.shapeOutline" },
    ] },
  ] },
  { name: "PivotTable Analyze", groups: [
    { name: "Show", items: [
      { label: "Field List", command: "pivot.fieldList" },
    ] },
    { name: "Data", items: [
      { label: "Refresh", command: "pivot.refresh" },
      { label: "Change Data Source", command: "pivot.changeSource" },
    ] },
    { name: "Calculations", items: [
      { label: "Fields, Items & Sets", command: "pivot.calculatedField" },
    ] },
    { name: "Fields", items: [
      { label: "Add Field", command: "pivot.addField" },
      { label: "Remove Field", command: "pivot.removeField" },
      { label: "Move Field", command: "pivot.moveField" },
    ] },
    { name: "Active Field", items: [
      { label: "Value Field Settings", command: "pivot.valueSettings" },
      { label: "Collapse Field", command: "pivot.collapse" },
    ] },
    { name: "Filter", items: [
      { label: "Filter", command: "pivot.filter" },
    ] },
    { name: "Sort", items: [
      { label: "Sort", command: "pivot.sort" },
    ] },
    { name: "Group", items: [
      { label: "Group Field", command: "pivot.group" },
    ] },
    { name: "Actions", items: [
      { label: "Clear All", command: "pivot.delete" },
    ] },
  ] },
  { name: "PivotTable Design", groups: [
    { name: "Layout", items: [
      { label: "Grand Totals", command: "pivot.grandTotals" },
      { label: "Subtotals", command: "pivot.subtotals" },
      { label: "Report Layout", command: "pivot.reportLayout" },
    ] },
    { name: "PivotTable Styles", items: [
      { label: "PivotTable Styles", command: "pivot.style" },
    ] },
  ] },
];
