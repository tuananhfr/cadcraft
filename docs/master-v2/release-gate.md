# Release gate — Master V2, spreadsheet link + LISP (25/11)

Scope of this round: WP1 (Office/Excel paste), WP2 (Excel data link), WP3 (LISP: DCL dialogs,
missing functions, compiled LISP decision). XCLIP (WP4) was added on 26/11 after the LPC report;
WP5–WP7 are outside this request and stay NOT_CHECKED.

Branch `ubotcad/master-v2-table-lisp` (gitlab lpcteam/ubotcad) from 0.10.34 (229d553a).

## Gates

| Gate | Evidence | Status |
|---|---|---|
| G1 Paste keeps the sheet's formatting (TB-01, TB-03, TB-06) | `clipboard_rich_v2.rs`, `rich/tests.rs`, fixture `excel365_tb01.html` | PASS |
| G2 AutoCAD opens what UbotCAD saved (TB-10) | `oracle/tb10.lsp` in AutoCAD 2025 accoreconsole: 1 ACAD_TABLE → 13 objects after EXPLODE, colours and fonts kept | PASS |
| G3 Other clipboard producers (TB-02: Excel web, Sheets, ERPCons Office) | no fixtures recorded yet | NOT_CHECKED |
| G4 Excel link: sheet, range, formatting, values (TB-07) | `xlsx/tests.rs`, `datalink_xlsx.rs`, `link01.xlsx` | PASS |
| G5 Link survives save/reopen; missing file keeps cells (TB-09, TB-14) | `excel_link_saves_and_reopens`, `excel_link_update_sheet_range_and_text_only` | PASS |
| G6 Hostile workbook (TB-13): encrypted, ZIP64, bombs, `.xls` | `refuses_what_it_cannot_read` | PASS |
| G7 Real LPC workbooks | ignored test `xlsx_corpus` on 14 private workbooks: 14/14 read | PASS (private corpus, not in the repo) |
| G8 DCL dialogs run (LS-02) | `lisp::dcl::tests` (7), `lispdlg::tests` (2) | PASS |
| G9 LPC dialogs (LS-04, DCL part) | 13 DCL files / 29 dialogs of 0LPC.VLX parse and draw | PASS (visual check vs AutoCAD pending) |
| G10 Compiled LPC library (LS-03, LS-04) | ADR-004 option 2: `lisp/fas.rs`; `tests/lisp_fas.rs` (FAS from AutoCAD 2025 `vlisp-compile` in three modes give what the source gives in AutoCAD); 0LPC.VLX loads (28 FAS, 13 DCL), its 167 commands start (ignored tests `lpc_library_loads`, `lpc_commands_start` on the private file) | PARTIAL: LS-03 PASS; LS-04 run 27/11 on all 167 commands against AutoCAD 2025 (`oracle/ls04`): one drawing difference left besides the clipboard (DOIBLOCK1: the mirrored attribute is justified by the other end, its position hangs on the text width of txt.shx; W0 and the mirrored reference itself fixed 28/11); the 20 commands that open DCL dialogs run in AutoCAD with its GUI on 28/11 (`oracle/ls04/gui.ps1`, dialogs answered OK by window messages only): all 20 dialogs show the same values as in UbotCAD, the drawings same or both stopped at the same place except VCC (the routine's own arguments misaligned at an attribute prompt); the 29 whose prompts parted from AutoCAD's were gone through on 28/11 and none is left (fixes in `oracle/ls04/README.md`; the rest are accoreconsole's: no cursor for a direct distance, the pre-2012 ARRAY, two AutoCAD crashes), listed in `oracle/ls04/results.csv`; typed CHANGE, CHPROP, LEADER, -DIMSTYLE, -STYLE and COLOR as AutoCAD 2025 asks them (`oracle/cmd`, `tests/typed_commands.rs`); `entnext`/`entget`/`entmod` reach a block reference's ATTRIBs and SEQEND (`tests/lisp_attribs.rs`); typed -PLOT detailed and short as AutoCAD asks it, the model page setup kept in the DXF, 0LPC batch print I1 to files and to a printer (`oracle/cmd/p`, `tests/dash_plot.rs`, ignored `lpc_g7_batch_plot`) |
| G12 XCLIP (WP4): rectangle, polygon, polyline, inverted, ON/OFF, delete, clip depth, XCLIPFRAME; DXF/DWG both ways | `engine/tests/xclip.rs` (10); `oracle/xclip.lsp` in AutoCAD 2025 accoreconsole: AutoCAD opens and AUDITs what UbotCAD saved, XCLIP lists the same boundaries; UbotCAD reads AutoCAD's clips | PASS |
| G11 Regression (RG-06 subset): engine, doc, io, ui-egui suites, clippy native + wasm | engine/doc/io 2899 passed, 4 failed; ui-egui 1136 passed, 9 failed; every failure fails the same way on 229d553a (D-07, D-09); clippy native + wasm clean | PARTIAL (no new failure) |

## Open blockers

1. **0LPC.VLX** (G10): runs since 26/11 (ADR-004 option 2); the typed CHANGE, CHPROP, LEADER, -DIMSTYLE, -STYLE and COLOR it drives work as in AutoCAD 2025 (`oracle/cmd`); -PLOT since 27/11 (batch print I1–I4); LS-04 run on the 167 commands 27/11 (`oracle/ls04`); left: the 20 dialog commands checked by hand in AutoCAD (the 29 commands whose prompts parted from AutoCAD's were resolved 28/11), and the `cdsptbae.vlx` line the library loads (security note in `oracle/ls04/README.md`).
2. **TB-02 fixtures**: copy the LPC sheet from Excel on the web, Google Sheets and ERPCons Office
   and record the clipboard HTML (sanitised) as fixtures.
3. **D-07, D-09**: 13 tests that already fail on 0.10.34 (UI density, focus, recent files, UBPLOT worker, font panel, DWG byte comparison, architecture golden pictures drawn with this machine's fonts) to be triaged; not from this work.

## Signoffs

- QA: _pending_
- CAD lead: _pending_
- LPC owner (0LPC): _pending_

## Rollback

The TABLE's new link fields (`sheet`, `range`, `plain`) are optional (`serde(default)`), so files
saved by this build open in 0.10.34 with their cells as saved. **Hazard:** 0.10.34 reads every
link as CSV text, so running DATALINKUPDATE there on a table linked to an `.xlsx` replaces its
cells with unreadable text (one undo step brings them back). After a rollback, don't update
Excel-linked tables until this build is back. Not rehearsed yet on a release build.

## User-facing limitations

- Formulas: pasted cells and linked workbooks show the values Excel saved, not the formulas.
- Data links read files on the desktop only; `.xls` is not read.
- LISP: compiled FAS4/FAS5 and VLX run; older FAS formats and `.des` don't; a dialog can't be opened from inside another dialog's
  button action; slides in dialog images are not drawn.
