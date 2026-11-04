# UbotCAD V6.3 — đối chiếu G0 và đợt sửa 04/11/2026

Nguồn: `Downloads\ubotcad 1104` — 5 tập "UBOTCAD V6.3 | Deep implementation & anti-placeholder"
(01 LISP Runtime, 02 Font/Hatch/Thư viện, 03 Core/Hiệu năng/UX, 04 QA thực thi, 05 Quản trị AI Agent),
46 hạng mục. V6.3 bổ sung V6.2 và không thay thế V6.0–V6.1. Bộ V6.0 (4 tập, `Downloads\UbotCad - V6`)
chưa đối chiếu trong báo cáo này. Không tìm thấy V6.1/V6.2.

Gốc: `gitlab/main` 3f05d2e. Đối chiếu bằng cách đọc mã và chạy test. Điều gì chưa kiểm được
ghi **PENDING**, không suy đoán.

Trạng thái theo GOV-02: `NOT_STARTED` · `AUDITED` (đã đối chiếu, biết thiếu gì) · `IMPLEMENTED` (có mã)
· `TESTED` (có mã và test tự động) · `UAT_APPROVED` · `RELEASED` · `BLOCKED` (chờ dữ liệu, giấy phép
hoặc quyết định bên ngoài). Không mục nào được ghi "DONE": theo GOV-08, còn thiếu UAT và phê duyệt release.

## Đã sửa trong đợt này

| Mục | Sửa | Test |
|---|---|---|
| LSP-01 | Lỗi đọc LISP có dòng và cột: chỗ mở `(` của form chưa đóng, chỗ mở chuỗi, dấu chấm sai chỗ. Bỏ BOM UTF-8 ở đầu tệp | `lisp::read::tests::errors_say_where_and_a_byte_order_mark_is_skipped` |
| LSP-04 | Routine lỗi giữa chừng mà không có `*error*` sẽ được hoàn tác toàn bộ, không để lại thay đổi dở dang và không tạo bước Undo. Nhật ký kiểm toán ghi lại việc đã làm kèm `rolled_back`; bảng LISP hiện "Lỗi: đã hoàn tác". Esc hoặc `(exit)` giữ những gì đã làm (vòng vẽ lặp), giống AutoCAD. Routine có `*error*` tự dọn dẹp | `lisp_safety::lisp_error_after_edit_is_rolled_back_and_audited`, `a_failure_after_a_thousand_edits_leaves_no_partial_mutation`, `stopping_a_routine_or_handling_its_error_keeps_its_edits` |
| LSP-06 | `.fas`/`.vlx`/`.des`, và tệp mang chữ ký FAS/VLX dù đổi đuôi, bị từ chối với `LISP_UNSUPPORTED_COMPILED` qua APPLOAD, `appload {}`, kéo thả và `(load)`. Trước đây các tệp này bị đọc như văn bản | `lisp_safety::compiled_lisp_is_refused_honestly` |
| LIB-01/02 | `\U+XXXX` gõ trong TEXT/MTEXT hiện đúng ký tự. Trước đây MTEXT bỏ mất cả đoạn chữ đến dấu `;` tiếp theo | `tests::control_codes`, `mtext::tests::strips_formatting`, `unicode_escapes_are_laid_out_as_their_characters` |
| LIB-03 | Nạp lại tệp .PAT có mẫu cùng tên nhưng định nghĩa khác thì có cảnh báo, không còn thay âm thầm | `lin_pat_files::reloading_a_user_pattern_with_another_definition_says_so` |
| LIB-05 | Layer State: lưu trùng tên bị từ chối, trừ khi có `overwrite: true`. Hộp thoại đổi nút thành "Thay trạng thái" | `layer::tests::layer_states_save_list_restore_delete` |
| CORE-07 | SCALE/MOVE/ROTATE/MIRROR khung viewport giữ nguyên tỷ lệ, kể cả viewport đã khóa. Trước đây SCALE làm đổi tỷ lệ. Kéo grip giữ tỷ lệ đã sửa ở đợt "kiến trúc lần 2" | `grips_tests::scaling_or_rotating_a_viewport_frame_keeps_its_scale` |
| CORE-10 | Dòng lệnh dùng font đơn cách (monospace) cho ô nhập, lời nhắc và lịch sử. Font hệ thống luôn làm dự phòng nên chữ Việt không mất dấu ở mọi ngôn ngữ giao diện | (giao diện; ui-egui lib tests) |
| CORE-11 | Save trên desktop: ghi tệp tạm riêng cho từng tiến trình, `sync_all` rồi mới thay tệp. Giữ `NAME.bak` khi lưu đè DWG (biến `ISAVEBAK`, mặc định 1). QSAVE từ chối ghi đè tệp đã bị chương trình hoặc người khác sửa sau khi mở/lưu ở đây (so kích thước và thời điểm sửa), trừ khi có `overwrite: true`; SAVEAS luôn được | `save_safety` (3 test) |
| QA-06 | Ảnh trong bản vẽ có giới hạn giải mã: tối đa 16 384 px mỗi cạnh và 256 MB, nên ảnh "bom" bị từ chối trước khi cấp phát bộ nhớ | `canvas::images::tests` (2 test) |
| GOV-03 | Test mới: mọi lệnh trên ribbon, thanh công cụ, Quick Access, Favorites, phím tắt, alias của 12 workspace có sẵn và mọi thanh công cụ có sẵn đều chạy một lệnh thật (hơn 500 mục) | `ui_reachability` (2 test) |
| GOV-01/02/08 | Mẫu task contract, mẫu MR có 12 điều kiện DoD, quy trình 8 trạng thái | `.gitlab/`, `docs/process/` |

Không sửa sau khi kiểm lại:
- **Click nhanh khi bật OSNAP (CORE-01).** Nhóm rà soát nghi các click dồn trong một khung hình dùng chung một điểm snap. Thực tế `effective_point` tính lại snap tại từng vị trí trước khi dùng `app.canvas.snap`, nên không có lỗi.
- **`;%UNITS=`/`;%TYPE=` trong tệp .PAT (LIB-03).** Đây là quy ước của Revit, AutoCAD không dùng. Tự quy đổi theo đó sẽ lệch so với AutoCAD, nên không làm.

## Tập 01 — AutoLISP Runtime & CAD API

| Mục | Nguồn (`crates/engine/src`) | Trạng thái | Còn thiếu / PENDING |
|---|---|---|---|
| LSP-01 Parser | `lisp/read.rs`, `lisp/eval.rs` | TESTED | Không có `let` (AutoLISP cũng không có). Tệp không phải UTF-8 (ANSI/CP1258) bị đọc lossy, chưa đổi bảng mã. So khớp AST với AutoCAD: PENDING (corpus `CADCRAFT_LISP_CORPUS` không có trong repo) |
| LSP-02 Entity API | `lisp/drawing.rs` (`entget/entmake/entmod/entdel/entnext/ssget`…), handle là ID ổn định | TESTED | `entget` không trả ATTRIB/VERTEX/SEQEND; `entnext` không đi vào thực thể con; không `entmake` chuỗi POLYLINE→VERTEX→SEQEND hay INSERT→ATTRIB; `entmod/entmake` lỗi chỉ trả nil. Thiếu `vla-*/vlax-*/vlr-*`, `dict*`, `regapp`, DCL. Chưa có test save/reopen sau khi LISP sửa |
| LSP-03 Command bridge | `lisp/drawing.rs::command`, `lisp/input.rs`, `lisp/mod.rs::lisp_drive` | TESTED | Lệnh sai tên trong `(command)` chỉ được in ra, routine vẫn chạy tiếp. Chưa có test Esc giữa vòng lặp dài |
| LSP-04 Transactions | `lisp/mod.rs` (`lisp_start/lisp_end/lisp_roll_back`) | TESTED | Chưa có checkpoint hay transaction lồng (`UNDO BEGIN/END` trong routine) |
| LSP-05 Sandbox | `lisp/sandbox.rs`, `lisp/trust.rs`, giới hạn trong `value.rs`/`eval.rs` | TESTED | Đọc tệp (`open "r"`, `load`, `findfile`) chưa chặn mặc định. Chạy tương tác không có trần CPU (Esc dừng được, giao diện không treo). Chưa có manifest quyền theo routine. SAVE/SAVEAS/WBLOCK qua `command` không đi qua chính sách ghi. Không có builtin mạng/tiến trình |
| LSP-06 FAS/VLX | `lisp/mod.rs::compiled_refusal` | TESTED (từ chối trung thực) | Không chạy FAS/VLX: cần mã nguồn .lsp. `0LPC.VLX`: BLOCKED (cần bản có quyền sử dụng hợp pháp để lập báo cáo tương thích) |
| LSP-07 Extension manager | `lisp/startup.rs` (acad.lsp/acaddoc.lsp/autoload) | NOT_STARTED | Cài/bật/tắt/cập nhật gói, phụ thuộc, xung đột alias, rollback |
| LSP-08 LISP LPC | `lisp/ubplot.rs`, `docs/lisp/UBB_PLOT.lsp`; FLATTEN gốc `cmd/modify2.rs` | IMPLEMENTED (in theo block, có test) | Z=0 chỉ có lệnh FLATTEN gốc. Thống kê thép, "hộp Ubot": NOT_STARTED. Nghiệm thu kỹ sư: BLOCKED (cần DWG LPC và bảng khối lượng đối chứng) |

## Tập 02 — Font, Hatch, Template, thư viện LPC

| Mục | Nguồn | Trạng thái | Còn thiếu / PENDING |
|---|---|---|---|
| LIB-01 Font resolver | `crates/fonts/src/substitution.rs`, `ttf.rs`, `legacy_vi.rs` (TCVN3/VNI); FONTMAP `cmd/fonts.rs`; báo font thiếu khi mở `ui-egui/src/fontmgr.rs` | TESTED | Không nhập/xuất `acad.fmp`, không có phạm vi theo dự án. Chưa có test nạp OTF/CFF và test giữ tham chiếu font qua save/reopen khi đang ánh xạ |
| LIB-02 Text metrics | `crates/fonts/src/lib.rs` (`decode_controls`, `shape_*`), `mtext.rs` | TESTED | `\M+` (MBCS) chưa giải mã khi gõ. So sánh hình chữ với AutoCAD: PENDING |
| LIB-03 PAT parser | `crates/doc/src/library/files.rs::parse_pat` (giới hạn tài nguyên), `cmd/hatch/patfile.rs` | TESTED | — |
| LIB-04 Hatch preview | `cmd/hatch.rs` (HPGAPTOL), `cmd/hatch/pick.rs::preview`, `geom/region.rs` | IMPLEMENTED | Tìm biên chạy trên luồng giao diện, chưa có worker. Huỷ không dừng phép tính đang chạy. Chưa có xem trước khi rê chuột |
| LIB-05 Master Layer LPC | `cmd/layer.rs` (layer states, LAYMRG/LAYDEL) | IMPLEMENTED (layer state: TESTED) | Không có tệp layer chuẩn LPC, LAYTRANS, kiểm tra chuẩn (.dws) hay báo cáo diff/merge. INSERT từ tệp giữ định nghĩa cũ nhưng không báo xung đột |
| LIB-06 DWT/khung tên | `cmd/file/template.rs`, `render/src/paper.rs` (A0–A6, khổ dài ISO 5457), `engine/src/sheetplan/` | TESTED | Không kèm template LPC. Chưa có lệnh điền ATTRIB khung tên từ dữ liệu dự án. `LPC-ISO.dwt`: BLOCKED (cần tệp) |
| LIB-07 CTB/STB | `doc/src/plotstyle.rs`, `plotstyle/acad.rs::read`, `ui-egui/src/plotstyles.rs`, preview zoom `exchange.rs` | TESTED | Chỉ lưu bằng định dạng riêng (chưa ghi .ctb nhị phân AutoCAD). So PDF với AutoCAD: PENDING |
| LIB-08 Block library | `cmd/blocks/replace.rs` (BLOCKREPLACE giữ thuộc tính), `insert_file.rs`, block động | TESTED | Bảng Blocks chưa có ảnh thu nhỏ. Không có thư mục thư viện ngoài, DesignCenter hay Tool Palette |
| LIB-09 Library lifecycle | Chỉ registry khung tên (`sheetplan/registry.rs`: phiên bản, trạng thái, sha256) | NOT_STARTED (trừ khung tên) | Phiên bản, quyền, phụ thuộc, ghi đè dự án/người dùng, rollback cho font/PAT/CTB/template |

## Tập 03 — CAD Core, hiệu năng, UI/UX

| Mục | Nguồn | Trạng thái | Còn thiếu / PENDING |
|---|---|---|---|
| CORE-01 Command reliability | `engine/src/lib.rs::execute` (rollback khi panic), `cmd/registry.rs`, `ui-egui/src/cmdline.rs`, `focus.rs` | TESTED | Chưa có test bền 1000 thao tác |
| CORE-02 OSNAP/UCS | `engine/src/snap.rs`, `snap/tracking.rs`, `spatial.rs` (R-tree) | TESTED | Không có "giữ snap" (hysteresis) khi hai điểm gần nhau. Không có chỉ mục bên trong block |
| CORE-03 Block Edit | `cmd/blocks/bedit.rs`, `refedit.rs`, `blockedit.rs` — không phá block thành LINE | TESTED | REFEDIT: chưa sửa xref tại chỗ, chưa chọn được reference lồng sâu, chưa đồng bộ thuộc tính |
| CORE-04 DWG lớn | `ui-egui/src/opening.rs` (desktop đọc trên luồng riêng), `cmd/file.rs::read_file` | IMPLEMENTED | Không huỷ hay thử lại được khi đang mở, không có % tiến độ, chưa đọc metadata trước. Web mở trên luồng giao diện |
| CORE-05 GPU/Renderer | crosshair vẽ đè trên mesh (`canvas.rs::draw_crosshair`); `gpu.rs::GpuFaults` | IMPLEMENTED | Windows chỉ dùng DX12, không tự lùi về Vulkan/WARP/CPU; chưa có cờ safe-graphics. Web không xử lý `webglcontextlost`. Thiếu cache hatch/block (xem báo cáo kiến trúc lần 2). GT730: PENDING |
| CORE-06 Memory soak | `undoctl.rs` (MAX_UNDO 2000), autosave luồng riêng | AUDITED | Không có ngân sách bộ nhớ theo tab/LRU, chưa khôi phục GPU. Chạy bền 8–10 giờ: PENDING |
| CORE-07 Layout MVIEW | `cmd/layout.rs::run_viewport_set` (khóa), `grips.rs`, `cmd/modify.rs::transform_kind`, `ui-egui/src/vpscale.rs` | TESTED | STRETCH chỉ dời cả khung, chưa kéo được góc. Properties chưa có Width/Height của viewport |
| CORE-08 Xref/Clipboard | `cmd/clipboard.rs`, `cmd/edit.rs` (COPYBASE, PASTEORIG, PASTEBLOCK), `cmd/blocks/xref.rs` | TESTED | Chưa có test copy/paste INSERT có ATTRIB và INSERT xref sang bản vẽ ở thư mục khác (đường dẫn tương đối: PENDING) |
| CORE-09 Workspace | `docking.rs`, `autohide.rs`, `focus.rs` (CLEANSCREEN), `ribbon/`, `wsprofile/` | TESTED | Máy tính bảng/cảm ứng: PENDING |
| CORE-10 Typography | `ui-egui/src/theme.rs` (Segoe UI; web Noto Sans), `cmdline.rs` | IMPLEMENTED | Không kèm Inter. Cắt chữ ở 200% DPI: PENDING |
| CORE-11 Save | `cmd/file.rs` (`store`, `DiskStamp`, `run_save`), `apps/cadcraft-web/src/web_files.rs` | TESTED (desktop) | Web (File System Access) chưa kiểm tra tệp bị sửa từ nơi khác. Chưa có tệp khóa `.dwl` |
| CORE-12 AI typed commands | `crates/mcp/src/*`; mọi lệnh đi qua `Session::execute`; MCP không được duyệt LISP | IMPLEMENTED | Chưa có schema tham số theo lệnh, dry-run/preview diff, bước người duyệt, nhật ký MCP riêng. Cổng điều khiển không có token |

## Tập 04 — QA thực thi và nghiệm thu

| Mục | Hiện có | Trạng thái | Còn thiếu / PENDING |
|---|---|---|---|
| QA-01 Golden DWG | Khoảng 75 test round-trip DXF dựng trong mã (`crates/io/tests`); `examples/apartment.dxf` | AUDITED | Chưa có manifest hash, DWG thật hay số thực thể kỳ vọng. Quy tắc repo cấm commit DWG nhị phân nên cần kho corpus riêng: BLOCKED (cần bộ DWG LPC được duyệt) |
| QA-02 Unit/contract | `cargo xtask ci` (fmt, clippy, test, licensing, assets, layers, wasm); snapshot `command_ids`, `licence_gate`, `ui_command_ids`, `ui_reachability` | IMPLEMENTED | CI chỉ chạy trên `wip/**` (GitHub); chưa có báo cáo JUnit, độ phủ; test Windows chạy theo yêu cầu |
| QA-03 E2E | `ubot-build/frontend/app/e2e/cad-*.mjs` (19 bước, chạy tay trước mỗi lần phát hành web) | IMPLEMENTED | Chưa có chuỗi mở→vẽ→block→dim→xref→layout→plot→save→mở lại trên DWG thật; chưa đưa vào CI |
| QA-04 So sánh AutoCAD | `docs/parity-checklist.md` (283/491 mục menu) | AUDITED | Bảng điểm theo từng bản vẽ: BLOCKED (cần AutoCAD có bản quyền trên cùng máy) |
| QA-05 Performance | `ui-egui/tests/ws_perf.rs` (P95), `engine/tests/ubplot_bench.rs` (RSS) | AUDITED | Chưa đo P50/P99 độ trễ nhập, FPS, VRAM, thời gian mở DWG, chuyển layout; chưa có cổng chặn hồi quy |
| QA-06 Security | `lisp_safety.rs`, `hostile_dxf_does_not_panic`, giới hạn DWG/DXF/ACIS/CTB, giới hạn giải mã ảnh (mới) | TESTED | Tenant isolation: chưa có (docs/workspace/security.md). Chưa có fuzz |
| QA-07 Soak/recovery | `autosave.rs`, `drawing_recovery.rs`, `gpu_faults.rs`, `guard.rs` | IMPLEMENTED | Chưa có bộ chạy 8–10 giờ, chưa thử GPU reset thật, chưa có telemetry crash |
| QA-08 UAT vai trò | — | NOT_STARTED | Checklist KTS, kết cấu, MEP, dự toán, CAD Manager |
| QA-09 Release | Feed cập nhật ký Ed25519, test Pester đóng gói, runbook migrate workspace | IMPLEMENTED | Chưa có canary, diễn tập rollback phiên bản, giám sát |

## Tập 05 — Quản trị AI Agent

| Mục | Hiện có | Trạng thái | Còn thiếu |
|---|---|---|---|
| GOV-01 Task contract | `.gitlab/issue_templates/Task contract.md` (mới) | IMPLEMENTED | Bắt buộc dùng: quy định của nhóm |
| GOV-02 Trạng thái | `docs/process/status-workflow.md` (mới); báo cáo này dùng các trạng thái đó | IMPLEMENTED | Nhãn trên GitLab: cần quản trị viên tạo |
| GOV-03 Anti-placeholder | `#![deny(clippy::todo, unimplemented…)]`, `command_ids`, `licence_gate`, `ui_reachability` (mới) | TESTED | Chưa phát hiện lệnh trả Ok mà không thay đổi gì |
| GOV-04 Quyền Agent | — | AUDITED | `CLAUDE.md`/`AGENTS.md` hiện cho agent commit và push `main`. Đổi chính sách là quyết định của người phụ trách, agent không tự sửa |
| GOV-05 Evidence | Báo cáo audit có commit/test; mẫu MR (mới) có mục bằng chứng | IMPLEMENTED | Chưa có nơi lưu trace, video, DWG diff |
| GOV-06 Dependencies | `cargo xtask layers` (kiểm lớp crate), dependabot | IMPLEMENTED | CODEOWNERS cần danh sách người phụ trách module |
| GOV-07 Risk/rollback | `docs/workspace/migration-runbook.md` | AUDITED | Runbook phát hành và sự cố |
| GOV-08 Definition of Done | `docs/process/definition-of-done.md` (mới, 12 điều kiện), mẫu MR | IMPLEMENTED | Áp dụng là quy định của nhóm |

## Việc tiếp (theo mức ưu tiên đề xuất)

1. **Cần dữ liệu từ LPC** (đang BLOCKED):
   - bộ DWG golden có hash (QA-01);
   - `0LPC.VLX` hoặc mã nguồn .lsp (LSP-06/08);
   - `LPC-ISO.dwt`, CTB LPC, bảng khối lượng đối chứng (LIB-06/07, LSP-08).
2. **Ổn định:**
   - đồ hoạ tự lùi DX12 → Vulkan/WARP/CPU, cờ safe-graphics, `webglcontextlost` (CORE-05);
   - huỷ khi đang mở DWG (CORE-04);
   - khôi phục GPU (CORE-06).
3. **LISP:**
   - `entget`/`entnext` với ATTRIB/VERTEX;
   - `entmake` chuỗi;
   - `vla-*`/`vlax-*` thường dùng;
   - đọc tệp ANSI;
   - chặn đọc ngoài thư mục cho phép (LSP-02/05).
4. **Hiệu năng (từ báo cáo kiến trúc lần 2):**
   - cache list theo layout;
   - instancing block;
   - dựng lại nền trên web;
   - đo P50/P95/P99 (QA-05).
5. **MCP:** dry-run kèm diff, nhật ký lệnh của AI, token cho cổng điều khiển (CORE-12).
