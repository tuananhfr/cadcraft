# UbotCAD — Góp ý kiến trúc lần 2: đối chiếu và sửa

Nguồn: `UBOT CAD - Góp ý kiến trúc lần 2.docx` (03/11/2026, 11 mục) và bảng chẩn đoán canvas
(8 hiện tượng). Tệp `UBOT CAD - Góp ý . Lần 2.docx` trùng byte với bản đã đối chiếu ở
[ubotcad-v5-8-1-g0-audit.md](ubotcad-v5-8-1-g0-audit.md) (41 mục, đợt 1–10), không lặp lại ở đây.

Gốc: `gitlab/main` c61e802 (bản web đang chạy ở UbotBuild build từ bc7d442, nằm trong nhánh này).

## 11 mục góp ý

| # | Góp ý | Kết quả đối chiếu | Đã sửa |
|---|---|---|---|
| 1 | Bản cài yêu cầu đăng nhập, không thấy nút SIGN IN | Ảnh chụp là thông báo cũ "Sign in to PI ID to use the Pro edition" của bản ≤ 0.10.5. Bản 0.10.6 (52e4236) có nút **Sign in** trên thanh công cụ và đăng nhập qua ubotbuild.com | Không cần sửa — cài lại 0.10.6 |
| 2 | Bảng Properties khi ẩn vẫn chiếm diện tích | Thật. Ngăn xếp panel (craft-ui `Node::Stack`) khi mọi panel bị thu gọn vẫn giữ cột ≥ 220 px | `docking.rs`: cột có mọi panel thu gọn chuyển sang dải ẩn tự động 28 px ở mép (rê chuột để xem, Pin để ghim lại), bản vẽ lấy lại chiều rộng |
| 3 | Thanh công cụ không gọn như CAD (Layers chiếm 3–4 dòng) | Thật. Panel Layers không thu về 1 dòng; thanh công cụ chỉ có nút, không có danh sách thả xuống | Thanh công cụ mới **Layers** (danh sách layer hiện hành + 9 nút) và **Styles** (Text/Dim/Table/Multileader style), mỗi thanh 1 dòng; bật sẵn trong workspace UbotBuild, các workspace khác bật ở Window ▸ Toolbars |
| 4 | Cửa sổ Layout chưa cho tùy chỉnh tỷ lệ MVIEW | Một phần: danh sách cố định; bản vẽ AutoCAD có `MEASUREMENT=0` nhưng layout mm bị coi là inch nên thấy danh sách feet-inch | Danh sách tỷ lệ đọc đơn vị giấy của layout; thêm 1:25, 1:75, 1:150, 1:250, 1:2000, 1:5000; ô **Tùy chỉnh** nhập 1:75, 2:1… ngay trong danh sách ở thanh trạng thái (Properties đã có "Custom scale") |
| 5 | Kéo khung MVIEW về khung tên thì tỷ lệ bị đổi | Thật. Grip góc viewport đổi `height` mà giữ `view_height` → tỷ lệ = height/view_height đổi (ra "1.888:1") | `grips.rs`: kéo grip giữ tỷ lệ và giữ hình trên giấy đứng yên (như AutoCAD); có test |
| 6 | Thanh Dim cần hiện kiểu kích thước đang dùng (A-2.5-DIM100) | Thật. Chỉ Properties (không chọn gì) có ô Dimension style | Danh sách Dim style ở cuối thanh Dimension và trên thanh Styles; hiện "+ overrides" khi có ghi đè |
| 7 | Xem trước bản in không zoom được | Thật. Ảnh 1600 px, khung cố định 760×540 | Cửa sổ co giãn (80% màn hình), lăn chuột zoom quanh con trỏ, kéo để di chuyển, nhấp đúp/Vừa khung, 100%; ảnh 3200 px để kiểm nét |
| 8 | Bảng nét in: hiện màu cho từng Color_N, chọn tất cả để in đen 1 lần | Thật. Tên kiểu chỉ là chữ, sửa từng dòng | Ô màu ACI cạnh Color_N; cột chọn + "Chọn tất cả"; hàng áp cho các kiểu đã chọn: Đen / Màu đối tượng / màu bất kỳ / nét in — 1 bước undo (`stylesmanager set {styles:{names, …}}`) |
| 9 | Font chữ mặc định là nét mảnh, chưa thêm được font | Một phần: thêm font đã có (Tools ▸ Fonts…) nhưng hộp thoại Text Style không có ô chọn Font | Ô **Font** trong Text Style (font nét, SHX đã thêm, TTF đã thêm/cài sẵn, có lọc) + nút "+" mở trình quản lý Font. Trên web chỉ có font người dùng thêm (trình duyệt không cho đọc font máy) |
| 10 | Bản web: Save tải xuống mỗi lần, bấm nhiều thì sinh nhiều file | Thật. Mỗi lần lưu là một lần tải xuống | Chrome/Edge/app cài: lần Save đầu mở hộp thoại chọn nơi lưu, các lần sau ghi đè đúng tệp đó; Save As luôn hỏi lại; hủy thì bản vẽ vẫn là "chưa lưu". Firefox/Safari giữ cách tải xuống |
| 11 | Dùng ~1 giờ bị đen màn hình, phải mở lại; cần Block động, Field, Xref | Ảnh là bản web cài như app (Chrome "Page Unresponsive" khi MOVE block). Block động/FIELD/XREF đã có từ đợt 6–10 | Xem mục hiệu năng bên dưới |

## Bảng chẩn đoán canvas

| Hiện tượng | Trong code | Xử lý |
|---|---|---|
| Canvas nháy trắng/đen | Không xoá buffer trước khi có frame mới (GPU giữ mesh cũ tới khi mesh mới sẵn sàng). Còn 3 nhánh `return` sớm (nhấp tile, nhấp đúp MSPACE/PSPACE, nhấp đúp sửa chữ) bỏ qua vẽ 1 frame | Chưa sửa — cần frame capture để xác nhận |
| Chuyển Layout bị giật | Có: `layout.set` tăng revision → dựng lại toàn bộ display list + mesh đồng bộ; chỉ 1 ô cache, layout dựng đơn luồng (web luôn đơn luồng) | Việc tiếp: cache list theo không gian, không tăng revision khi chỉ đổi tab |
| Di chuột bị khựng | Có chỉ mục R-tree; OSNAP chạy mỗi frame; trong block không có chỉ mục (duyệt tối đa 20 000 phần tử); khung bao block con tính lại mỗi lần | Việc tiếp: cache khung bao block theo revision |
| Zoom mất nét tạm thời | Theo thiết kế: tessellate theo dải zoom 2×, dựng lại nền; trên web đồng bộ. Khi zoom sâu, gốc toạ độ đổi theo từng nấc → dựng lại mesh mỗi nấc | Đã sửa phần zoom sâu: bước gốc là luỹ thừa 2, giữ nguyên trong một dải 2× (`gpu.rs`, có test) |
| Mở nhiều Block chậm | Có: hình block tessellate lại cho từng INSERT, không instancing | Việc tiếp (thay đổi kiến trúc render) |
| Layer On/Off giật | Có: đổi layer → revision → dựng lại toàn bộ list, mesh và R-tree | Việc tiếp: lọc layer ở bước vẽ thay vì dựng lại |
| Sau một giờ bị treo | Không thấy rò rỉ không giới hạn (cache đều có trần). Trên web: autosave ghi DXF đồng bộ mỗi 10 phút; mọi lần dựng lại đều đồng bộ; MOVE block lớn tessellate cả hatch trong block không giới hạn khung nhìn | Việc tiếp: autosave web chia nhỏ/nền; giới hạn khung khi xem trước kéo |
| GPU context loss | Bắt được lỗi thiết bị (autosave + thông báo) nhưng không khôi phục; web không xử lý `webglcontextlost` | Việc tiếp: khôi phục renderer hoặc mời tải lại sau khi autosave |

## Kiểm thử

- Engine: `grips_tests::viewport_corner_grip_keeps_the_scale_and_the_model_on_paper`,
  `plot_styles::stylesmanager_sets_many_styles_in_one_step`.
- UI: `gpu::tests::origin_follows_deep_zoom` (thêm điều kiện giữ gốc trong dải 2×), các test i18n
  (vi/uk) cho chuỗi mới.
