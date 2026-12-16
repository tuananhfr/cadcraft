# PI CAD Audit Delta 15/12/2026 — phần UbotCAD (đợt 1, 16/12/2026)

Nguồn: `UbotCAD_PI_CAD_Audit_Delta_LPC_20261215.md` (biên bản rà soát chéo PI CAD × UbotStructure ×
UbotSlab × PI Core, mục D01–D10 và E2E-01…20) và sơ đồ luồng người dùng gửi kèm:
PI Core + PI Agent → PI CAD (đọc, vẽ hình học) / PI Kết cấu (mô hình, tính toán) / PI Sàn (hệ sàn)
→ phương án kết cấu có nguồn gốc → PI CAD dựng bản vẽ thật (Preview → Duyệt → Vẽ → Kiểm tra →
Lưu DWG) → UbotCheck + kỹ sư LPC.

Chưa có tệp T2.dwg, hồ sơ kết cấu gốc và trace của lượt chat trên ảnh, nên mọi ca E2E vẫn
**NOT_RUN**. Kiểm thử dưới đây chạy trên bản vẽ dựng lại theo số trên ảnh (trục 1-2-3 cách 8160,
A-B cách 4630), không phải T2 thật.

## RCA lượt chat T2 (theo mã nguồn, chưa có trace)

| Nhánh cây RCA (§4) | Bằng chứng trong mã | Kết luận |
|---|---|---|
| (ii) discovery rỗng | pi-core `apps/gateway/src/runtime/panel-tools.ts` `PANEL_DRAFTER_TOOLS`: chat PI CAD (giao thức ≥ 4) chỉ có `cad_*`, `project_*`, `knowledge_*`; không có `delegate`, `ubb_structure`, `ubotbuild_flatslab_result`. Đội `ustr-`/`uslab-` chỉ dùng được trong panel UbotStructure/UbotSlab (`delegate-targets.ts` `PANEL_SUBAGENT_PREFIXES`). | Câu "panel chưa có công cụ tính chịu lực" là **đúng sự thật**. Lỗi là không có CTA, không có task chuyển sang PI Kết cấu/PI Sàn: thuộc pi-core (D01, D02, D08). |
| (v) thiếu dữ liệu đầu vào | UbotCAD `drawing.detect` chỉ đọc tường, trục, phòng; **không đọc cột** của bản vẽ người dùng tự vẽ. `drawing.basis_extract` chỉ có cột do `arch.apply` vẽ (có thẻ). | Trợ lý không có cách đo nhịp và cột trên DWG, nên lấy 8,16 m / 4,63 m từ lời chat (D03). **Đã sửa ở đợt này.** |

## Đợt 1 — phần UbotCAD

| Mục | Việc đã làm | Mã | Test |
|---|---|---|---|
| D03 | `drawing.detect kinds: [columns]`: cột người dùng tự vẽ (hình chữ nhật/tròn 150–1500 mm trên lớp COT, CỘT, COL, COLS, COLUMN, hoặc tô SOLID trên lớp bất kỳ; vùng tô SOLID trên lớp cột) và cột `arch.apply` vẽ. Mỗi cột: tâm, kích thước theo trục của nó, góc xoay, lớp, trục đứng (`["B","2"]`), `fingerprint`, `filled`, `duplicate` (hai nét chồng). Kèm `spans` (tâm đến tâm giữa các cột cạnh nhau trên mỗi trục), `axisSpacing` (khoảng cách trục), `units`, `mmPerUnit`, `frame: world`, `geometryHash`. Chỉ đọc, không sửa bản vẽ. | `crates/engine/src/cmd/arch/detect/columns.rs`, `detect.rs` | `arch_structural_concept::columns_are_read…`, `spans_are_measured_on_the_drawing…`, `the_reading_hash_holds_until_a_column_moves` |
| D06 | `arch.apply keep: [handles]`: đối tượng phải giữ nguyên tuyệt đối (cột bảo vệ). Lô nào làm đổi/xoá một đối tượng giữ thì bị từ chối cả lô (`KEEP_CHANGED`), bản vẽ như cũ. Handle không có trong bản vẽ bị từ chối trước khi vẽ. | `crates/engine/src/cmd/arch.rs` `kept` | `a_batch_that_would_move_a_kept_column_is_refused_whole` |
| D06 / §4 bước 4(B) | Phương án sơ bộ **không kích thước**: `beam {concept: true, path}` = một đường tim nét đứt trên lớp `S-CONCEPT`, chữ "DẦM SƠ BỘ"; `slab {concept: true, boundary}` = viền ô sàn + chữ "Ô SÀN SƠ BỘ". Từ chối `width/depth/mark/top`, `thickness/top` (không bịa tiết diện, chiều dày). Kết quả mỗi op có `engineering: CONCEPT_ONLY`. Cả lô một bước Undo. Dầm/sàn sơ bộ không được đọc như dầm/sàn thật (mặt cắt, thống kê bỏ qua). | `beam.rs`, `slab.rs`, `layers.rs` (`Role::Concept`) | `a_concept_layout_keeps_the_columns_and_claims_no_size`, `concept_members_refuse_a_size` |
| D07 | `drawing.check` BEAM_UNSUPPORTED tính cả cột người dùng tự vẽ (trước chỉ cột có thẻ) và kiểm cả dầm sơ bộ. Mô tả lệnh ghi rõ: chỉ kiểm hình học/trình bày, báo sạch không phải kiểm tra kết cấu. Công tắc "Tự kiểm tra sau mỗi lượt vẽ" trong panel có chú thích: chỉ kiểm hình học, không thay kỹ sư kiểm kết cấu. | `check/structure.rs`, `check.rs`, `assistant/panel.rs` | `a_concept_beam_on_nothing_is_found_and_a_beam_on_a_users_column_is_not` |

## Đợt 2 — mặt bằng sàn phẳng từ kết quả PI Sàn (16/12/2026)

| Phía | Việc đã làm | Mã | Test |
|---|---|---|---|
| UbotCAD | `schedule kind: flatslab` (chỉ qua `cad_schedule`): bảng "BẢNG CỐT THÉP DẢI SÀN PHẲNG", mỗi dải một dòng: h, bề rộng, thép trên, thép dưới, kiểm tra trên/dưới đúng như UbotBuild trả, số ô sàn vẽ theo dải. `slab {mark}`: ô sàn lấy chiều dày từ dòng của bảng, ghi chữ "SÀN <dải> h=<h>"; chưa có bảng, dải không có trong bảng, hay vừa `mark` vừa `thickness` đều bị từ chối. | `ops.rs`, `calc_schedule.rs`, `slab.rs` | `a_flat_slab_takes_its_thickness_from_the_calculations_schedule`, `a_slab_mark_needs_its_row_and_no_second_thickness` |
| pi-core (`9b1323bd2`) | `cad_query mode columns`; `cad_apply keep`; `beam/slab concept`; `slab mark`; `cad_schedule kind flatslab` đọc job sàn phẳng UbotSlab đã xong bằng quyền UbotBuild của chính người dùng (job đang chạy, lỗi, hay tệp SAFE đã có bản mới → không có dòng nào, báo lý do và bảo mở PI Sàn tính lại). Chat PI CAD gắn dự án UbotBuild có thêm `ubotbuild_flatslab_result` (chỉ đọc). Hướng dẫn PI CAD: đọc cột → `keep` → chưa có kết quả tính thì chỉ vẽ sơ bộ không kích thước, nói rõ lý do + bảo mở PI Sàn; "ok" chỉ trả lời câu hỏi gần nhất. | `cad.ts`, `cad-ops.ts`, `cad-schedule.ts`, `cad-drafting-guide.ts`, `cad-schedule-port.ts`, `ubotbuild-port.ts`, `panel-tools.ts`, `session-hub.ts` | `cad-schedule-port.test.ts` (4 ca mới), `cad.test.ts`, `cad-ops.test.ts`, `cad-schedule.test.ts` |

Không vẽ: mũ cột/drop panel, ranh giới dải, vị trí thép trên mặt bằng — kết quả UbotSlab không có dữ
liệu này (chỉ có danh sách dải và thép). Mã job PI Sàn do người dùng đưa (UbotBuild chưa có API
liệt kê job sàn).

Preview → Duyệt → Vẽ dùng cơ chế có sẵn: Live Draft (bản nháp chờ người dùng duyệt, `runner/draft.rs`),
`expectedRevision` (giao thức 6, `revision_conflict`) và lô `arch.apply` một bước Undo.

## Chưa làm (không thuộc UbotCAD hoặc cần quyết định)

| Mục | Chủ | Việc |
|---|---|---|
| D01, D02, D08 | pi-core | Đã làm phần sàn phẳng (đợt 2). Còn: nút/CTA mở PI Kết cấu/PI Sàn kèm task tự tạo (hiện chỉ là lời hướng dẫn trong chat), nhập kết quả dầm/cột từ UbotStructure. |
| D04, D05 | UbotStructure/UbotSlab + kỹ sư LPC | DesignBrief, profile tính sơ bộ đã kiểm định. Chưa có profile được duyệt thì số liệu vẫn BLOCKED (§6). |
| D09, D10, E2E | QA LPC | Chạy E2E-01…20 trên bản cài thật với T2.dwg và một sàn lưu trữ, có kỹ sư kết cấu ký. |
