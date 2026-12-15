# UbotCAD P0 Embedded Interoperability — đợt 1 (15/12/2026)

Nguồn: `UbotCAD_P0_Embedded_Interoperability_LPC_20261215.md` (phụ lục của Office Master V4 và
P0 Extension REV2) và 2 ảnh người dùng báo lỗi ngày 15/12:

- E02: kích đúp vào ô H3 của bảng Gantt dán từ `Tiến độ thiết kế.xlsx` mở hộp Edit Table Cell
  chỉ có nút, không có ô nhập; dòng đỏ "ERPCons Sheets is not installed at the expected location".
- E01: bảng dán vào cần phóng to/thu nhỏ khi chèn mà vẫn in rõ nét (vector).

Đợt này chỉ đóng R02, R03, R04 và kiểm R05 ở mức bảng tính dán vào. Các R còn lại giữ nguyên
trạng thái, chưa được đánh dấu PASS.

## RCA

| ID | Gốc lỗi (file:dòng trước khi sửa) | Sửa ở tầng sở hữu | Test |
|---|---|---|---|
| R02 | Hai lớp chặn. (1) `crates/ui-egui/src/sheetcell.rs` `dialog`: khi bảng có liên kết workbook thì nhánh `if let Some(source) = &cell.link` bỏ hẳn `TextEdit` và nút OK, chỉ còn nút mở Sheets; `open` còn mở thẳng Sheets khi kích đúp. (2) `crates/engine/src/cmd/table.rs` `run_set` từ chối mọi lần sửa ô liên kết ("Edit linked cells in Excel Office…"). Không có Sheets là không sửa được ô nào. | Kích đúp luôn mở trình sửa ô trong app. Engine vẫn khoá ô liên kết với script/AI; riêng hộp thoại gửi `local: true` để sửa bản trong bản vẽ, hộp thoại ghi rõ Làm mới sẽ lấy lại số của tệp. Mở tệp nguồn là nút riêng, chỉ bật khi chưa sửa chữ. OK đi qua `tabledit` (Undo được, chặn khi bản vẽ đã đổi). | `sheetcell::tests::linked_cell_edits_in_cad_without_sheets_installed`, `table::breaks::tests::linked_formula_uses_saved_results…` |
| R03 | `sheetcell.rs` `open_workbook` và script PowerShell trong `sheetlink.rs` ghép cứng `%LOCALAPPDATA%\Programs\ERPCons\Sheets\sheetsErpcons.exe`. Máy cài theo máy (Program Files), chỉ cài bộ ERPCons Office, hoặc chỉ dùng Excel đều báo lỗi này. | `crates/ui-egui/src/sheetapp.rs`: tìm ERPCons Sheets rồi ERPCons Office theo thư mục mặc định (theo người dùng và theo máy), App Paths và ProgID `.xlsx` ở HKCU/HKLM/WOW6432Node. Nếu không có thì mở bằng ứng dụng Windows gán cho `.xlsx` (Excel Office). Chỉ chạy tệp exe cục bộ, đúng tên, đường dẫn tệp là đối số duy nhất, không qua chuỗi shell. | `sheetapp::tests::*` |
| R04 | `crates/doc/src/entity.rs` `grips`/`tablebreak.rs` `grip_points`: bảng và ảnh chỉ có một tay nắm là điểm chèn, `grips.rs` `stretch_grip` coi mọi tay nắm của Table/Image là di chuyển. Không có cách kéo để đổi tỉ lệ. PASTECLIP không có tuỳ chọn tỉ lệ khi chèn. | Bảng một phần và ảnh không cắt có thêm tay nắm góc xa. Kéo tay nắm này thì phóng đều quanh điểm chèn: hệ số = hình chiếu lên đường chéo, giữ tỉ lệ khung, giới hạn 1e-6..1e6, từ chối NaN/0/âm. Đi qua `Mat3::scale_about` giống lệnh SCALE (cột, hàng, chữ, lề cùng nhân). PASTECLIP/PASTEBLOCK có `[Scale]` ở lời nhắc điểm chèn. | `grips_tests::pasted_table_and_image_scale_from_the_corner_grip`, `rich::tests::paste_scale_option_sizes_the_table` |
| R05 | Bảng dán là TABLE gốc của CAD: lưới là đường, nền là vùng tô, chữ là glyph. PDF dựng từ cùng danh sách hình như màn hình, không chụp viewport. | Không đổi mã; thêm test chặn hồi quy. | `rich::tests::pasted_table_plots_as_vector` |

## Đợt 2 — chế độ B: bảng nhúng sửa như Excel (15/12, sau phản hồi người dùng)

Phản hồi: hộp "Sửa ô bảng" chỉ sửa được một ô bằng chữ thường, không tự liên kết tệp gốc, công thức
không tính lại và ô sửa xong mất kiểu chữ. Đợt 2 làm theo §5.4 và R08 của tài liệu:

| Vấn đề | Gốc lỗi | Sửa | Test |
|---|---|---|---|
| Ô sửa xong mất kiểu chữ | `sheetcell.rs` `apply` gửi `mtext_literal(text)` thay cả MTEXT có mã định dạng (phông, màu, cỡ chữ) của ô dán | `cadcraft_doc::mtext_restyle` giữ mã định dạng đầu của ô và bọc chữ mới; dùng khi sửa và khi tính lại công thức | `doc::tests::restyled_cell_text_keeps_the_pasted_look`, `clipboard_formulas::editing_cells_…` |
| Công thức Excel thành số chết | `rich.rs` `to_table` đặt `formula: None`; HTML Excel có `x:fmla` theo toạ độ sheet nhưng không nói vùng chép bắt đầu ở đâu | App đọc thêm mục clipboard "Link" (`R3C2:…`) và `SourceURL`; `RichTable.sheet_rows/cols` ánh xạ ô sheet → ô bảng (cả khi đọc .xlsx, bỏ hàng/cột ẩn); `formula::relocate` dời tham chiếu. Chỉ giữ công thức khi tính lại trong CAD ra đúng số Excel đang hiện; còn lại (VLOOKUP, sheet khác, ô ngoài vùng) giữ giá trị và ghi chú số ô — không bịa kết quả | `clipboard_formulas::*`, `formula::tests::relocating_…` |
| Số hiện sai định dạng sau khi tính | Kiểu ô dán là `CellFormat::Text` (hiện chuỗi công thức), không có định dạng số Excel | `TableCell.value_format` (`ValueFormat`: số lẻ, dấu nhóm, dấu thập phân, %, tiền tố/hậu tố) học từ chữ Excel hiện, đối chiếu giá trị thô `x:num`; số gõ vào ô có định dạng được định dạng như Excel (`1800` → `1.800,00`) | `valuefmt::tests::*` |
| Chỉ sửa một ô | Hộp thoại một ô | Trình sửa dạng lưới: cột chữ, hàng số, màu nền/màu chữ/đậm, ô gộp, thanh công thức; phím Excel (mũi tên, Enter, Tab, F2, gõ đè, Delete, Ctrl+A/C/X/V, Esc); kết quả công thức hiện ngay khi gõ; Lưu = một lệnh `table.setcells` (một bước Undo); công thức CAD không tính được bị chặn kèm tên ô | `sheetcell::tests::*` |
| Không tự liên kết tệp gốc | Chỉ nhận cửa sổ ERPCons Sheets đang mở | Thêm nguồn thứ hai: tệp Excel đã lưu theo `SourceURL` (chỉ ổ đĩa cục bộ), chỉ liên kết khi tệp chứa đúng và duy nhất vùng ô đã dán; tệp chưa lưu/khác thì báo và bảng vẫn sửa được trong CAD | `clipboard_formulas::excel_link_and_source_url_become_marks` |

Ghi chú lệch tài liệu: §5.1 ghi "không bật link từ đường dẫn clipboard". Theo yêu cầu người dùng
15/12 ("không tự liên kết tệp gốc" là lỗi), UbotCAD liên kết khi tệp đã lưu khớp đúng từng ô; nếu
cần đúng tài liệu thì chỉ việc bỏ nhánh `SourceURL` trong `sheetlink::attach`.

## Chưa làm

R01 (sổ ghi mất mát đầy đủ), R06–R12, payload workbook nhúng nguyên bản, bộ 150 ca trong
`04_TEST_MATRIX.csv`, UAT trên máy người báo lỗi.

## Chưa làm trong đợt 1

R01 (đàm phán định dạng clipboard và sổ ghi mất mát), R06–R12, mô hình đối tượng nhúng có
payload workbook (chế độ B) và bộ test 150 ca trong `04_TEST_MATRIX.csv` vẫn còn mở. Chưa chạy
UAT trên máy của người báo lỗi. Cách thử lại theo runbook §7: dán Gantt, kích đúp H3, sửa rồi OK,
Undo; kéo tay nắm góc ×0,5 và ×2; `PASTECLIP` → `S` → `0.5`; in A3 ra PDF rồi phóng to xem nét.
