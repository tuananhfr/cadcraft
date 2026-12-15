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

## Chưa làm trong đợt này

R01 (đàm phán định dạng clipboard và sổ ghi mất mát), R06–R12, mô hình đối tượng nhúng có
payload workbook (chế độ B) và bộ test 150 ca trong `04_TEST_MATRIX.csv` vẫn còn mở. Chưa chạy
UAT trên máy của người báo lỗi. Cách thử lại theo runbook §7: dán Gantt, kích đúp H3, sửa rồi OK,
Undo; kéo tay nắm góc ×0,5 và ×2; `PASTECLIP` → `S` → `0.5`; in A3 ra PDF rồi phóng to xem nét.
