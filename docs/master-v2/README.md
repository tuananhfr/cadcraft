# UbotCAD Master V2 — spreadsheet link and LISP (evidence, 25/11)

What this round covers from `UbotCAD_MASTER_V2_20261125`: the two reported problems, **"Link bảng
tính"** (Excel cells pasted or linked into a drawing) and **"LISP không chạy"** (LPC routines that
stop), with WP0 evidence in the formats of section J.

| WP | What | Status |
|---|---|---|
| WP1 | Paste Excel/Office cells keeping fills, fonts, borders, merges, sizes (PASTESPEC A: TABLE, B: primitives) | PASS (TB-01/03/06/10); TB-02 producers other than Excel 365 NOT_CHECKED |
| WP2 | DATALINK to `.xlsx`/`.xlsm` (sheet, range, formatting or text only), Data Link dialog, update and reopen | PASS desktop; web NOT_APPLICABLE |
| WP3 | DCL dialogs (22 functions, `base.dcl` tiles, dialog drawn in the window), `vl-sort-i`, `vl-string-position`, `regapp`, `grdraw`, APPLOAD keeps `.dcl` | PASS; compiled `0LPC.VLX` loads and runs (ADR-004 option 2), per-command check PARTIAL |
| WP4 | XCLIP: clip block references and xrefs (rectangle, polygon, polyline, inverted), ON/OFF, delete, clip depth, generate polyline, XCLIPFRAME; read and written in DXF/DWG the way AutoCAD stores it | PASS (G12) |
| WP5–WP7 | performance, AI, release | outside this request: NOT_CHECKED |

## Files

- [inventory.csv](inventory.csv): features, code paths, commits, status
- [defects.csv](defects.csv): defects with root causes (D-01…D-08)
- [fixtures.json](fixtures.json): fixtures with sha256 and permission (private LPC files are only
  hashed, never committed)
- [compatibility.csv](compatibility.csv): AutoCAD behaviour vs UbotCAD, per function and file type
- [test-results.json](test-results.json): test runs on this branch
- [benchmark.csv](benchmark.csv): workbook read times
- [release-gate.md](release-gate.md): gates, blockers, rollback, limitations
- ADRs: [001 paste](adr/ADR-001-office-paste-richtable.md), [002 xlsx](adr/ADR-002-xlsx-data-link.md),
  [003 DCL](adr/ADR-003-dcl-runtime.md), [004 compiled LISP](adr/ADR-004-compiled-lisp.md)
- [oracle/](oracle/): AutoCAD accoreconsole script used for TB-10

## Re-running

```sh
# engine: paste, xlsx, data link, LISP and DCL
cargo test -p cadcraft-engine --lib clipboard
cargo test -p cadcraft-engine --lib lisp
cargo test -p cadcraft-engine --test datalink_xlsx --test clipboard_rich_v2
# UI: Data Link dialog, LISP dialogs, translations
cargo test -p cadcraft-ui-egui --lib datalinkdlg
cargo test -p cadcraft-ui-egui --lib lispdlg
cargo test -p cadcraft-ui-egui --lib i18n -- --test-threads=1
# private corpora (read locally, never committed)
UBOTCAD_XLSX_CORPUS=<folder of .xlsx> cargo test -p cadcraft-engine --test datalink_xlsx xlsx_corpus -- --ignored --nocapture
UBOTCAD_DCL_CORPUS=<folder of .dcl>   cargo test -p cadcraft-engine --lib dcl_corpus -- --ignored --nocapture
UBOTCAD_DCL_CORPUS=<folder of .dcl>   cargo test -p cadcraft-ui-egui --lib lisp_dialog_corpus -- --ignored --nocapture
```

Without the corpus variables those tests print BLOCKED (or return) instead of passing silently.

## For users (tiếng Việt)

- **Dán bảng từ Excel:** Ctrl+V (hoặc PASTESPEC) giữ màu nền, phông, viền, ô gộp, độ rộng cột và
  chiều cao hàng; chọn A (một TABLE sửa được) hoặc B (nét + chữ rời).
- **Liên kết Excel:** Chèn ▸ Liên kết dữ liệu (DATALINK) → chọn tệp `.xlsx`, trang tính, vùng ô,
  giữ định dạng hay chỉ lấy chữ. DATALINKUPDATE đọc lại tệp; mất tệp thì bảng giữ nguyên ô.
  Ô công thức hiện giá trị Excel đã lưu. Chỉ chạy ở bản cài đặt (bản web không đọc được đường dẫn).
- **LISP có hộp thoại:** nạp tệp `.lsp` cùng tệp `.dcl` của nó (APPLOAD nhận cả `.dcl`, hoặc để
  `.dcl` cùng thư mục với `.lsp`). Hộp thoại hiện trong cửa sổ; Esc = Cancel.
- **0LPC.VLX** (bản biên dịch): APPLOAD nạp thẳng tệp `.vlx`/`.fas` (FAS4, FAS5), các hộp thoại
  DCL bên trong được giữ sẵn cho `load_dialog`; vẫn qua hộp hỏi tin cậy như tệp `.lsp`. Xem ADR-004.
