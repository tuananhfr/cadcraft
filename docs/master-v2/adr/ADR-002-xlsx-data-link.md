# ADR-002: Reading Excel workbooks for DATALINK

Status: accepted (2026-11-25) · Scope: Master V2 WP2 (§C2 "Link bảng tính", TB-07, TB-09, TB-13, TB-14)

## Context

DATALINK linked a table to CSV only; LPC's quantity sheets live in `.xlsx` workbooks with several
sheets, merged titles and number formats (defect D-02). The link must survive save/reopen and must
never update silently from a file that is missing or damaged.

Options: a crate such as `calamine` (values only, no styles), `umya-spreadsheet` (full model, large,
heavy dependencies), or a focused reader over the OOXML parts we need.

## Decision

A focused reader, `crates/engine/src/cmd/clipboard/xlsx.rs`, on dependencies the engine already
links for other formats: `miniz_oxide` (inflate) and `quick-xml`. It reads the ZIP central
directory, `workbook.xml` (sheets, hidden state, `date1904`), shared strings (with rich runs),
`styles.xml` (number formats, fonts, fills, borders, alignment, theme and indexed colours with
tints) and one worksheet (cells, merges, column widths, row heights, hidden rows and columns),
then builds the same `RichTable` as the clipboard (ADR-001) so the formatting path is shared.

Number formats are rendered as Excel shows them (sections, `0.0%`, `#,##0.00;(#,##0.00)`,
dates in the 1900 and 1904 systems with Excel's leap-year bug, rounding half away from zero
after a 15-digit snap).

## Safety limits (TB-13)

File ≤ 32 MB, each part ≤ 96 MB inflated, ≤ 20 000 ZIP entries, ≤ 4 M XML nodes, ≤ 65 000
styles, ≤ 2 000 rows × 200 columns read (reported). Encrypted and ZIP64 archives, OLE `.xls`
and password-protected workbooks are refused with a reason. No macros run (`.xlsm` VBA parts are
not read), external links are not followed.

## Consequences

- Formula cells show the value Excel saved; a workbook saved without calculated values says how
  many cells have none (TB-07: no silent wrong numbers).
- DATALINKUPDATE reads the file again; when it is missing or unreadable the table keeps its cells
  and the error is reported (TB-14).
- The link (path, sheet, range, formatting choice) is saved with the table (DXF/DWG xdata, JSON)
  and reopens (TB-09).
- Not done: `.xls` (BIFF), write-back to Excel, links on the web build (no file paths there).
