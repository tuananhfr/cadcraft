# UbotCAD Distributed Cloud — S0 audit và đợt 1 (09/11/2026)

Nguồn: `Downloads\Lưu trữ Cloud office - ubotcad` — bộ "PI Production Engineering v2" (02/11/2026):
03 UbotCAD Distributed Cloud (docx), 04 ma trận S0, 05 bộ 31 tình huống QA, 06 hợp đồng dữ liệu
dùng chung (`PROPOSED_VERIFY_AT_S0`), 07 runbook Dev & AI Agent. Tập 01 (Excel) và 02 (Office) không
thuộc UbotCAD, không đối chiếu ở đây.

Gốc đối chiếu:

| Repo | Ref | Ghi chú |
|---|---|---|
| UbotCAD (gitlab.com/lpcteam/ubotcad) | `gitlab/main` 6748a8b (0.10.9) | lõi CAD |
| UbotCAD nhánh `wip/cloud` | 77d1bd2 | lưu Cloud có xác nhận + báo mất dữ liệu DWG; chưa từng vào main |
| UbotBuild (ubot-build) | `origin/main` a7afa09 | màn Kho bản vẽ, host iframe |
| CAD web đang chạy trong UbotBuild | `frontend/cad/build-info.json` → b1b3654 (0.10.8) | không có `wip/cloud` |
| Dịch vụ `ubotcad-cloud` (Rust, `/cad-api/v1`) | **không truy cập được** | GitLab LPC: "not found or no permission"; GitHub: không có |

Đối chiếu bằng cách đọc mã và chạy test. Điều gì chưa kiểm được ghi **PENDING** hoặc **BLOCKED**,
không suy đoán. Trạng thái theo GOV-02 (`docs/process/`); không mục nào ghi DONE: còn thiếu UAT và
CTO/QA/Security signoff (điều kiện release của spec).

## Phát hiện chính

1. **Bản CAD web hiện tại không lưu được lên Cloud.** UbotBuild mở CAD với `?host=parent&ack=1` và đòi
   `cadcraft:ready {ack: true}` (`frontend/app/src/features/ubotcad-cloud/cad-host.ts:313`). Phần xác
   nhận lưu chỉ có ở `wip/cloud`; bản 0.10.8/0.10.9 gửi `{version}` nên màn sửa báo "Bản UbotCAD này
   chưa hỗ trợ lưu lên Cloud." và chỉ mở được chế độ xem. → đã gộp `wip/cloud` (đợt 1 bên dưới).
2. **Máy chủ Cloud nằm ngoài các repo truy cập được.** Không có mã, schema, transaction, GC, quota hay
   test phía máy chủ để đối chiếu. Hành vi máy chủ chỉ suy ra từ client (`client.ts`, `save.ts`,
   `lease.ts`) và hai kịch bản e2e (`frontend/app/e2e/cloud-api.mjs`, `specs/cloud.mjs`). Theo runbook
   (bước 1: "thiếu quyền truy cập → BLOCKED"), mọi hạng mục phía máy chủ là **BLOCKED**.
3. **Chưa có Drawing Package.** Cloud lưu từng tệp DWG/DXF độc lập. Kiểu `Dependency`/`DEPENDENCY_INVALID`
   có trong `types.ts` nhưng không chỗ nào dùng. Engine CAD có đủ mảnh (XREF, FONTS, STYLESMANAGER,
   preflight của UBPLOT) nhưng không có lệnh nào gom thành manifest. → đã thêm `package.manifest`
   (đợt 1), chỉ đọc, chưa nối vào giao thức host vì hợp đồng máy chủ chưa ký.
4. **Không có tenant trong giao thức.** `/me` trả `piSub`, không có `tenant_id`; `workspace_id` do client
   gửi. Cô lập tenant không kiểm được ở phía client (PENDING máy chủ).

## Ma trận S0 (04_S0_Audit.csv, phần UbotCAD)

Quyết định: KEEP (giữ), FIX (sửa), EXTEND (bổ sung), REPLACE (thay).

| Thành phần | Mã nguồn | Engine | Hiện trạng (bằng chứng) | Quyết định | Trạng thái |
|---|---|---|---|---|---|
| DWG | `crates/dwg` | acadrust 0.6.8 vendored (MPL-2.0), qua cầu DXF | Đọc/ghi 2000–2018; `wip/cloud` thêm báo cáo mất dữ liệu khi lưu (`dataNotSaved`, `entitiesNotSaved`) và từ chối ghi đè tệp gốc khi sẽ mất dữ liệu (`save_refuses_lossy_overwrite`) | KEEP + FIX (gộp) | TESTED |
| DXF | `crates/io` | tự viết | Đọc/ghi; dữ liệu chưa mô hình hoá đi vòng (`roundtrip_audit`) | KEEP | AUDITED |
| Xref | `cmd/blocks/xref/load.rs` | — | Lồng nhau, chặn vòng (canonical path), báo thiếu, đường dẫn tương đối theo thư mục bản vẽ. Thiếu: đồ thị lồng có cấu trúc, giới hạn trong thư mục gói, kiểm hoa/thường | EXTEND | IMPLEMENTED (`package.manifest`) |
| Font | `crates/fonts`, `cmd/fonts.rs` | SHX tự đọc, TTF hệ thống | Lệnh FONTS báo font thiếu/thay thế. Thiếu: big font, font nhúng trong MTEXT, băm tệp font, bảng ánh xạ theo gói (hiện là thiết lập toàn tiến trình) | EXTEND | AUDITED |
| Layer | `crates/doc/src/tables.rs` | — | Trạng thái lớp, LayerState, ghi đè lớp xref giữ qua lưu/mở | KEEP | AUDITED |
| Block | `crates/doc` | — | AUDIT `blockCycle`/`missingBlock`; `Block.units` của xref chỉ lưu, **không co giãn theo đơn vị** | FIX (cảnh báo `UNITS_MISMATCH` trong manifest) | IMPLEMENTED |
| Layout | `PageSetup` | — | Bảng nét in theo layout, preflight UBPLOT | KEEP | AUDITED |
| Plot | `crates/doc/src/plotstyle*`, UBPLOT | — | CTB/STB AutoCAD đọc được; bảng không có trong bản vẽ thì im lặng → manifest báo `PLOT_STYLE_MISSING` | EXTEND | IMPLEMENTED |
| Manifest | — | — | Chỉ có manifest của **bản in** (`PublishManifest`). Drawing Package: không có | EXTEND | IMPLEMENTED (đề xuất `ubotcad.drawing-package/0.1`) |
| Checkout | UbotBuild `lease.ts` + máy chủ | — | Lease 120 s, gia hạn 30 s, fencing token, chế độ chỉ xem, cướp quyền ở tab mới; conflict 409 → lưu nhánh riêng, không merge | KEEP (client) | AUDITED client · BLOCKED máy chủ |

## Đối chiếu từng yêu cầu của spec 03

| Yêu cầu | Hiện trạng | Trạng thái |
|---|---|---|
| S0: repo, SHA, engine, license | Bảng trên. License: workspace MIT OR Apache-2.0; acadrust MPL-2.0 (vendored, thay đổi ghi ở `third_party/acadrust/UBOTCAD-CHANGES.md`); craft-fonts OFL 1.1. Dịch vụ `ubotcad-cloud`: không đọc được | AUDITED · máy chủ BLOCKED |
| PI ID / tenant ACL, không lấy tenant từ client | Danh tính = cookie Drupal → `/me` → `piSub`; Apache xoá `X-Forwarded-User` (`deploy/apache/ubotbuild.conf:131-136`). Không có `tenant_id`; `workspace_id` do client gửi | PENDING máy chủ |
| Write có idempotency | `Idempotency-Key` ở POST workspaces/files/revisions/branches, khoá giữ nguyên khi thử lại (`save.ts:103-105`). Thiếu ở thành viên, lease; tạo nhánh dùng khoá mới mỗi lần bấm | AUDITED (gap client) |
| Expected version | `base_revision_id` + fencing token; 409 `BASE_REVISION_CHANGED`. Không có If-Match/ETag (`ETAG_MISMATCH` khai báo nhưng không dùng) | AUDITED |
| Checksum | SHA-256 cả tệp + từng chunk khi tải lên. Client **không** kiểm SHA khi tải bản về | AUDITED (gap client) |
| Transaction, không ghi đè im lặng | Client: ghi đè cần base + lease; conflict không bao giờ ghi đè. CAD: `wip/cloud` gửi `report` mất dữ liệu, máy chủ trả 422 `LOSSY_SAVE_REFUSED` khi report khác rỗng | TESTED (CAD) · BLOCKED máy chủ |
| Feature flag, migration, canary, rollback | Không có cờ riêng cho Cloud (chỉ `tool:ubotcad`); trang Kho bản vẽ không bọc `ToolGate` | NOT_STARTED |
| Drawing Package: manifest root + xref + đường dẫn tương đối + phụ thuộc + font + plot + hash + version + unit/CRS | `package.manifest` (đợt 1). CRS: engine không có mô hình GEODATA → `crs: null` | IMPLEMENTED (engine) |
| Phát hiện xref vòng / thiếu / path traversal / sai hoa-thường / tham chiếu xuyên quyền | Vòng, thiếu, traversal, hoa-thường, đường dẫn tuyệt đối: `package.manifest`. Xuyên quyền: cần ACL máy chủ | IMPLEMENTED · xuyên quyền BLOCKED |
| Publish gói nguyên tử | Không có API gói | BLOCKED (máy chủ) |
| Geometry integrity (entity, bounds, block transform, attribute, layer, font, xref, layout/plot) | COMPARE (một không gian, hash hình học), AUDIT, `drawing.inspect`. Không có "dấu vân tay" toàn bản vẽ; không có golden DWG thật (BLOCKED chờ DWG golden của LPC, như V6.3) | AUDITED · golden BLOCKED |
| Không tự merge DWG khi sửa offline | Không có chế độ offline; conflict → nhánh riêng, không merge | AUDITED |
| Lease + optimistic version | Có (client) | AUDITED |
| Chunk / resume / checksum | Có chunk + bỏ qua chunk đã nhận; resume không qua được tải lại trang | AUDITED |
| Viewport tile/LOD, lazy xref, cache; benchmark 10/50/200 MB | Không có benchmark Cloud | NOT_STARTED |
| NAS GC, invalidate gói phụ thuộc khi xref đổi | Không có | BLOCKED (máy chủ) |
| API manifest/checkout/commit/validate/versions/restore | Có: checkout (lease), commit (revisions), versions. Không có: manifest, validate, restore | BLOCKED (máy chủ) |

## Đợt 1 đã làm (nhánh `ubotcad/cloud-package`)

| Hạng mục | Thay đổi | Test |
|---|---|---|
| Gộp `wip/cloud` | 27 commit: lưu Cloud có xác nhận (`cadcraft:ready {ack}`, `cadcraft:save {id, report}`, `cadcraft:saved`), tiến trình/lỗi lưu Cloud trên giao diện, chặn lưu chồng khi lần trước chưa xong, đóng bản vẽ bỏ lần lưu chờ; báo mọi dữ liệu DWG không ghi được và từ chối ghi đè tệp gốc khi sẽ mất dữ liệu; lưu DWG trước 2004 bỏ colour book; ACAD_WIPEOUT_VARS; gạch chân MText; vns.shx; chế độ màu và độ dày nét của In nhanh theo hồ sơ in công ty | `save_pending_store`, `cloud_save_state`, `save_refuses_lossy_overwrite`, `dwg_save_real_writer`, `dwg_save_report`, `dropped_report`, `ubplot_dialog`… |
| Chỗ main đã làm khác (giữ main) | Đọc .ctb/.stb: giữ bộ đọc của main (`crates/doc/src/plotstyle/acad.rs`), bỏ bộ đọc trùng của nhánh (`crates/io/src/plot_style_file.rs`). Cạnh ellipse của hatch: acadrust 0.6.8 tự đổi đơn vị, bỏ `hatch_edges.rs` của nhánh để không đổi hai lần. `chhbg.shx`: giữ cách "đoán" chữ hoa của V6.5 (kiểm trên bản vẽ LPC) | test của main |
| In nhanh | Một hàng chọn màu duy nhất ở mục Xuất bản (Màu gốc / Đen trắng / Thang xám / Theo bảng nét in, khoá theo chính sách công ty, độ dày nét). Bỏ hàng "Màu in" trùng của V6.5, giữ ô "Trang cần in" | `ubplot_dialog` |
| `package.manifest` | Lệnh mới, chỉ đọc: tệp gốc (SHA-256 khi không có thay đổi chưa lưu), cây xref lồng có `packagePath` tương đối gốc gói, SHA-256, đơn vị; font, bảng nét in, ảnh; lỗi có mã + mức `info/warn/block` + mã QA | `package_manifest` (2 test), `cmd::package::tests` |

Mã lỗi của manifest: `XREF_MISSING` (UB003), `XREF_CIRCULAR` (UB004, block), `PATH_TRAVERSAL` (UB011,
block, không đọc tệp), `PATH_ABSOLUTE`, `PATH_CASE_MISMATCH`, `XREF_PATH_FALLBACK`, `XREF_UNRESOLVED`,
`XREF_UNREADABLE`, `XREF_TOO_DEEP`, `XREF_SCAN_LIMIT`, `UNITS_UNSET`, `UNITS_MISMATCH`, `FONT_MISSING`,
`PLOT_STYLE_MISSING`, `IMAGE_NOT_EMBEDDED`, `UNDERLAY_UNSUPPORTED`, `ROOT_UNSAVED`. `valid` = không có
lỗi mức block. Dùng từ dòng lệnh: `cadcraft-cli run root.dwg --cmd 'package.manifest {}'`.

### Kiểm tra (09/11, Windows MSVC, `-j 2`, `CARGO_INCREMENTAL=0`)

| Phạm vi | Kết quả |
|---|---|
| `cadcraft-engine` lib + test tích hợp liên quan (autosave, dwg_save_*, save_*, licence_gate, package_manifest, plot_styles, ubplot_*, xref, command_ids) | đạt |
| `cadcraft-dwg`, `cadcraft-io` | đạt |
| `cadcraft-fonts` lib + mọi test tích hợp | đạt; lib chạy song song 20/20 lần |
| `cadcraft-cli`: dwg_losses, skipped_records, cli, ubplot_cli | đạt |
| `cadcraft-ui-egui` lib (292, gồm i18n) + about_notices, browser_autosave, cloud_save_state, save_state, save_version, ubplot_dialog (36), ubplot_profile_ui, ui_settings_leave_dwg_alone | đạt |
| `cadcraft-web` `cargo check` wasm32 | sạch, không cảnh báo |
| `clippy --workspace --all-targets` (MSVC) | sạch |
| Chưa chạy | các test ui-egui khác (wgpu, rất nặng), test hình ảnh golden; ổ C chỉ còn ~45 GB |

Sửa khi gộp để test đạt:

- `chhbg.shx`: test của nhánh mong đợi TCVN3 ép chữ hoa; sửa theo cách V6.5 "đoán" (chuỗi không có
  ký tự TCVN3 nào thì giữ nguyên chữ thường, ví dụ `x/s`).
- Hai test font đăng ký font (`hostile_collections_never_panic`, `a_static_font_is_found_by_name_and_loaded_on_use`)
  xoá bộ font dự phòng mà test khác đang dùng; nay giữ khoá `ttf::test_lock()` như các test đổi cài đặt font.
- `split_panel_needs_explicit_click`: hàng chọn màu mới ở mục Xuất bản làm nút "Approve split" nằm dưới
  vùng cuộn ở màn 768 px; test cuộn tới nút trước khi bấm (người dùng cũng cuộn như vậy).
- i18n: bỏ dòng trùng "Black and white" (vi, uk) và "the plot style table file is too large" (vi, giữ câu
  của main); thêm bản dịch vi/uk cho `package.manifest`.

## Bộ QA (05_QA_Registry.csv, phần UbotCAD)

| ID | Tình huống | Kết quả mong đợi | Trạng thái |
|---|---|---|---|
| UB001 | DWG round trip | giữ hình học | PENDING — test tổng hợp có; thiếu fixture DWG thật + đối chiếu AutoCAD (BLOCKED chờ golden LPC) |
| UB002 | xref lồng | resolve được | TESTED (engine: `xref.rs`, `package_manifest`) |
| UB003 | xref thiếu | cảnh báo | TESTED (`package_manifest`) |
| UB004 | xref vòng | từ chối an toàn | TESTED (`package_manifest`, `xref.rs`) |
| UB005 | font tiếng Việt | hiển thị đúng | TESTED phần engine (TCVN3/VNI/vns.shx/chhbg); thiếu golden hình ảnh |
| UB006 | thuộc tính block | giữ nguyên | PENDING (round trip DXF có test; qua Cloud chưa chạy) |
| UB007 | layer state | giữ nguyên | PENDING (như UB006) |
| UB008 | in CTB | khớp golden | PENDING — thiếu CTB + PDF golden của LPC |
| UB009 | gói nguyên tử | phụ thuộc nhất quán | BLOCKED (API gói máy chủ) |
| UB010 | sửa offline | giữ các nhánh | BLOCKED — không có chế độ offline; conflict online đã giữ nhánh (`cad-host.test.ts`) |
| UB011 | path traversal | từ chối | TESTED (`package_manifest`, `cmd::package::tests`) |

## Còn lại / cần quyết định

- **Truy cập repo `ubotcad-cloud`** (hoặc tài liệu API thật): điều kiện để làm WP1 (hợp đồng + ADR) và mọi
  hạng mục máy chủ. Hợp đồng 06 vẫn `PROPOSED_VERIFY_AT_S0`; manifest `ubotcad.drawing-package/0.1` là
  đề xuất, chưa nối vào `cadcraft:save` cho đến khi CTO ký hợp đồng.
- Build CAD web từ nhánh này và cài vào UbotBuild để màn Kho bản vẽ lưu được (chờ duyệt, cùng quy trình
  build web tại máy của V5.8.1).
- Phía UbotBuild (client): khoá idempotency cho tạo nhánh/thành viên/lease, kiểm SHA khi tải bản về, cờ
  tính năng riêng cho Cloud, hiển thị `branch_of`.
- Golden DWG/CTB/PDF và AutoCAD tham chiếu của LPC cho UB001/UB005/UB008.
- Giấy phép (S0): hộp About vẫn ghi acadrust "used unmodified under the Mozilla Public License 2.0"
  (`crates/ui-egui/src/dialogs.rs:363`), trong khi main đã vendor và sửa acadrust (`third_party/acadrust`,
  `NOTICE`). MPL-2.0 §3.2(a) yêu cầu cho người nhận biết cách lấy mã nguồn **của bản đã sửa**. Cần quyết định
  câu chữ + nơi công bố mã nguồn các tệp acadrust đã sửa (câu này có bản dịch ở các gói ngôn ngữ). Chú thích
  mã `crates/dwg/src/lib.rs` đã sửa cho đúng.
