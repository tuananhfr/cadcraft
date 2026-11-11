# UBOT CAD góp ý 11/11/2026: các mục tô xanh (chưa xong)

Nguồn: `UBOT CAD - Góp ý_20261111.1.docx` và `Ubot cad -Góp ý -Minh_20261111.1.docx`. Mục tô vàng "đã chỉnh sửa / ok đã sửa" là đã xong ở các bản trước. Đợt này chỉ xử lý các mục **tô xanh**. Nhánh `ubotcad/gy-20261109`, nền 0.10.17 (5c616165).

| # | Góp ý (tô xanh) | Trạng thái | Ghi chú |
|---|---|---|---|
| 1 | Giao diện: Layers, Properties tắt hẳn để rộng khung vẽ, gọi lại bằng LA / Ctrl+1 | Xong | Xem mục 1 |
| 2 | Tool Sets tắt hẳn, ribbon ở trên như AutoCAD, có nút thu gọn | Xong (đã có), hướng dẫn | Ctrl+3 bật/tắt Tool Sets; ribbon = workspace AutoCAD Familiar |
| 3 | Thêm nhiều nét in (.ctb/.stb) cùng lúc | Xong | Import... chọn nhiều tệp |
| 4 | XREF: DWF, DGN, PDF, Point Cloud chưa dùng được | Chưa làm | Cần đợt riêng, xem mục 4 |
| 5 | Mất thuộc tính của table | Xong | Chữ trong ô xuống dòng theo bề rộng ô; ô công thức hiện đủ số (đợt 2) |
| 6 | Lệnh ST: tìm nhanh font, New sao chép style đang chọn, Delete, bảng phụ dấu "+" quá rộng | Xong | Xem mục 6 |
| 7 | UCSICON | Đã có từ 0.10.15 | Người test đang dùng bản cũ hơn |
| 8 | Hatch: chọn vùng xong chưa thấy ngay, phải kết thúc lệnh | Xong | Hatch hiện dưới hộp thoại |
| 9 | Hatch: tỉ lệ phải nhập lại mỗi lần | Xong | Lưu HPNAME/HPSCALE/HPANG |
| 10 | Properties: chưa chỉnh được độ dày nét | Xong | Xem mục 10 |
| 11 | Không copy được hình ảnh từ ngoài vào | Xong (desktop) | Web đã có từ đợt 9 |
| 12 | Import bản vẽ có nét không hiển thị | Chưa tái hiện | Cần file `nHAP.dwg` |
| 13 | Import bản vẽ bị đổi phông chữ | Xong một phần | Thay phông theo dáng (hẹp, có chân) |
| 14 | Bảng linetype cần thể hiện hình dạng nét | Xong | Mẫu nét trong menu Linetype |

## 1. Layers và Properties tắt hẳn

- Window ▸ Layers Palette (`ui.panel.layers`) giờ bật/tắt như Window ▸ Properties (Ctrl+1). Nếu bảng đang ở dải auto-hide bên mép, lệnh này đóng luôn dải đó. Gõ LA để mở lại Layers.
- Khi rê chuột mở một bảng auto-hide, cạnh nút "Pin panel" có thêm nút **Close**. Nút này đóng hẳn bảng và thẻ dọc ở mép màn hình. Bản 0.10.15 chỉ có Close trong menu chuột phải của thẻ, người dùng khó tìm.
- Thanh trạng thái báo "Đã ẩn bảng Layers; bấm … để hiện lại".

Code: `menus.rs`, `autohide.rs` (`overlay`).

## 2. Tool Sets và ribbon

- **Ctrl+3** bật/tắt Tool Sets (bản desktop; trình duyệt giữ phím này).
- Ribbon ở trên như AutoCAD là workspace **AutoCAD Familiar**. Chọn ở thanh trạng thái ▸ biểu tượng Workspace ▸ AutoCAD Familiar. Cuối hàng tab của ribbon có nút thu gọn (có từ 0.10.15): bấm để chỉ còn hàng tab, bấm lại để hiện đủ.
- Workspace mặc định (Simple) giữ nguyên, để không đổi giao diện của người đang dùng.

## 3. Thêm nhiều nét in cùng lúc

Plot Style Manager ▸ **Import...**: trong hộp chọn file, giữ Shift hoặc Ctrl để chọn nhiều tệp `.ctb`/`.stb`. Các tệp được nạp lần lượt. Tệp lỗi không làm dừng các tệp còn lại. Nếu chọn nhiều tệp, thanh trạng thái báo "Đã nạp N/M bảng kiểu in". Bản web cũng chọn được nhiều tệp.

Code: `Services::pick_open_many` / `open_files` (`lib.rs`), `apps/cadcraft/src/main.rs`, `plotstyles.rs`, `apps/cadcraft-web/src/upload.rs`.

## 4. XREF DWF / DGN / PDF / Point Cloud (chưa làm)

UbotCAD chưa đọc được các định dạng này. Phần việc cần làm:

- **PDF**: viết bộ đọc PDF (bảng xref, luồng nén, luồng đối tượng) và trình thông dịch nội dung trang (đường, cung Bézier, chữ). Sau đó hiển thị như underlay và lưu kèm DWG.
- **DWF**: định dạng của Autodesk. Có tài liệu công khai một phần (DWF 6 là gói ZIP chứa W2D/XML).
- **DGN V8 và Point Cloud (RCP/RCS)**: định dạng đóng, không có đặc tả công khai. Không làm được theo quy tắc clean-room.

Đề xuất: làm **Attach PDF** trước, thành một đợt riêng. Các mục còn lại vẫn để mờ trong menu Attach File.

## 5. Table

Trong ảnh chụp, chữ ở hàng tiêu đề ("CHIỀU DÀI (MM)", "KHỐI LƯỢNG ĐƠN VỊ (KG/M)", "SỐ LƯỢNG") đè lên nhau. Nguyên nhân là chữ trong ô được dàn như MTEXT không giới hạn bề rộng. AutoCAD thì cho chữ xuống dòng trong phạm vi ô.

Đã sửa: chữ trong ô (kể cả ô gộp) xuống dòng theo bề rộng ô trừ lề hai bên. Khi lưu DXF/DWG, MTEXT trong block của bảng cũng ghi bề rộng này.

Chưa kiểm tra trên đúng bản vẽ `LPC.ST.NhaOGiaDinh_Ms.Quyen.20261109.dwg` (máy này không có file). Nếu sau bản này vẫn còn ô bị mất chữ, cần file đó để đối chiếu.

Code: `crates/render/src/table.rs` (`TableText::width`), `crates/io/src/dxf_write.rs`. Test: `engine tests/table_styles.rs`.

## 6. Lệnh ST (Text Style)

- **Vị trí 1, tìm nhanh font**: mở danh sách font là gõ được ngay, con trỏ đã nằm sẵn trong ô tìm. Gõ "A" thì các font bắt đầu bằng A đứng đầu, sau đó đến các font có chữ A ở giữa tên.
- **Vị trí 2, New**: style mới sao chép toàn bộ thuộc tính của style đang chọn (font, big font, chiều cao, width factor, góc nghiêng, các cờ). Lệnh `style` có thêm tham số `copyFrom`. Table Style và Multileader Style cũng sao chép các trường hiển thị trong hộp thoại.
- **Vị trí 3, Delete**: thêm nút Delete. Như AutoCAD, không xóa được Standard, style hiện hành, và style đang được dùng (chữ, dim, multileader, table). Lý do không xóa được hiện ngay trong hộp thoại.
- **Vị trí 4**: dấu "+" mở hộp Fonts để thêm tệp font (ví dụ `chhbg.shx` còn thiếu). Cột "Used by" trước đây liệt kê mọi style nên hộp quá rộng và không co lại được. Nay cột chỉ hiện 3 tên đầu và "+N", rê chuột vào thì thấy đủ.

Code: `managers.rs` (`style_manager`, `font_matches`, `new_style_params`), `engine/src/cmd/props.rs` (`copyFrom`), `fontmgr.rs` (`short_list`). Test: `engine tests/text_style_copy.rs`, `managers::style_manager_tests`, `fontmgr::tests::a_long_used_by_list_is_cut_to_three_names`.

## 7. UCSICON

Đã có từ 0.10.15 (gõ UCSICON ▸ ON/OFF/Noorigin/ORigin). Ảnh góp ý chụp trên bản cũ hơn. Bản này cần được ký và phát hành để người test nhận được.

## 8–9. Hatch

- Sau khi bấm "Add: Pick points" hoặc "Select objects" và Enter, hộp thoại quay lại, và hatch theo mẫu, tỉ lệ, góc đang chọn hiện ngay trên bản vẽ dưới hộp thoại. Đổi mẫu hoặc tỉ lệ thì hình xem trước đổi theo. Bấm OK mới tạo đối tượng. Cancel thì không có gì thay đổi.
- Bấm OK thì mẫu, tỉ lệ và góc được lưu vào HPNAME/HPSCALE/HPANG (cùng HPASSOC, HPSEPARATE), nên lần Hatch sau mở ra với đúng các giá trị đó. Trước đây chỉ khi trả lời theo dòng lệnh mới lưu. Lệnh `hatch`/`gradient` có thêm tham số `remember`.

Code: `engine/src/cmd/hatch.rs`, `hatch/pick.rs` (`dialog_preview`), `ui-egui/src/hatchdlg.rs` (`preview`), `canvas.rs`. Test: `engine tests/hatch_dialog_helpers.rs` (2 test mới), `hatchdlg::tests::the_picks_show_filled_under_the_dialog_and_ok_keeps_the_scale`.

## 10. Độ dày nét trong Properties

Danh sách Lineweight đã có từ trước nhưng không thấy tác dụng. Nguyên nhân là "Show/Hide Lineweight" (LWDISPLAY) mặc định tắt, giống AutoCAD. Đã sửa:

- Danh sách Lineweight vẽ mẫu đường dày tương ứng cạnh mỗi giá trị.
- Khi chọn một độ dày mà LWDISPLAY đang tắt, UbotCAD tự bật hiển thị và báo trên thanh trạng thái. Tắt lại bằng nút Show/Hide Lineweight ở thanh trạng thái.

## 11. Dán hình ảnh từ bên ngoài (desktop)

Chụp màn hình hoặc copy ảnh từ trình duyệt hay Word, rồi bấm Ctrl+V trong UbotCAD: lệnh IMAGEATTACH chạy với ảnh đó, như AutoCAD. Người dùng chỉ điểm chèn và tỉ lệ. Ảnh được lưu kèm bản vẽ dưới dạng PNG. Nếu clipboard có chữ (kể cả đối tượng UbotCAD vừa copy), Ctrl+V dán như cũ. Khi con trỏ đang ở ô nhập chữ, Ctrl+V không dán ảnh.

Code: `apps/cadcraft/src/paste_image.rs` (arboard đọc ảnh, `image` mã hóa PNG). Phần sửa egui-winit trước đây đã cho phím Ctrl+V đi qua khi clipboard không có chữ.

## 12. Nét không hiển thị sau khi import (chưa tái hiện)

Ảnh `nHAP.dwg` cho thấy chỉ còn vài đoạn nét. Cần file này (và nếu được, ảnh của cùng chỗ đó trong AutoCAD) để tìm nguyên nhân. Có thể do linetype tỉ lệ rất lớn, nét thuộc proxy hoặc đối tượng chưa hỗ trợ, hoặc layer bị đóng băng trong viewport.

## 13. Bị đổi phông chữ sau khi import

Trong ảnh, bản vẽ thiếu VHARIALN.TTF và .VnArial NarrowH (phông chữ hẹp). UbotCAD thay bằng Arial, rộng hơn khoảng 20%, nên tiêu đề "CT3_LIÊN KẾT DẦM DC-2,3 VÀ CỘT" bị xuống dòng. Đã sửa:

- Phông TrueType bị thiếu được thay bằng phông cùng dáng có trên máy. Phông hẹp (tên có "narrow", `arialn`, `vharialn`…) thay bằng Arial Narrow hoặc Liberation Sans Narrow. Phông có chân (tên có "time": `.VnTime`, `VNTIMEH`…) thay bằng Times New Roman hoặc Liberation Serif. Các phông khác vẫn thay bằng Arial.
- Arial Narrow có sẵn khi máy cài Microsoft Office. Nếu máy không có, vẫn dùng Arial, và cách chắc chắn nhất là thêm đúng tệp phông qua Tools ▸ Fonts ▸ Add font file/folder (bộ font LPC).

Code: `crates/fonts/src/substitution.rs` (`look`, `latin_outline`). Test: `missing_fonts_are_matched_by_look`.

## 14. Hình dạng nét trong bảng Linetype

Menu Linetype trong Properties (khi có đối tượng chọn và khi không chọn gì) vẽ mẫu nét (gạch, chấm, khoảng hở) bên trái tên linetype, như AutoCAD. Danh sách dài thì cuộn được.

Code: `palettes.rs` (`linetype_item`, `lineweight_item`).

## Còn lại từ tài liệu (không tô xanh nhưng chưa ghi "đã sửa")

- LISP: "đã load được lisp nhưng không sử dụng được". VLX/FAS/.NET/DVB vẫn chưa chạy được (xem góp ý 10/11).
- In PDF trên web, chọn vài bản vẽ để in: có từ 0.10.13 (chọn nhiều tab layout ▸ In các bố cục đã chọn) trên cả web lẫn desktop, khi bản web được build lại.

## Đợt 2 (11/11 chiều): bộ tệp "Tài liệu mới check lỗi ubotcad"

LPC gửi `LPC.ST.NhaOGiaDinh_Ms.Quyen.20261109.dwg`, `Khung ten A3.dwg`, `0LPC.VLX` và 3 tệp nén (template thay hộp UBOT,
LISP thống kê khối lượng, `20190321.NETforLPC`). So mã băm: phần LISP, VBA và .NET **giống hệt** bộ đã gửi ở đợt 0.10.8
(`docs/lpc-tools.md`). Chỉ hai bản vẽ là mới.

### Table mất chữ (mục 5): đã sửa hẳn

Bản vẽ là DWG R2007 (AC1021). "BẢNG THỐNG KÊ KHUNG THÉP" có 8 hàng × 12 cột, trong đó 21 ô là công thức (STT `=A3+1`,
khối lượng đơn vị `\AcExpr (3.1415*(D3*D3-(D3-2*F3)*(D3-2*F3))/4*0.00785)`, tổng số `=J3*10`, khối lượng `=I3*H3/1000*K3`).
Giá trị hiển thị của các ô này nằm trong đối tượng FIELD mà ô trỏ tới, không nằm trong ô.

UbotCAD đã đọc được ô trỏ tới FIELD (mã DXF 344). Lỗi nằm ở thư viện đọc DWG (acadrust, vendored). Với table dạng trước
R2010, handle của ô chữ chính là FIELD, nhưng thư viện chỉ giữ nó làm `value_handle`. Vì vậy DXF trung gian không có 344,
và cả cột STT (từ hàng 2), khối lượng đơn vị, tổng số và khối lượng đều trống. Cùng lỗi theo chiều ghi: ô có FIELD đọc từ
DXF ghi ra DWG mất liên kết.

Sau khi sửa, cả 21 ô hiện đúng số như AutoCAD: 1–6; 4.834 / 0.222 / 1.813 / 3.729 / 1; 10; 48.34 / 2.22 / 18.13 / 7.85 /
37.29 / 10.00. Tiêu đề cột xuống dòng gọn trong ô (sửa ở đợt 1). Các ô trống còn lại (chiều dài và khối lượng đơn vị của
thép bản, các ô của thép hình) cũng trống trong dữ liệu gốc.

Code: `third_party/acadrust/src/io/dwg/dwg_stream_readers/object_reader/entities.rs` (`read_table_cell_data`),
`.../dwg_stream_writers/object_writer/entities.rs` (`write_table_cell_data`), ghi trong `third_party/acadrust/UBOTCAD-CHANGES.md`.
Test: `crates/dwg/tests/table_field_cells.rs` (qua DWG R2007 và R2004; bỏ bản sửa thì test hỏng).

### Khung tên A3 (XREF)

Bản vẽ của chị Quyên gắn `Khung ten A3.dwg` làm XREF theo đường dẫn trên máy người vẽ
(`E:\01 CONG TRINH\...\Khung ten A3.dwg`). Đặt `Khung ten A3.dwg` cùng thư mục với bản vẽ thì UbotCAD tìm theo tên tệp
như AutoCAD. Đã thử: trạng thái Loaded, 150 đối tượng. Khung tên hiển thị đủ chữ tiếng Việt, logo LPC và các ô. Bản web
không đọc được thư mục trên máy, nên phải tải khung tên lên bằng XREF ▸ Attach hoặc Path.

### LISP (mục "đã load được nhưng không sử dụng được")

Ảnh trong tài liệu 1 cho thấy ba bộ người test đã thử:

| Bộ | Kết quả kiểm trên 0.10.19 |
|---|---|
| Anh Hòa: `TUB.lsp` (thay hộp UBOT) | **Dùng được.** APPLOAD `TUB.lsp`, duyệt tệp (UbotCAD hỏi một lần cho mỗi tệp LISP mới), gõ `TUB23`, chọn đối tượng: trên `TEMPLATE THAY UBOT.dwg` và trên bản vẽ chị Quyên, hộp UB-2 thành UB-3, báo số đối tượng bỏ qua. `TKTHEP` đã kiểm ở đợt 0.10.8. |
| LPC: `0LPC.VLX` | Không chạy được. VLX là AutoLISP đã biên dịch và mã hóa; UbotCAD không giải mã (quy tắc clean-room). Từ 0.10.15, hộp APPLOAD liệt kê cả VLX/FAS/DVB/DLL và báo lý do khi chọn. Ảnh góp ý vẫn là bộ lọc cũ chỉ có `*.lsp`, tức bản trước 0.10.15. |
| Anh Văn: StructuralApps `.NET` (VD, TK, SHT, VC, TD, PRS) | Không chạy được: thư viện .NET viết cho AutoCAD. NETLOAD báo lý do. Phải viết lại từng chức năng (ước lượng ở `docs/lpc-tools.md`). |

Thư mục `2.BO LISP KHO BAU CUA MINH` trong ảnh còn khoảng 30 tệp `.lsp` (`@XOAY TRUC`, `3b_2b_1b`, `CUTDIM`,
`danh-so-thu-tu-DSTT`, `DOI DIEM CHEN BLOCK - DBL`…). Các tệp này **chưa được gửi**. Tệp `.lsp` dạng mã nguồn chạy trực
tiếp được nếu chỉ dùng hàm AutoLISP thường; cần các tệp này để kiểm từng tệp.

## Đợt 3 (11/11 tối): nét có ký hiệu bị mất hình

Góp ý: đường ranh giới đỏ có vòng tròn và các nét kiểu FENCELINE chỉ hiện đường và khoảng trống, mất ký hiệu. Đã đối
chiếu với AutoCAD 2025: vẽ cùng một bản (`FENCELINE1`, `FENCELINE2`, `TRACKS`, `BATTING`, `ZIGZAG`, `GAS_LINE`, `HOT_WATER_SUPPLY`,
`DASHDOT`), in PDF bằng AutoCAD và đo nét vẽ trong PDF.

Có hai nguyên nhân:

1. **Thiếu tệp `ltypeshp.shx`.** Ký hiệu của các nét chuẩn (thanh ray, răng cưa, hộp, vòng tròn, bông cách nhiệt) nằm
   trong `ltypeshp.shx`. Đây là tệp của Autodesk nên UbotCAD không được kèm theo. Trước đây, khi máy chưa có tệp này
   (chưa thêm qua Tools ▸ Fonts), các ký hiệu không vẽ gì. Nay UbotCAD tự vẽ 5 hình chuẩn bằng nét của mình (số 130–134).
   Kích thước đo từ bản in AutoCAD:

   | Hình | Nét dùng | Đo từ AutoCAD |
   |---|---|---|
   | 130 thanh ray | TRACKS | vạch dọc ±0,25, cách 0,3 |
   | 131 răng cưa | ZIGZAG | răng cao 0,2 trên/dưới, chu kỳ 0,8 |
   | 132 hộp | FENCELINE2 | vuông 0,2 nằm giữa đường |
   | 133 vòng tròn | FENCELINE1 | tròn đường kính 0,2 |
   | 134 bông cách nhiệt | BATTING | vòng rộng 0,4, cao 0,4, chân cách 0,2 |

   Nếu máy đã thêm `ltypeshp.shx` thì UbotCAD vẫn dùng hình trong tệp đó. Ký hiệu từ tệp SHX khác (không phải
   `ltypeshp`) vẫn cần thêm tệp đó.
2. **Góc xoay của ký hiệu đọc sai đơn vị.** Mã nhóm `50` của phần tử nét trong DXF ghi theo **độ** (AutoCAD và cầu DWG
   đều ghi như vậy), nhưng UbotCAD đọc là radian. Ví dụ răng dưới của ZIGZAG ghi `r=180` thì bị xoay 180 radian. Nay
   UbotCAD đọc và ghi theo độ. Lỗi này cũng làm sai góc khi lưu lại DWG.

Kết quả: render lại bản thử bằng UbotCAD thì 8 nét trùng hình với bản in AutoCAD. Còn khác một chỗ: AutoCAD dịch pha mẫu
nét trên LINE, ví dụ vòng tròn đầu của FENCELINE1 lùi vào sâu hơn, và hai đầu ZIGZAG/BATTING có đoạn thẳng ngắn. Chỗ này
là cách rải mẫu chung cho mọi nét, sẽ xử lý riêng nếu cần.

Code: `crates/render/src/linetype_text.rs` (`standard_shape`), `crates/io/src/dxf_read.rs` (`ltype_pattern`),
`crates/io/src/dxf_write.rs`. Test: `render linetype_text::tests::standard_shapes_are_drawn_without_ltypeshp`,
`io tests/tables_objects_roundtrip.rs::linetype_element_rotation_is_degrees_in_dxf`.

Để kiểm tiếp đúng bản vẽ đường ranh giới đỏ của người góp ý, cần tệp DWG đó.
