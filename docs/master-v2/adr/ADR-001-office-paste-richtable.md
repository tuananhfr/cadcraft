# ADR-001: Office/Excel paste as a native TABLE (reuse vs build)

Status: accepted (2026-11-25) · Scope: Master V2 WP1 (§C1–C3, TB-01…TB-06, TB-10)

## Context

Cells copied from Excel 365, Excel on the web, Google Sheets and the ERPCons Office sheet reached
UbotCAD as tab-separated text only: fills, fonts, borders, merged cells, column widths and row
heights were lost, and long text overlapped its neighbours (defect D-01). The clipboard does carry
the formatting, as `text/html` (CF_HTML on Windows) with inline and `<style>` CSS.

Options:

1. Reuse the ERPCons Office spreadsheet engine inside UbotCAD.
2. Build a small HTML-table reader (RichTable) that maps the clipboard's CSS onto the existing
   TABLE entity and its cell styles.
3. Paste a picture (EMF/PNG) of the cells.

## Decision

Option 2. `crates/engine/src/cmd/clipboard/rich.rs` parses the HTML table (sanitised: no scripts,
no external fetches, size caps) into a `RichTable` (cells, spans, CSS per cell) and PASTESPEC
offers it as (A) a TABLE with cell styles or (B) separate primitives (SOLID fills, LINE borders,
MTEXT); TSV stays the fallback with a notice of what is lost.

## Why not the others

- The Office engine is a browser bundle (JS + its own model); embedding it in the native/wasm CAD
  core would add a second document model and a large dependency for a one-way import. No licence
  or bundle-size audit is needed for option 2: it is our own code.
- A picture can't be edited or measured, and plots badly.

## Consequences

- What maps: fill colours, font family/size/bold/italic/underline/colour, horizontal and vertical
  alignment, wrap, borders (weight by CSS width), merges, column widths and row heights (pt).
  Dashed/dotted borders are drawn solid (reported).
- Formulas are not on the clipboard: cells carry Excel's displayed values (TB-07 limitation; a
  linked workbook is the way to keep the source, see ADR-002).
- Oracle: AutoCAD 2025 `accoreconsole` opens the DXF saved from a pasted table (TB-10, PASS).
