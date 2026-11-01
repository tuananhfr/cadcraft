# UbotCAD V5.8.1 — kiểm kê G0 và đợt sửa 1

Ngày: 2026-10-30 · Cổng: G0 audit → G3 nhánh triển khai (`wip/v5-8-1-feedback`) · Chưa qua G5 (UAT KTS/KC) và G7 (duyệt phát hành)
Nguồn: `UbotCAD_V5_8_1_Part_01..04.docx` (Command Reliability; Dimstyle/Text/Mtext; Setup/Shortcuts/Workflow; QA/Risk/Release),
`UBOT CAD - Góp ý kiến trúc.docx`, `UBOT CAD - Góp ý kết cấu lần 1.docx`, `UBOT CAD - Góp ý . Lần 2.docx` và ảnh chat
"ESC thoát toàn màn hình".
Mã đối chiếu: nhánh `tuananhfr` @ `236dfe2` (UbotCAD 0.10.0).

Ký hiệu: **Đã sửa** = có trong đợt này · **Có sẵn** = tính năng đã có, người dùng chưa tìm thấy (ghi đường vào) ·
**Một phần** · **Chưa có** = cần hạng mục riêng.

## 1. Kết luận nhanh

- Nhiều lệnh "gõ được nhưng không hiện bảng" là do bộ định tuyến hộp thoại chỉ so khớp chữ gõ, và vài lệnh không có
  hộp thoại: OS chạy dạng JSON nên **tắt bắt điểm** thay vì mở bảng; D/DIMSTYLE báo lỗi "`name` is required"; PU chạy
  dạng hỏi đáp -PURGE; WBLOCK báo lỗi "`path` is required". Đợt này sửa cả bốn.
- "Bấm lệnh không nhận / gõ không ăn": click vào tab ribbon/tab bản vẽ/tab layout giữ focus bàn phím nên dòng lệnh
  không nhận phím đến lần click sau; egui bỏ qua click giữ quá 0,8 s; chỉ mục tìm lệnh dựng lại mỗi khung hình khi gõ.
  Đã sửa cả ba. Chưa đo P50/P95 trên máy Ryzen 5 2600/GT730 (Part 01 yêu cầu đo trước/sau).
- Còn lớn, chưa làm: UCS, block động (tạo), chèn ảnh từ clipboard, nhập layout từ bản vẽ khác, đọc CTB/STB
  nhị phân, sửa MTEXT tại chỗ, Options đủ tab như AutoCAD.

## 2. Bảng góp ý

| # | Góp ý | Trạng thái | Ghi chú / vị trí mã |
|---|---|---|---|
| 1 | OS gõ được nhưng không hiện bảng | Đã sửa | Gõ OS/OSNAP/DDOSNAP mở Drafting Settings; F3 vẫn bật/tắt (`ui-egui/src/lib.rs` `cmdline`) |
| 2 | DIMSTYLE không hiện bảng, Dim sơ sài | Đã sửa (đợt 4) | Dimension Style Manager như AutoCAD: Set Current, New..., Modify..., Override..., Compare..., Delete; trình sửa 7 tab (Lines, Symbols and Arrows, Text, Fit, Primary Units, Alternate Units, Tolerances) với ~65 biến DIM*; Override ghi đè kiểu hiện hành trong một bước undo (`dimstyle.overrides`). Chưa có hình xem trước |
| 3 | PU không hiện bảng | Đã sửa | Hộp thoại Purge + `purge.list`, `types`, `nested` (`cmd/blocks/purge.rs`) |
| 4 | OP bảng sơ sài | Đã sửa (đợt 4) | 9 tab: thêm Files (mẫu QNEW, FONTALT, FONTFALLBACK, Font Mapping), Plot and Publish (PLOTTRANSPARENCYOVERRIDE, Plotter/Plot Style/Page Setup Manager), System (ZOOMFACTOR, ACADLSPASDOC, Drawing Recovery, LISP tin cậy); các biến này được lưu trong profile |
| 5 | Properties: không đổi được linetype (nét đứt), không nạp linetype ngoài | Đã sửa | Menu Linetype liệt kê linetype thư viện chưa nạp (chọn là nạp + áp), "Nạp..." mở Linetype Manager (có Từ tệp...) |
| 6 | Properties: không chỉnh độ dày nét | Có sẵn | Ô Lineweight sửa được; nét chỉ hiện khi bật LWT ở thanh trạng thái (LWDISPLAY mặc định tắt) |
| 7 | Không ẩn/tắt được Properties, Layer, XR | Đã sửa | Chuột phải thanh công cụ/ribbon ▸ Palettes ▸ bỏ tick. Trước đó chỉ có chuột phải trên tab palette ▸ Close. Chưa có nút × trên tab (nằm ở craft-libs) |
| 8 | Chuột phải thanh công cụ để bật/tắt thanh lệnh | Đã sửa | Toolbars ▸ và Palettes ▸ trong menu chuột phải (`toolbars/menu.rs` `show_menus`) |
| 9 | Phải gõ đúng tên lệnh (AutoCAD gõ H, HA, HAT…) | Đã sửa | Enter/Space chạy gợi ý đang sáng; ↑/↓ chọn gợi ý (`cmdline.rs`) |
| 10 | OFFSET: có lúc phải gõ đủ OFFSET | Đã sửa (nguyên nhân khả dĩ) | Alias O luôn có; phím bị mất do tab giữ focus (mục 1) |
| 11 | BL cho Block | Đã sửa | Thêm alias BL |
| 12 | Edit Aliases hiện nhưng không dùng được | Đã sửa (đợt 2) | Bảng có tuỳ chọn "Hiện cả lệnh chưa có lệnh tắt"; ô lệnh gợi ý lệnh từ danh mục và hiện "Chạy: …"; Remove Alias trên alias có sẵn là tắt nó (nguồn "Đã tắt", Reset Aliases bật lại); engine: alias hồ sơ có lệnh rỗng = tắt (`pgp::set_aliases`, `resolve_alias`) |
| 13 | Lịch sử lệnh che ô nhập | Chưa tái hiện | Có test chống chồng lấn; nghi do cửa sổ lịch sử mở rộng + danh sách gợi ý. Cần ảnh/trình tự tái hiện |
| 14 | TEXT: không thấy điểm bắt đầu chữ | Đã sửa | Vẽ con trỏ chữ cao bằng chữ tại điểm dòng đang gõ. Chữ đang gõ vẫn chỉ hiện ở dòng lệnh |
| 15 | Không gõ được tiếng Việt có dấu khi nhập TEXT | Đã sửa (chưa thử tay) | Bật IME của hệ điều hành ở lời nhắc nhập chữ tự do. Cần thử với Telex của Windows và Unikey/EVKey |
| 16 | Phần mềm chậm, không theo kịp thao tác | Một phần | Bỏ dựng lại chỉ mục tìm lệnh mỗi khung hình; chưa đo |
| 17 | Click 1 lần rồi quét chọn không được, phải giữ chuột | Đã sửa | Nhấn rồi nhả trong 8 pt mở khung chọn kiểu click-click (`canvas.rs`) |
| 18 | ESC thoát toàn màn hình | Đã sửa | ESC không bao giờ thoát toàn màn hình. Web: khoá phím Escape (Chrome/Edge); Firefox/Safari vẫn thoát do trình duyệt |
| 19 | WBLOCK không dùng được | Đã sửa | Hỏi tên file, ghi phần chọn hoặc cả bản vẽ, giữ đơn vị, web tải file về |
| 20 | Sửa text trên block (ATTEDIT) không được | Đã sửa (đợt 2) | Nhấp đúp block có thuộc tính, chuột phải ▸ Edit Attributes..., hoặc gõ ATE/EATTEDIT khi đang chọn 1 block: hộp thoại Enhanced Attribute Editor (Tag, Prompt, Value; OK/Apply/Cancel, một bước undo qua ATTEDIT). Chưa có tab Text Options/Properties |
| 21 | Không có lệnh tạo block động | Đã có (đợt 10) | Trong Block Editor (BEDIT): BPARAMETER (PARAM) thêm tham số Linear (khoảng cách, tập giá trị List/Increment), Point, Visibility; BACTION (AC) thêm Stretch (khung kéo giãn) hoặc Move đi theo tham số; BVSTATE/BVHIDE/BVSHOW quản lý trạng thái hiển thị; thanh Block Editor có nút Tham số/Hành động và chọn trạng thái; tham số/hành động vẽ trên canvas. Sau BSAVE, block chèn ra có thuộc tính tuỳ biến trong Properties và grip động; lưu DXF/DWG. Chưa có: Rotate/Flip/Scale/Array/Lookup/Polar/XY khi tạo mới, chuỗi tham số (chain), sửa vị trí tham số bằng grip trong editor; đồ thị chưa được thử mở trong AutoCAD |
| 22 | Edit block in place | Đã sửa | REFEDIT (Tools ▸ Xref and Block In-place Editing, hoặc chuột phải block ▸ Edit Reference In-Place). Trong lúc sửa có thanh trên khung vẽ: tên block, Add/Remove from Working Set (REFSET), Save Changes / Discard Changes (REFCLOSE) |
| 23 | BEDIT xong phần sửa tách khỏi block | Đã sửa (đợt 8) | Tái hiện được ở block động: bản chèn đã kéo grip (block `*U…`) giữ hình cũ sau BEDIT. Lưu block giờ dựng lại mọi bản `*U` từ block mới với giá trị riêng của từng bản; có test |
| 24 | Không DIM được trong BEDIT | Không tái hiện được; có test | DIMLINEAR/DIMALIGNED/QDIM trong BEDIT vào đúng block, giữ sau khi lưu DXF. Nếu vẫn lỗi cần trình tự/file mẫu |
| 25 | XREF chưa có / không tìm thấy | Có sẵn (desktop) · Một phần (web) | Gõ XR hoặc Window ▸ Reference Manager; XA để gắn. Web không gắn xref mới được (không đọc đĩa), chỉ "Chọn file…" cho xref thiếu |
| 26 | UCS chưa có | Đã có (đợt 8, 2D) | Lệnh UCS: World, gốc + trục X, xoay Z, theo đối tượng, Previous, UCS có tên (lưu/gọi/xoá/liệt kê). Toạ độ gõ, Dynamic Input, ortho, polar, lưới, snap, ID, thanh trạng thái theo UCS; `*x,y` là toạ độ WCS. Biểu tượng UCS xoay theo trục; menu UCS ở biểu tượng/viewcube. Lưu UCSORG/UCSXDIR và bảng UCS trong DXF/DWG. Chưa có UCS 3D (X/Y/ZAxis/Face/View) |
| 27 | TRIM không cắt được XLINE | Đã sửa | XLINE → hai tia; RAY → đoạn thẳng từ gốc và/hoặc tia |
| 28 | STRETCH chưa dùng được | Đã sửa (đợt 6) | Chọn trước bằng khung cắt rồi gõ S: kéo giãn theo khung đó (trước đây lệnh xoá chọn); cung giữ độ võng; hatch, spline, polyline 3D, leader, mline, wipeout dời đỉnh trong khung |
| 29 | Hatch không xem trước khi chọn vùng | Đã sửa (đợt 2) | Khi hộp thoại ẩn để chọn vùng, xem trước dùng đúng mẫu/tỉ lệ/góc/gradient của hộp thoại (`Session::hatch_pick_style`) và hiện cả các vùng đã chọn trước. Chưa có nút Preview riêng; hatch rất dày vẫn có thể không vẽ xem trước |
| 30 | FIELD diện tích/toạ độ tự cập nhật | Đã sửa (đợt 6) | FIELD (diện tích, chu vi, chiều dài, toạ độ, X, Y, bán kính, đường kính; hệ số đổi đơn vị, số lẻ, tiền tố/hậu tố) tự cập nhật sau mỗi lệnh, `####` khi đối tượng bị xoá; UPDATEFIELD; lưu trong DXF. Đợt 7: FIELD trên thuộc tính khối (cos cao độ theo chính block, copy vẫn đúng), đọc FIELD AutoCAD (thuộc tính đối tượng, công thức AcExpr) thành trường sống — 128 FIELD của 7 bản vẽ thật khớp giá trị AutoCAD |
| 31 | Sửa chữ trực tiếp trên bản vẽ | Đã sửa (đợt 2) | Nhấp đúp/TEXTEDIT trên MTEXT mở ô soạn tại chỗ với nội dung và định dạng cũ; trên TEXT/ATTDEF mở ô sửa một dòng ngay tại chữ (Enter lưu, Esc thoát). Xoay chữ bị bỏ qua khi sửa |
| 32 | Chọn font cho text | Có sẵn | Format ▸ Text Style (ST) và Tools ▸ Fonts... |
| 33 | Mview: không chỉnh tỉ lệ khung | Đã sửa | Properties của khung nhìn: Standard scale, Custom scale, Display locked. Thanh trạng thái vẫn có danh sách tỉ lệ khi chọn 1 khung |
| 34 | Khó tạo khung MV trong layout | Có sẵn | MV trong tab layout (Fit, Polygonal, Object, 2/3/4); MV không chạy ở Model |
| 35 | Import layout từ bản vẽ khác | Đã sửa | Insert ▸ Layout ▸ Layout from Template..., chuột phải tab ▸ From Template... hoặc LAYOUT T: chọn file DWT/DWG/DXF, chép mọi layout (viewport, khung tên, page setup) kèm block/lớp/kiểu đang dùng; trùng tên thì thành "X (2)"; một bước undo (`layout.import`) |
| 36 | Chọn toàn bộ layout, in tự động, ghép trang | Có sẵn (khó tìm) | File ▸ Quick Plot… (UBP) ▸ Layout ▸ `*` ra một PDF ghép. PUBLISH ra từng file riêng |
| 37 | Bảng in sơ sài: cửa sổ in theo khổ giấy | Đã sửa (đợt 4) | Model có Extents/Display/Limits/Window; Layout có Layout/Extents/Window (nhập toạ độ hoặc "Window <" chọn trên tờ giấy), Fit to paper hoặc 1:1; PDF, PNG (xem trước), SVG. UBPLOT Window/Block tự chọn khổ giấy |
| 38 | Khổ giấy tuỳ chỉnh | Đã sửa | Khổ "Tùy chỉnh" + Rộng/Cao (mm) khi không chọn máy in |
| 39 | Chỉnh nét in (plot style) theo ý | Đã sửa | Nút "Plot Styles..." mở Plot Style Manager (màu → nét, kiểu nét, độ đậm). Nút Import... đọc file .ctb/.stb của AutoCAD (màu, kiểu nét, độ đậm, đầu/nối nét, tô) hoặc JSON của ta |
| 40 | Copy hình ảnh từ ngoài vào | Đã có (đợt 9) | Web: Ctrl+V ảnh chụp/ảnh đã copy, kéo thả hoặc Insert ▸ Ảnh raster (IAT) chọn file PNG/JPEG → chỉ định điểm chèn và chiều rộng. Ảnh nhúng trong bản vẽ, hiện điểm ảnh trên canvas, in PDF, lưu DXF/DWG (AutoCAD tìm file ảnh cùng tên cạnh bản vẽ). Ảnh ở model hiện và in qua viewport chữ nhật của layout. Chưa có: dán ảnh từ clipboard ở bản desktop, viewport đa giác, cắt ảnh (IMAGECLIP) |
| 41 | Một số nét từ bản vẽ ngoài không hiện | Đã sửa (đợt 5) | Khảo sát 82 bản vẽ khách: nét thiếu là REGION, ARC_DIMENSION/LARGE_RADIAL_DIMENSION, OLE2FRAME, 3DSOLID. Nay vẽ: proxy graphics của đối tượng lạ; cạnh ACIS (SAT ≤2010, SAB 2013+) của REGION/3DSOLID/BODY nhìn từ trên; block `*D` của kích thước cung/bán kính gấp (dời theo mã 12, lưu không mất block); OLE vẽ khung. Không chọn được (lệnh không sửa được). 3DSOLID không có dữ liệu ACIS vẫn được báo khi mở |

## 3. Đối chiếu Part 01–04

- **Part 01 Command Registry / state machine:** đã có `CommandSpec` dùng chung cho CLI, toolbar, phím tắt, LISP, MCP;
  chưa có invocation UUID/trace RECEIVED→…→COMMITTED như spec. Chưa làm trong đợt này.
- **Part 01 đo hiệu năng:** chưa có số đo P50/P95/P99 trên máy đối chứng.
- **Part 02 TEXT/MTEXT/FIELD:** IME và con trỏ chữ đã sửa; FIELD và sửa tại chỗ còn mở (mục 30–31).
- **Part 03 alias:** L, PL, C, M, CO, RO, SC, TR, EX, O, LA, PR, D, OS, PU, OP, XR đều có; thêm MO, BL. Cảnh báo trùng
  alias và bảng alias theo profile còn mở (mục 12).
- **Part 04 gates:** đợt này dừng ở G3–G4 (nhánh + CI). G5 UAT KTS/KC và G7 duyệt phát hành do người phụ trách.

## 4. Kiểm thử

- Test mới: `ui-egui/tests/dialog_dispatch.rs` (OS, MO, LTYPE, D, PU, -PURGE, BL),
  `ui-egui/tests/focus_fullscreen.rs` và `fullscreen/escape.rs` (ESC không thoát toàn màn hình),
  `engine/src/cmd/modify2_tests.rs` (TRIM XLINE/RAY, `purge.list`, purge lồng nhau).
- Máy build Windows dùng toolchain GNU không có `as` cho `dlltool`, nên test chỉ chạy trên CI `wip/**` (Linux).
  `cargo check`, `clippy -D warnings` và `cargo check --target wasm32` đã chạy cục bộ.
- Chưa thử tay: IME tiếng Việt, khoá phím Escape trên web, thời gian click, chọn cửa sổ click-click.
