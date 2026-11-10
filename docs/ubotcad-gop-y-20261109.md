# UBOT CAD góp ý 09/11/2026: đối chiếu và xử lý

Nguồn: `UBOT CAD_20261109.docx`, gồm 3 mục và 2 ảnh chụp màn hình. Nhánh `ubotcad/gy-20261109` được tách từ main 76a6c4a, đã gộp 0.10.10 (`codex/ubotcad-v6.7.4-data-safety`).

| # | Góp ý | Trạng thái | Ghi chú |
|---|---|---|---|
| 1 | Palette XREF có thêm lựa chọn chèn CAD, ảnh, PDF… như menu Attach của AutoCAD | Xong một phần | Đính kèm được DWG và ảnh. DWF/DGN/PDF/Point Cloud/Coordination Model có trong menu nhưng bị làm mờ. |
| 2 | Vẽ xong đối tượng thì biến mất, quét chọn vẫn thấy grip (Model: circle; Layout: khung MVIEW) | Đã sửa vòng tránh, chưa tái hiện | Có tùy chọn Hardware acceleration, và tự chuyển sang vẽ bằng CPU khi GPU báo lỗi. |
| 3 | Options cho chọn nơi lưu file PDF khi in | Xong (desktop) | Options ▸ Open and Save ▸ PDF and plot file location. |

## 1. Menu Attach trong palette External References

Nút "Attach DWG..." được thay bằng menu **Attach File** (Đính kèm tệp), xếp theo thứ tự của AutoCAD:

- **Attach DWG...**: như trước. Desktop chạy XATTACH; web chọn file qua trình duyệt.
- **Attach Image...**: chạy IMAGEATTACH, chọn PNG/JPEG bằng hộp chọn file, có ở cả desktop và web.
- **Attach DWF... / DGN... / PDF... / Point Cloud... / Coordination Model...**: có trong menu nhưng bị làm mờ. Rê chuột vào sẽ thấy dòng "Chưa có: UbotCAD chưa hiển thị được loại tham chiếu này". UbotCAD chưa có phần hiển thị underlay (lệnh ATTACH của engine cũng báo như vậy). Việc này là một tính năng riêng: cần đọc và vẽ PDF/DWF/DGN, lưu kèm DWG, và thêm vào `package.manifest` (mã `UNDERLAY_UNSUPPORTED`).

Hiện palette chỉ liệt kê xref DWG. Ảnh đã chèn chưa có trong danh sách như ở AutoCAD.

Code: `crates/ui-egui/src/xref_controls.rs` (`attach_menu`), `xrefs.rs`.
Test: `xref_controls::tests::the_attach_menu_lists_every_kind_and_offers_dwg_and_images`, `tests/xref_palette.rs::the_attach_menu_attaches_dwg_or_images_and_greys_out_the_rest`.

## 2. Đối tượng biến mất nhưng vẫn còn grip

**Tái hiện:** Đã thử trên bản desktop release qua kênh điều khiển: tạo bản vẽ mới, vẽ CIRCLE, quét chọn. Máy này (card đồ họa tích hợp) hiển thị đúng. Lỗi không tái hiện được.

**Nhận định:** Grip, lưới và khổ giấy được vẽ bằng egui. Đối tượng của bản vẽ (kể cả khung viewport trong Layout) được vẽ bằng pipeline GPU riêng của canvas (`draw_list_gpu`). Ảnh chụp cho thấy grip vẫn hiện còn đối tượng thì không, khớp với trường hợp pipeline GPU không vẽ được trên máy người báo lỗi (máy MSI, có thể dùng card đồ họa kép). Phần dựng display list đã được kiểm tra: kết quả dựng nền cũ không ghi đè được lên bản vẽ đã sửa, vì có `same_content` chặn.

**Đã làm:**
- **Options ▸ System ▸ Graphics ▸ Hardware acceleration** (JSON `hardwareAcceleration`, mặc định bật, lưu trong profile). Khi tắt, vùng vẽ được vẽ bằng CPU (`CadApp::apply_renderer`). Hướng dẫn người dùng: nếu vẽ xong không thấy đối tượng, tắt mục này và đối tượng sẽ hiện lại ngay, không cần khởi động lại.
- Khi wgpu báo lỗi hoặc mất thiết bị, canvas tự chuyển sang CPU cho đến khi khởi động lại. Thông báo "Lỗi đồ họa" nói rõ việc này. Trước đây app chỉ autosave và báo, vẫn tiếp tục vẽ bằng GPU.

**Cần từ người báo lỗi:** tên card đồ họa và phiên bản driver, phiên bản UbotCAD (desktop hay web), và file log trong `%APPDATA%\UbotCAD\logs`, để tìm lỗi gốc trong pipeline GPU.

Test: `options::tests::hardware_acceleration_and_gpu_faults_choose_the_renderer`.

## 3. Nơi lưu file PDF khi in

**Options ▸ Open and Save ▸ PDF and plot file location** (JSON `plotFolder`, lưu trong profile, có nút Browse... và None), nằm dưới "Automatic save file location". Khi đã chọn thư mục, hộp thoại lưu của Plot, Export PDF, Publish/PDF book và UBPlot publish mở sẵn ở thư mục đó, với tên file gợi ý theo bản vẽ. Người dùng vẫn đổi được nơi lưu trong hộp thoại. Để trống thì hộp thoại tự chọn như trước.

Bản web không có mục này: trình duyệt tải file về thư mục Downloads của nó, trang web không chọn được thư mục.

Code: `CadApp::plot_file_name` (`crates/ui-egui/src/lib.rs`), `save_dialog` (`apps/cadcraft/src/main.rs`).
Test: `options::tests::the_pdf_folder_is_checked_kept_and_suggested`, `menus::tests::plot_and_print_open_the_plot_dialog_and_exportpdf_asks_for_a_file`.

## Bổ sung 10/11: máy cấu hình yếu lag ngay khi mở app (desktop 0.10.12)

Máy báo lỗi dùng Ryzen 5 2600, GeForce GT 730 2 GB, bo mạch MSI. Bản desktop trước đây chỉ chạy qua DirectX 12. Card không có driver DX12 sẽ rơi xuống bộ vẽ phần mềm của Windows (WARP): GT 730 đời Fermi, Intel HD trước Haswell, hoặc máy chưa cài driver hãng. Khi giả lập trường hợp này trên máy dev, mỗi khung hình của cửa sổ trống tốn khoảng 170 ms (bình thường 17 ms), và khoảng 1,3 s với bản vẽ 1,4 triệu nét. Kết quả này khớp với hiện tượng "vừa mở app lên là lag".

Đã sửa:
- **Tự chọn đường đồ họa:** trước khi mở cửa sổ, app thử lần lượt DirectX 12, Vulkan, OpenGL và dùng đường đầu tiên chạy được trên card thật. Trên máy dev, cả 3 đường đều vẽ bản vẽ lớn bằng card.
- **Ghi tên card:** log, About và `ui.inspect` ghi card và đường đồ họa đang dùng.
- **Cảnh báo:** nếu chỉ còn bộ vẽ phần mềm, thanh trạng thái nhắc cập nhật driver card đồ họa.
- **Tùy chọn Hardware acceleration:** lời nhắc nói rõ tắt đi thì bản vẽ lớn chậm hơn nhiều; About cũng báo khi đang tắt.
