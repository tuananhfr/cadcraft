# UbotCAD V6.5 — đối chiếu G0 và đợt sửa 04–05/11/2026

Nguồn: `Downloads\Ubotcad 1104 - trung` — bộ `UbotCAD_V6_5_4_Tap.zip` (01 Workspace & Dock, 02 Command &
Interaction, 03 Hiệu năng & Thị giác, 04 QA/Phân công/Rủi ro; 27 hạng mục) và `check-ubotcad.docx`
(12 góp ý dùng thử của đội kết cấu, có ảnh). V6.5 bổ sung, không thay V6.0–V6.4.

Gốc: `gitlab/main` ecf8445 (0.10.7). Bản web đang chạy ở UbotBuild trước đợt này build từ a56efee
(V6.3), nên những gì có ở 0.10.7 (hộp chọn tệp APPLOAD, ẩn/hiện bảng Ctrl+1 / Ctrl+Shift+H, thanh kéo
Layers…) người dùng web chưa thấy. Đợt này build lại web từ nhánh có cả 0.10.7.

Trạng thái theo quy trình V6.3 (GOV-02): `AUDITED` · `IMPLEMENTED` · `TESTED` (có mã và test tự động)
· `PARTIAL` (làm được một phần, ghi rõ phần thiếu) · `BLOCKED` (chờ dữ liệu, tệp hoặc quyết định bên
ngoài) · `OPEN` (chưa làm). Không mục nào ghi DONE: chưa có UAT của KTS/KS và phê duyệt release (G4–G5).
Các con số hiệu năng chưa đo trong đợt này ghi **PENDING**, không suy đoán.

## Góp ý thực tế (check-ubotcad) — nguyên nhân và xử lý

| # | Góp ý | Nguyên nhân tìm được | Xử lý trong đợt | Trạng thái |
|---|---|---|---|---|
| 1 | Khi tắt cần hỏi Lưu / Không lưu | Trong app đã có hộp "Lưu thay đổi…?" Lưu / Không lưu / Huỷ cho mọi đường đóng trong app: × trên tab, Tệp ▸ Đóng / Đóng tất cả / Thoát, đóng cửa sổ desktop (`ui-egui/src/closing.rs`; nhiều tab chưa lưu được hỏi lần lượt, Huỷ dừng lại). Ảnh góp ý là hộp "Rời khỏi trang?" của trình duyệt: khi đóng cả tab/cửa sổ trình duyệt, trang không được đặt nút Lưu vào đó. Trên web, bản vẽ mở bằng `<input type=file>` không có quyền ghi lại tệp nên "Lưu" luôn hỏi chỗ lưu | Đợt 05/11: (a) Chrome/Edge mở bản vẽ bằng `showOpenFilePicker` và giữ handle (`cadcraft-web/src/upload.rs` → `web_files::remember`): "Lưu" (kể cả trong hộp khi đóng) ghi thẳng vào tệp đã mở, trình duyệt chỉ hỏi quyền ghi một lần; Firefox/Safari vẫn tải xuống. (b) Tuỳ chọn "Lưu vào chính tệp bản vẽ mỗi N phút" (Options ▸ Mở và lưu, `saveToFileMinutes`, **mặc định 0 = TẮT**, `ui-egui/src/save_to_file.rs`): chỉ lưu bản vẽ có thay đổi và có tệp ghi được mà không phải hỏi (desktop: có đường dẫn; web: tệp trình duyệt đã cho ghi — `web_files::writes_silently`), không chạy khi đang có lệnh/hộp đóng/LISP. (c) Tệp mở qua hộp chọn được gán đường lưu để QSAVE giữ đúng handle. Tên trùng được đánh số trên tab và dùng khóa lưu riêng; Save As không xoá liên kết tệp của bản vẽ khác. Khi đóng, chờ kết quả ghi bất đồng bộ; huỷ hoặc ghi lỗi thì giữ bản vẽ. Kết quả ghi đánh thức giao diện để cập nhật cảnh báo rời trang. (d) Bản nháp + khôi phục khi đóng trình duyệt giữ nguyên (`flush_when_leaving`) | TESTED: closing 14/14, save_to_file 4/4; Chrome E2E 10/10 (ghi vào tệp mở, chờ ghi, huỷ/lỗi giữ nội dung, cập nhật guard sau ghi thành công). PARTIAL: hộp rời trang do trình duyệt quản lý; rời SPA UbotBuild cần UAT; tệp kéo-thả không có handle nên lần Lưu đầu chọn nơi lưu. |
| 2 | Giao diện chiếm nhiều, cần ẩn bảng khi không dùng | 0.10.7 đã có: Ctrl+1 bật/tắt Thuộc tính, Ctrl+Shift+H ẩn/hiện mọi bảng, tự thu gọn cột khi đóng hết bảng (`dock_stack.rs`, `autohide.rs`), ribbon 4 chế độ | Đưa 0.10.7 lên web | IMPLEMENTED (chưa có test đo diện tích canvas, xem UX01) |
| 3 | LISP thay hộp UBOT chưa chạy; lỗi font | **Font:** kiểu chữ `ketcau-2`/`ketcau-3` của LPC dùng `chhbg.shx`; chữ trong đó gõ bằng TCVN3. Bộ giải mã TCVN3/VNI (`fonts/src/legacy_vi.rs`) chỉ nhận tên font bắt đầu `.vn`/`vn`/`vh`/`VNI-`, nên chữ `chhbg` hiện ra "sö dông lÖnh". Kiểm trên DWG thật `25133.KTX…NHÀ ĐỂ XE.dwg` (lệnh `fonts`: `ketcau-2/3 → chhbg.shx, legacy: null`). **LISP:** `ub12: không thể đọc tệp` là bản web cũ đọc đường dẫn gõ tay. Bộ gửi sau (`TUB.lsp`, `TUB.dvb`, template): `TUB.lsp` chỉ gọi `(command "_-vbarun" "tub12")`, việc thật nằm trong VBA | `chhbg` được nhận là font TCVN3 chữ hoa (giống `VH*`): hiển thị giải mã, dữ liệu DWG không đổi khi lưu. LISP: bản web mới có hộp chọn tệp. Thêm lệnh `VBARUN`/`-VBARUN` (`engine/src/cmd/vbarun.rs`): TUB12…TUB43 viết lại từ VBA (kể cả TUB34 VBA thiếu); macro khác báo "UbotCAD không chạy VBA" ([lpc-tools.md](lpc-tools.md)) | Font: TESTED (`legacy_vi::tests::lpc_structural_notes_in_chhbg_read_in_unicode`). LISP TUB: TESTED (`tests/lpc_vbarun.rs`; chạy trên bản sao TEMPLATE THAY UBOT.dwg) |
| 4 | In hàng loạt (KP): chưa chọn màu/đen trắng, chưa thấy khổ đã đặt, chưa chọn trang 3-5,10,14-15 | Bảng In nhanh không có tuỳ chọn bảng nét in; bảng nét in của hồ sơ in (`PrintSettings.plot_style_table`) không được truyền khi xuất PDF. Không có cách chọn tờ theo số | `ubplot.scan` nhận `plotStyle` (`monochrome.ctb` đen trắng, `grayscale.ctb` thang xám, `None` màu như bản vẽ) và `pages` ("3-5, 10;14-15"); mỗi tờ mang `plot_style_table`, trang PDF in theo bảng đó (`io/src/pdf.rs` đọc `plotStyleTable` theo từng trang). Bảng In nhanh: ô "Trang cần in" + Áp dụng / Tất cả trang, nút chọn Màu in, dòng "Khổ giấy: A1 ngang × 3 · A3 ngang × 24" cạnh số tờ, dưới mỗi ảnh xem trước "Tờ N" (rê chuột hiện khổ của tờ). Số trang sai bị từ chối (`PAGES_INVALID`), bảng nét in không có bị từ chối (`PLOT_STYLE_UNKNOWN`) | TESTED (`ubplot_scan::scan_pages_and_plot_style_pick_the_sheets_and_their_colours`, `a_monochrome_sheet_prints_black`). So PDF với AutoCAD: PENDING |
| 5 | Bên Layout chưa chọn được tất cả layout để in hàng loạt | Nguồn "Bố cục" trong In nhanh bị khoá (chỉ bật khi đã chọn layout trên bản vẽ), không có lệnh in tất cả từ thanh tab | Nguồn "Tất cả bố cục" bật được trong In nhanh (`layouts: ["*"]`). Chuột phải tab layout ▸ "In tất cả bố cục…" quét mọi layout và mở In nhanh, ở đó chọn trang, khổ, màu | IMPLEMENTED (engine `layouts:["*"]` đã có test `scan_layout_mode_uses_page_setups`; menu: chưa có test giao diện) |
| 6 | Lưới ảo khó chịu, F7 không tắt | Trên web, Chrome/Edge dùng F7 cho "duyệt bằng con trỏ" (hỏi bật caret browsing) và không chặn mặc định; eframe chỉ chặn Tab/Backspace/mũi tên/Space | `apps/cadcraft-web/src/function_keys.rs`: trang giữ F1–F4, F6–F10, F12 cho bản vẽ (chặn hành động mặc định của trình duyệt, app vẫn nhận phím); F5, F11 và tổ hợp Ctrl/Cmd vẫn của trình duyệt. GRIDMODE là biến hồ sơ người dùng (`cmd/options.rs::PROFILE_VARS`) nên được nhớ giữa các lần mở. Nút Lưới ở thanh trạng thái vẫn có | TESTED (`function_keys::tests`; e2e Chrome trên bản build: F7/F3 bị chặn mặc định, F5 không — bộ nghe phải ở pha capture vì eframe dừng lan truyền phím trên canvas). Người dùng thử F7 tắt lưới: PENDING UAT |
| 7 | LISP thống kê chưa chạy; tab thép mất thuộc tính block động | **Đã tái hiện trên `FILE GOC A3.dwg`** (bản sao trong scratchpad, tệp gốc không sửa). Tệp do AutoCAD lưu (AC1021, cả `.dwg` và `.bak`); có 32 block động (tab thép `ST-Duong`, `ST-Am`, `ST-AmM`, `ST-DuongG`, `ST-SH1/2`, `ST-2Lop`, `SHthep`, `SHTK`…, tham số L, X, Y, b, Ln1/Ln2, LopBV, danh sách Kieuthep Don/Doi). Đọc → lưu DWG → đọc lại: 68 tham chiếu động giữ nguyên định nghĩa, giá trị, tay nắm (so 174 tham chiếu `*U`, khác 0); 106 `*U` còn lại là block vô danh thường (lưới insert trên lớp DIM), không có liên kết động ngay trong tệp gốc. **Nguyên nhân:** COPY (và ARRAY, MIRROR, ROTATE/SCALE có Copy, kéo-copy) trong UbotCAD nhân bản INSERT nhưng không chép từ điển mở rộng `AcDbBlockRepresentation` (giá trị + lịch sử của tham chiếu động) → bản sao chỉ còn là tham chiếu tới block `*U`: `blocks.reference` = null, không còn tay nắm kéo giãn, không còn thuộc tính L/X/Y; lưu lại thì AutoCAD cũng thấy block tĩnh | `doc/src/dynblock/author.rs::copy_within` chép cây từ điển mở rộng với handle mới (con trỏ ra ngoài cây giữ nguyên), gọi từ `engine/src/cmd/modify.rs::transform_entities` (mọi lệnh tạo bản sao đi qua đây). Kiểm trên tệp thật: COPY tab `DD004` (ST-Duong, L=8000) → bản sao là ST-Duong L=8000 có tay nắm; đổi L bản sao = 9000, bản gốc vẫn 8000; lưu DWG, mở lại: bản sao vẫn động L=9000. LISP thống kê: đã tích hợp macro TKTHEP/SLD viết lại, xem #11 | TESTED (`engine/tests/dynamic_grips.rs::a_copied_dynamic_reference_keeps_its_properties_and_grips`: copy, mirror, đổi riêng bản sao, lưu–đọc lại). LISP thống kê: đã tích hợp VBARUN TKTHEP/SLD, xem #11 |
| 8 | REFEDIT: mọi thứ sáng như nhau, AutoCAD làm tối phần ngoài block | Chỉ phần còn lại của block (ghost) được đặt trong suốt 70%, và chỉ hiện khi bật hiển thị trong suốt; phần còn lại của bản vẽ không đổi | `render::Options::fade_except`: khi đang REFEDIT, mọi đối tượng ngoài tập làm việc vẽ mờ 50% (`FADE_PERCENT`, như XFADECTL mặc định của AutoCAD), không phụ thuộc TRANSPARENCYDISPLAY; áp cho khung nhìn model và nội dung viewport (`ui-egui/src/canvas.rs::refedit_keep`) | TESTED (`render/tests/refedit_fade.rs`) |
| 9 | Quét chọn 1 tab thép nhưng lại chọn cả trục, mặt bằng, khung tên | `engine/src/select.rs::in_window`: với crossing, block được coi là trúng khi khung quét nằm trong **hộp bao** của block, và cạnh hộp bao cũng tính là nét. Khung tên/mặt bằng là block có hộp bao phủ cả tờ, nên khung nhỏ nào cũng chọn chúng | Crossing với block chỉ trúng khi chạm nét, chữ hoặc vùng tô mà block thực sự vẽ (`insert_touches`; chỉ dựng phần trong block gần khung quét). Window (trái sang phải) không đổi | TESTED (`engine/tests/crossing_blocks.rs`, 2 test) |
| 10 | APPLOAD phải mở hộp chọn tệp như AutoCAD | Có từ 0.10.7 (`ui-egui/src/appload.rs`): Browse…, danh sách đã nạp, History (chỉ desktop). Web không mở lại được tệp theo đường dẫn | Đợt 05/11: **Web** (`cadcraft-web/src/lisp_library.rs`, IndexedDB `ubotcad-lisp`): Browse… trên Chrome/Edge dùng `showOpenFilePicker`, giữ handle tệp; "Thư mục LISP" chọn một lần (`showDirectoryPicker`, nhớ handle) liệt kê .lsp/.dcl; History (20 tệp, ×, Nạp); ô "Khi khởi động" (Startup Suite) nạp tự động khi mở app nếu trình duyệt còn quyền (`queryPermission`), nếu không thì báo và chờ nút "Cho phép và nạp" (`requestPermission` sau cú bấm), bị từ chối thì báo rõ, không tự hỏi lại. Firefox/Safari: giữ bản sao nội dung, ghi "bản lưu lúc …". **Desktop**: History có thêm ô "Khi khởi động" (`startupLisp` trong prefs), nạp một lần khi khởi động. Tệp chưa duyệt vẫn qua hộp xem trước như cũ | TESTED: unit APPLOAD/lisp_list và Chrome E2E 3/3 (khôi phục bản sao từ IndexedDB, Startup Suite qua bước duyệt, metadata qua tải lại); ảnh giao diện xác nhận thư mục OPFS khôi phục, lọc .lsp/.dcl, History và dấu Khi khởi động. PARTIAL: quyền tệp/thư mục hệ thống thật và Firefox/Safari cần UAT; .dcl mới liệt kê, load_dialog chưa đọc từ thư mục. |
| 11 | Chưa dùng được LISP LPC (thống kê thép, cắt chân dim, danh mục) | Bộ LPC là `0LPC.VLX` (28 mô-đun FAS có bảo vệ, chỉ đọc được tên mô-đun), `20190321.NETforLPC` (.NET: `VD MCN VMC TKD TKMC TKS TKTC HTC TKT SHT SHTT RTS VC TD PRS`) và `TKTHEP.lsp` → VBA `TKTHEP.dvb`. UbotCAD từ chối FAS/VLX (`LISP_UNSUPPORTED_COMPILED`), không chạy VBA, .NET/ARX. Không bộ nào có lệnh cắt chân dim; danh mục không có lệnh riêng (khung tên `Khungten` có thuộc tính) | `VBARUN` TKTHEP (bảng tổng hợp thép theo đường kính, đúng số tính tay trên TEMPLATE TKKL.dwg) và SLD (bảng dầm từ nhãn `11B`, kiểm trên FILE GOC A3.dwg), sửa các lỗi của VBA. Danh mục tạm dùng `DATAEXTRACTION` trên `Khungten`. Kiểm kê + đánh giá khả năng: [lpc-tools.md](lpc-tools.md) | Thống kê tổng hợp: TESTED (`tests/lpc_vbarun.rs`). Sinh dòng thống kê từ ghi chú thép, cắt chân dim, lệnh danh mục: BLOCKED (cần quy ước + DWG trước/sau, xem lpc-tools.md) |
| 12 | Chưa dùng được LISP anh Văn (rải thép sàn, thép gia cường) | Vẫn chưa có LISP anh Văn. Bộ .NET LPC có `RTS` (rải thép sàn), `SHT`/`SHTT` (đánh số hiệu thép sàn) với block `ST-*` và `Slab template.dwg`; VLX có mô-đun `Ve thep san chay suot`; chỉ có DLL đã biên dịch | Không viết lại (khối lượng lớn, chưa có quy tắc rải); đánh giá trong [lpc-tools.md](lpc-tools.md) | BLOCKED (cần LISP anh Văn hoặc quy tắc rải/gia cường + bản vẽ đã rải đúng làm mẫu) |

## Kiểm tra trên FILE GOC A3.dwg (05/11)

Tệp `Downloads\Tài liệu bổ xung ubotcad\01. ISO CAD KC A3\…\FILE GOC A3.dwg` (5,2 MB, AC1021, AutoCAD lưu;
11 425 đối tượng, 1 530 block reference) và `Khung ten A3.dwg`. Chỉ đọc; mọi thử lưu làm trên bản sao trong
scratchpad. Công cụ: `cadcraft-cli` bản debug MSVC của nhánh `ubotcad/v6-5-close-appload`.

| Mục | Kết quả |
|---|---|
| #7 block động | Xem dòng #7: đọc→lưu→đọc giữ nguyên 68 tham chiếu động; COPY làm mất thuộc tính → đã sửa, kiểm lại trên tệp thật |
| #3 font TCVN3 | Lệnh `fonts`: mọi kiểu chữ chứa chữ TCVN3 đều được nhận dạng (`ketcau-2/3 → chhbg.shx`, `ketcau-1/ROMANS/ARIALH → VHARIAL.TTF`, `VnAVantH/AVANTH → VHAVAN_0.TTF`, `SHX → vntimeh.shx`, `ccu11-dim/VNSIMPLI → vnsimli.shx`, `Standard → vnshx.shx`); 840 chuỗi TCVN3 nằm ở các kiểu đó. Ảnh xuất PNG đọc đúng "THÉP CHỐNG CHỌC THỦNG", "THÉP MŨ CỘT", "SÀN 270MM", "THÉP LỚP DƯỚI". 11 tệp font gốc không có trên máy (vẽ bằng font thay thế) |
| #9 quét chọn | `select` crossing khung 200×300 trên thanh thép của tab `DD004` → chỉ `DD004`; crossing bao trọn tab (8 600×3 500) → tab + 4 nét dầm nằm trong khung, không có khung tên/trục/mặt bằng |
| In nhanh | Tệp này có **17** khung tên (block `Khungten`, chứa xref `KhungtenA3`), không phải 27 (con số 27 là bộ hồ sơ khác). Xref trỏ `E:\01 CONG TRINH\…\Khung ten A3.dwg` → Not Found; khi chưa gắn lại, quét theo block báo `FRAME_AMBIGUOUS` cả 17 tờ. Gắn lại đường dẫn xref tới `Khung ten A3.dwg` → 17 tờ; mặc định khổ = kích thước khung theo mm (29 700×42 000) → `PAPER_TOO_LARGE`; chọn khổ A3 + vừa khổ + `monochrome.ctb`, duyệt cảnh báo `FONT_MISSING` → 17/17 PASS, 1 PDF 17 trang (1,29 MB). Người dùng cần: gắn lại xref khung tên và chọn khổ A3 trong bảng In nhanh |
| #8 REFEDIT | Không kiểm trực quan trên tệp này (CLI không hiển thị); vẫn dựa trên `render/tests/refedit_fade.rs` |

## Tập 01 — Workspace & Dock

| Mục | Nguồn | Trạng thái | Còn thiếu / PENDING |
|---|---|---|---|
| UX01 Dock Manager | `ui-egui/src/docking.rs`, `dock_stack.rs`, `dock_clamp.rs`, `autohide.rs`, `palettes.rs`; lưu theo người dùng/thiết bị `wsprofile/{store,device,sync}.rs` | IMPLEMENTED | Chưa có test đo diện tích canvas tăng khi đóng Properties/Xref/Layer và test 20 chu kỳ mở/đóng không nhân bản panel |
| UX02 Ribbon | `wsprofile/schema.rs::RibbonMode` (Expanded/Compact/TabsOnly/Hidden), `ribbon/render.rs`, Quick Access `quick_access.rs`, tìm lệnh `palette/` | IMPLEMENTED | Chưa có test đo chiều cao ribbon/canvas theo chế độ |
| UX03 Workspace theo vai trò | `wsprofile/presets/*.json` (ARCHITECTURE, STRUCTURE, MEP_FIRE, INFRA, QS_QA, CAD_MANAGER, SIMPLE, AUTOCAD_FAMILIAR…), nhập/xuất JSON + migration `wsprofile/{import_preview,migrate}.rs` | TESTED (`ws_screen`, `ui_reachability`) | Chưa có preset riêng "Dự toán", "Chủ trì", "Người mới/Expert" theo tên V6.5 (gần nhất: QS_QA, SIMPLE, AUTOCAD_FAMILIAR) |
| UX04 Không gian làm việc | Toàn màn hình `fullscreen.rs`, chia khung nhìn `-vports`/`vports.N` (`cmd/view/vports.rs`, `cmd/layout.rs`), ViewCube `viewcube.rs`, F7 lưới | IMPLEMENTED | Test bắt điểm trong 4 viewport: PENDING |
| UX05 Thông báo | Dòng lệnh + thanh trạng thái; không có Notification Manager riêng | OPEN | Lịch sử cảnh báo, "không nhắc lại" cho gợi ý |
| UX06 Responsive/DPI | Cỡ giao diện `options.interface_scale` (`lib.rs`, `ctx.set_zoom_factor`) độc lập tỷ lệ CAD | IMPLEMENTED | Ma trận DPI 100–200% / FullHD–4K: PENDING (QA03) |

## Tập 02 — Command & Interaction

| Mục | Nguồn | Trạng thái | Còn thiếu / PENDING |
|---|---|---|---|
| IN01 Nhận lệnh | Mọi lối vào (dòng lệnh, menu, ribbon, alias, LISP, MCP) đi qua `CommandSpec` (`engine/src/cmd/*`), kết quả phân loại `cmd/outcome.rs` (success/cancelled/unsupported/permission/validation/engine) | TESTED (`ui_reachability`, `command_ids`) | Chưa có trạng thái received→resolved→running và test 1000 lần gọi có log |
| IN02 Focus/bàn phím | `shortcuts.rs`, `focus.rs`; web: F-keys giữ cho app (đợt này) | PARTIAL | IME tiếng Việt khi gõ TEXT trực tiếp: PENDING UAT |
| IN03 OSNAP/selection | `engine/src/select.rs`, `spatial.rs`, `snap/` | TESTED (đợt này: crossing với block) | Snap hysteresis, test trên golden DWG trục/khung tên: BLOCKED (golden DWG) |
| IN04 DIM/Text | DIMSTYLE 7 tab `managers/dimstyle.rs`, DIM liên tục `cmd/annotate*`, FIELD/UPDATEFIELD | TESTED (các đợt V5.8.1) | Test 20 DIM liên tiếp + lưu/mở style: PENDING |
| IN05 LISP chuyên ngành | `engine/src/lisp/*`, APPLOAD `ui-egui/src/appload.rs`, từ chối FAS/VLX | PARTIAL | VBARUN cho macro LPC (TUB, TKTHEP, SLD): TESTED. Phần còn lại của LISP LPC/anh Văn: BLOCKED (#11, #12) |
| IN06 REFEDIT/Block | `cmd/blocks/refedit.rs`, thanh REFEDIT `canvas/blockedit.rs`, làm mờ ngoài tập làm việc (đợt này) | TESTED | Giữ block động khi REFEDIT dynamic block AutoCAD: PENDING (cần DWG) |
| IN07 Giảm thao tác | Quick Properties `quick.rs`, Favorites/Quick Access `customize/`, menu chuột phải `shortcut_menus.rs` | IMPLEMENTED | Benchmark 5 quy trình KTS/KC (click, phím, thời gian): PENDING |

## Tập 03 — Hiệu năng & Thị giác

| Mục | Nguồn | Trạng thái | Còn thiếu / PENDING |
|---|---|---|---|
| PV01 Font UI | Font giao diện tách font bản vẽ (`fontstore.rs`, `crates/fonts`); dòng lệnh monospace (V6.3) | IMPLEMENTED | Test đổi font UI không đổi SHX/TTF của DWG: PENDING |
| PV02 Dark/Light | `theme.rs` (Tokens, lưới `grid_minor/major`), CTB/STB độc lập màu canvas `plotstyles.rs` | IMPLEMENTED | Đối chiếu màu PDF in với AutoCAD: PENDING |
| PV03 Crosshair/Grid/ViewCube | Lưới `canvas.rs::draw_grid`, CURSORSIZE, `viewcube.rs`; F7 web (đợt này) | PARTIAL | Đo "di chuột trên canvas trống không vẽ lại hình học": PENDING |
| PV04 Lag | `frame_ms`/`build_ms` trong `CadApp`, dựng lại nền `canvas/rebuild.rs` | AUDITED | Profiler pointer→hit-test→render, P95 trên Ryzen5 2600/GT730: PENDING (cần máy thử) |
| PV05 DWG lớn | Chỉ mục không gian `engine/src/spatial.rs`, dựng song song `render::build_parallel`, hatch chỉ trong vùng nhìn | PARTIAL | Instancing block, cache list theo layout, worker trên wasm (ghi từ đợt kiến trúc lần 2) |
| PV06 Layout/nháy | Cache list theo khoá `ListKey` (`canvas.rs`) | AUDITED | Test 100 lần chuyển layout: PENDING |
| PV07 Soak 8–10 giờ | Autosave/khôi phục `engine/src/autosave.rs`, web `drawing_autosave.rs` | OPEN | Chưa có kịch bản soak |
| PV08 Thử nghiệm người dùng | — | OPEN | Cần KTS/KS tham gia |

## Tập 04 — QA, phân công, rủi ro

| Mục | Trạng thái | Ghi chú |
|---|---|---|
| QA01 Golden DWG | BLOCKED | Có DWG LPC trong Downloads (vd. `25188_LPC_ST_TKTC_SH6_20260824.dwg`, `25133.KTX…`) nhưng chưa có quyền dùng làm bộ chuẩn và expected output; không đưa vào repo |
| QA02 Automation | PARTIAL | Test cargo cho từng sửa đổi đợt này; e2e web `frontend/app/e2e/cad-*.mjs` ở UbotBuild |
| QA03 Hardware matrix | OPEN | Cần máy 4/8/16/32 GB, GPU cũ |
| QA04 UAT chuyên ngành | OPEN | Đội kết cấu thử lại 12 góp ý trên bản web mới |
| QA05 AI Agent governance | IMPLEMENTED | Quy trình `docs/process/`, `.gitlab/` (V6.3); báo cáo này không tự nghiệm thu |
| QA06 Release/rollback | PARTIAL | Web: bản trước giữ trong lịch sử git UbotBuild (`frontend/cad`), quay lại bằng revert; desktop 0.10.7 chờ người dùng thử cài |
| QA07 RACI | OPEN | Cần người phụ trách ký từng PR |

## Kiểm chứng bản tích hợp 0.10.8 (05/11)

- Toàn workspace MSVC: 3.660 kiểm tra đạt; kiểm tra bản desktop có cấp phép đạt riêng.
- Clippy native/wasm với `-D warnings`, định dạng, 26 tài nguyên có ghi nguồn, 16 crate đúng phân lớp và 11 thư viện wasm đều đạt.
- Kiểm lại bản sao FILE GOC A3: COPY giữ 9 tay nắm động; chiều dài bản sao 9.000 sau lưu/mở DWG, bản gốc 8.000; crossing chỉ chọn DD004; kiểu ketcau-2/3 nhận TCVN3. Mã băm tệp đầu vào không đổi.
- Mã commit, font, checksum WASM và kết quả trình duyệt của gói web được ghi trong `build-info.json`; bộ cài ghi cùng commit trong `release.json`. Chữ ký và phát hành bộ cài do người dùng thực hiện.
- Các mục UAT, quyền tệp/thư mục thật, Firefox/Safari và chức năng còn thiếu quy tắc nghiệp vụ giữ trạng thái PARTIAL/BLOCKED trong các bảng trên.

## Cần từ người dùng

1. ~~`FILE GOC A3.dwg`~~ — đã nhận 05/11, xem mục "Kiểm tra trên FILE GOC A3.dwg".
2. `TUB.lsp` (hộp UBOT), `02. LISP THONG KE KHOI LUONG_V1`, LISP rải thép của anh Văn ở dạng `.lsp`.
3. Với `0LPC.VLX` và `20190321.NETforLPC`: mã nguồn hoặc mô tả chức năng nếu muốn làm thành lệnh UbotCAD.
4. Thử lại trên Chrome/Edge: F7, In nhanh (trang, màu, khổ), In tất cả bố cục, quét chọn, REFEDIT.
