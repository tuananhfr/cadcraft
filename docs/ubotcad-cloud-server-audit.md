# UbotCAD Cloud (máy chủ) — S0 audit, 09/11/2026

Phần bổ sung cho `cc-cloud/docs/ubotcad-cloud-s0-audit.md`: các mục phía máy chủ ở đó ghi BLOCKED vì lúc ấy chưa có
quyền vào repo. Nay đã clone được repo; báo cáo này chỉ dựa vào đọc mã. **Không build, không chạy test** (theo ràng buộc:
ổ C còn khoảng 45 GB, RAM đang chật; repo cũng ghi rõ cargo không chạy trên máy Windows, chỉ chạy qua Docker
`scripts/test.sh`). Vì vậy không mục nào được ghi TESTED; mọi kết luận về hành vi đều ở mức "mã nói vậy", trạng thái
AUDITED. Điều gì không kiểm được ghi **PENDING**, không suy đoán.

Nguồn yêu cầu: spec 03 (`03_UbotCAD_Distributed_Cloud.txt`), quy tắc nền tảng chung của spec 02, các phụ lục
`04_S0_Audit.csv`, `05_QA_Registry.csv` (UB001–UB011), `06_Shared_Contracts.json` (`PROPOSED_VERIFY_AT_S0`),
`07_AI_Agent_Runbook.md`.

## 1. Gốc đối chiếu

| Mục | Giá trị |
|---|---|
| Repo | `git@gitlab.com:lpcteam/ubotcad-cloud.git`, clone mới tại `C:\project\erpcons-workspace\ubotcad-cloud` |
| HEAD | `main` = `origin/main` = **a08f33b62bd10bb8f5563bfda5fd66a586b8ec68** (29/10/2026 18:11 +0700, Tuan Anh PHAM, "fix(core): final review fixes - listFiles, request replay, audit rows, stale publish error"). 24 commit, tất cả trong ngày 29/10 |
| Stack | Rust edition 2024, `rust-version 1.99`; axum 0.8.9, tokio 1.54, sqlx 0.8.6 (Postgres 17), reqwest 0.13 (rustls), tower-http 0.7, sha2, uuid v7 (`Cargo.toml:84-117`). Workspace 6 crate: `apps/server` (binary `ubotcad-cloud`), `crates/api` (HTTP), `crates/cloud` (nghiệp vụ, phân quyền), `crates/db` (sqlx + migration), `crates/identity` (phiên UbotBuild), `crates/storage` (kho đối tượng trên filesystem, địa chỉ theo nội dung) |
| Nguồn gốc mã | Khung chép từ `erpcons-office-server` a231262 (cùng chủ), có dòng đánh dấu đầu tệp và bảng ở `NOTICE.md:1-45` |
| Giấy phép | **Không có tệp LICENSE, không có trường `license` trong Cargo.toml nào.** `deny.toml:170-184` chỉ cho phép phụ thuộc giấy phép dễ dãi (MIT/Apache/BSD/ISC/Zlib/Unicode/BSL/CDLA-Permissive-2.0), cấm copyleft. `cargo deny` chưa chạy trong audit này → PENDING |
| Triển khai | `Dockerfile` (musl tĩnh, distroless, chạy không phải root), `docker-compose.dev.yml`, `deploy/ubotcad-cloud.service.example` (systemd, ProtectSystem=strict). Vhost Apache nằm ở ubot-build: `deploy/apache/ubotbuild.conf:109-118` và `ubotbuild.com-le-ssl.conf:103-112` proxy `/cad-api/v1/` → `http://127.0.0.1:8096/api/v1/`, `LimitRequestBody 16 MiB`, xoá `X-Forwarded-User`. Dịch vụ đã chạy trên production hay chưa: **PENDING** (không vào được máy chủ) |
| Hợp đồng / ADR | `docs/openapi.yaml` (0.2.0) và `docs/authz_matrix.csv` có trong repo. README và CLAUDE.md nói bộ hợp đồng G1 gốc (ADR-0001…0010, DDL, authz) nằm ở `ubot-build/docs/ubotcad-cloud/` (local, git-excluded) — **thư mục này không có trên máy** (`C:\project\ubot-build*` đều không có). Nội dung các ADR được mã viện dẫn (0002, 0003, 0004, 0005, 0007, 0009, 0010): **PENDING** |
| Client đối chiếu | ubot-build `origin/main` **a7afa09a2** (đọc bằng `git show`, không đụng worktree đang có thay đổi), thư mục `frontend/app/src/features/ubotcad-cloud/` |
| Manifest đề xuất | cc-cloud nhánh `ubotcad/cloud-package` 21df8dd, `crates/engine/src/cmd/package.rs` (`ubotcad.drawing-package/0.1`) |
| Test | 143 test khai báo (đếm `#[test]`/`#[tokio::test]`): api 95 (revisions 20, workspaces 14, uploads 12, reviews 12, break_glass 12, leases 8, auth 8, comments 6, errors 2, health 1), cloud/authz_matrix 4, db 6, storage 12, identity 12, server config 7 + jobs 7. **Chưa chạy** → PENDING. Lưu ý: test cần DB **tự bỏ qua và vẫn PASS** khi thiếu `TEST_DATABASE_URL` (`crates/db/src/testing.rs:21-25`, `crates/api/tests/api/support.rs:53`) |

## 2. Hiện trạng máy chủ (tóm tắt)

- **Định danh**: mỗi request phát lại cookie Drupal tới UbotBuild `GET /api/v1/me` (`crates/identity/src/ubb_session.rs:127-156`),
  không theo redirect (`:89`), cache kết luận 60 s theo SHA-256 cookie (`cache.rs`), một lần gọi `/me` cho một loạt
  request (`single_flight.rs`). Bắt buộc tài khoản nối PI: `identity_provider == "pi"` và có `pi_sub`, nếu không trả
  403 `PI_LINK_REQUIRED` (`ubb_session.rs:168-171`). Principal = `ubb:<uid>` (`:173`). Mọi request không phải GET/HEAD
  phải có `X-CSRF-Token` khớp token của `/me`, so sánh thời gian hằng (`crates/api/src/auth.rs:30,59-69`).
- **Tenant**: lấy từ cấu hình máy chủ `CLOUD_STAGING_TENANT_ID` (`apps/server/src/config.rs:48`, `ubb_session.rs:179`),
  không bao giờ từ client. Chỉ có **một tenant staging** (ADR-0003); `tenant.pi_org_id` để NULL (`0001_g1.sql:6`).
  Mọi bảng thuộc tenant có `tenant_id` và FK ghép `(tenant_id, id)` (`0001_g1.sql:1-2, 53, 81-82, 101-102, 132, 155-156`).
  Người ngoài / tenant khác luôn nhận 404 (`crates/cloud/src/authorize.rs:40`).
- **Phân quyền**: 8 vai trò, ma trận ở `authorize.rs:54-70` khớp `docs/authz_matrix.csv`; AI_AGENT bị từ chối mọi
  thao tác (`authorize.rs:57-59`); break-glass chỉ đọc, có audit (`break_glass.rs`).
- **Lưu một bản vẽ**: `POST /files` (initUpload, Idempotency-Key, kiểm quyền, tên/định dạng theo đuôi, kích thước, quota)
  → `PUT /uploads/{id}/chunks/{i}` (kiểm độ dài + SHA-256 từng chunk, ghi tạm + fsync + rename) → `POST /files/{id}/revisions`
  (Idempotency-Key; ghép chunk vào kho theo SHA-256 cả tệp; trong **một transaction**: nhận khoá idempotency, kiểm lại quyền,
  khoá phiên upload, khoá lease + fencing token, khoá dòng `cad_file`, so `base_revision_id` với head, từ chối
  `LOSSY_SAVE_REFUSED` khi `save_report` có mất dữ liệu, kiểm `dependencies`, ghi revision bất biến, dời head, ghi audit)
  (`crates/cloud/src/revisions.rs:229-350`). Trả 202 `SERVER_RECEIVED` + `job_id`; job nền đọc lại toàn bộ đối tượng,
  băm lại, rồi đánh dấu `DURABLE_CONFIRMED` + ghi bảng `manifest` (`crates/cloud/src/jobs.rs:63-129`,
  `crates/db/src/jobs.rs:266-300`).
- **Xung đột**: base cũ → 409 `BASE_REVISION_CHANGED` kèm `current_revision_id`; client dùng lại upload đã ghép để
  `POST /files/{id}/branches` tạo **tệp mới** `"<tên> (nhánh yyyy-mm-dd hh:mm).dwg"`, `branch_of` = tệp gốc
  (`crates/cloud/src/branches.rs:40-134`). Không có mã merge nào.
- **Lease**: một dòng/tệp, TTL 120 s, gia hạn, nhả, fencing token chỉ tăng (trigger `0001_g1.sql:136-143`); lấy lại lease ở
  tab mới làm tab cũ mất quyền (`leases.rs:72-109`); đổi/xoá thành viên thu hồi lease ngay (`members.rs:149,189`).
- **Xref**: bảng `dependency(revision_id, xref_path) → target_file_id + pinned_revision_id + status`
  (`0001_g1.sql:145-157`), nằm ngoài DWG. Commit kiểm: đường dẫn không rỗng, không trùng, không tự trỏ chính mình, revision
  ghim thuộc tệp sống cùng tenant, người commit là thành viên đọc được kho đích (`revisions.rs:195-225`).
- **Review/publish**: approver người thật, không phải người nộp, gắn vào đúng `content_sha256`; publish chỉ khi head vẫn là
  revision đã duyệt; job PUBLISH đổi `cad_file.state = PUBLISHED` (`reviews.rs:108-345`, `db/src/reviews.rs:160-176`).
- **Dọn dẹp**: mỗi 30 s chạy job + hết hạn lease + hết hạn phiên upload; mỗi giờ quét đối tượng **không còn dòng
  `storage_object` nào trỏ tới**, đủ 10 phút tuổi, dưới advisory lock cùng khoá với lúc ghép (`apps/server/src/jobs.rs:129-169`,
  `crates/cloud/src/maintenance.rs:42-112`). Không có đường nào xoá `storage_object`/revision.

## 3. Bảng quyết định KEEP / FIX / EXTEND / REPLACE

Trạng thái theo GOV-02: AUDITED = đã đọc mã, chưa chạy. Không mục nào DONE/TESTED.

### 3.1 Điều kiện chung (spec 03 + 02)

| # | Yêu cầu | Hiện trạng (bằng chứng) | Quyết định | Trạng thái |
|---|---|---|---|---|
| S01 | Định danh PI ID dùng chung | Phát lại cookie tới `/me`, bắt buộc nối PI (`ubb_session.rs:127-182`), CSRF (`auth.rs:30,59-69`), không theo redirect (`:89`). Thu hồi vai trò/đăng xuất chỉ có hiệu lực sau TTL 60 s (README "Not yet") | KEEP | AUDITED |
| S02 | Không lấy tenant từ client | Tenant từ env (`config.rs:48` → `ubb_session.rs:179`); `workspace_id` client gửi chỉ là khoá tra cứu, luôn lọc kèm `actor.tenant_id` (vd. `db/src/revisions.rs:72`, `db/src/members.rs:39`) | KEEP | AUDITED |
| S03 | Cô lập tenant ở tầng dữ liệu | FK ghép `(tenant_id, id)` trên mọi bảng con (`0001_g1.sql:1-2…`); 404 cho người ngoài (`authorize.rs:40`); test `outsiders_and_other_tenants_get_404_on_revisions_and_branches` (`tests/api/revisions.rs:978`) | KEEP | AUDITED (test chưa chạy) |
| S04 | Tenant theo tổ chức PI (đa tenant thật) | Chỉ một tenant staging, `pi_org_id` NULL (`0001_g1.sql:6`); `/me` không có org. Mọi người dùng UbotBuild đã nối PI chung một tenant, tìm người (`/principals`) trong cả tenant này | EXTEND (chờ PI đưa org vào phiên) | AUDITED · phụ thuộc PI PENDING |
| S05 | ACL theo vai trò | `authorize.rs:37-70` khớp `docs/authz_matrix.csv`; các ô POLICY/SCOPE/ALLOWLIST của ma trận được làm "chặt" (vd. OWNER commit = cho phép, AI_AGENT = từ chối hết) | KEEP | AUDITED |
| S06 | Idempotency trên các write chính | `Idempotency-Key` 16–128 ký tự bắt buộc (`crates/api/src/extract.rs:75-90`) ở createWorkspace, initUpload, commitRevision, createBranch, publish; khoá + hash request lưu **trong cùng transaction** với thay đổi (`crates/cloud/src/idempotency.rs:18-102`, `migrations/0005_request_replay.sql`); dùng lại khoá cho body khác → 400. Test `e_a_replayed_idempotency_key_returns_the_first_response`, `twin_requests_with_one_key_commit_once` (`tests/api/revisions.rs:508,538`) | KEEP | AUDITED |
| S07 | "Mọi write có idempotency" | **Thiếu** ở `comments::create` (`crates/cloud/src/comments.rs:82`), `shares::create` (`shares.rs:49`), `reviews::create`, `reviews::decide`, `leases::acquire/renew/release`. Thử lại comment/share/review sau mất mạng tạo bản ghi trùng (lease và setMember tự bất biến nên ít rủi ro) | FIX | AUDITED |
| S08 | Thứ tự kiểm quyền khi phát lại khoá | Phát lại khoá trả kết quả cũ **trước khi kiểm quyền** (`revisions.rs:240`, `branches.rs:48`, `uploads.rs:144`, `workspaces.rs:69`, `reviews.rs:258`): người đã bị rút quyền vẫn nhận lại id cũ. Rò rỉ nhỏ (chỉ id), nhưng trái quy tắc "kiểm lại ACL" | FIX | AUDITED |
| S09 | Expected version | `base_revision_id` so dưới `SELECT … FOR UPDATE` (`revisions.rs:301-309`), lease + fencing kiểm trong cùng transaction và giữ khoá dòng (`leases.rs:165-176`, `revisions.rs:293-300`), fencing không giảm (trigger). Không dùng If-Match/ETag; hợp đồng 06 `base_version` ↔ `base_revision_id` | KEEP | AUDITED |
| S10 | Checksum khi ghi | SHA-256 từng chunk (`uploads.rs:259-261`), so `content_sha256` của commit với phiên (`revisions.rs:127-131`), kho từ chối khi nội dung ghép không khớp (`uploads.rs:372-376`, `put_failure` `:428-435`), job đọc lại và băm lần nữa (`jobs.rs:115-129`) | KEEP | AUDITED |
| S11 | Checksum khi đọc | `GET …/content` trả `Digest: sha-256=<base64>`, hỗ trợ Range (`crates/api/src/routes/revisions.rs:93-157`). Client **không** kiểm (`client.ts:133-138`) — gap phía client, đã ghi ở audit client | KEEP (máy chủ) | AUDITED |
| S12 | Transaction | Commit, branch, initUpload, workspace, review, publish: mỗi thao tác một transaction, audit ghi cùng transaction (`revisions.rs:268-349`) | KEEP | AUDITED |
| S13 | Không ghi đè im lặng | Base cũ → 409, không last-write-wins; nhánh thành tệp mới (`branches.rs`); `LOSSY_SAVE_REFUSED` khi ghi đè bản đã có mà `save_report` báo mất (`revisions.rs:310-312`, `save_report.rs:523-525`). Revision bất biến bằng trigger (`0001_g1.sql:108-120`) | KEEP | AUDITED |
| S14 | Nhánh giữ đủ thông tin | `BranchRequest` không có `save_report`/`dependencies` (`branches.rs:20-24`); revision nhánh ghi cứng `save_report "{}"` (`:125`) → **báo cáo mất dữ liệu DWG của lần lưu bị xung đột bị bỏ**. Job BRANCH được tạo (`:79`) nhưng `job_id` **không trả về** (phản hồi là `CadFile`), nên client không chờ được xác nhận bền vững của nhánh; `Job.kind` trong openapi/TS không có `BRANCH` | FIX | AUDITED |
| S15 | Chỉ ACK khi bền vững (spec 02) | 202 `SERVER_RECEIVED`, client chỉ báo "đã lưu" khi job `SUCCEEDED` (`save.ts:78-95`). Nhưng head đã dời sang revision chưa xác nhận ngay trong transaction commit (`revisions.rs:334`), người khác có thể lấy lease/tải bản đó trước khi job xác nhận. Chỉ một bản (FS, `storage_refs = {primary}`), `REPLICATED` không bao giờ đạt | EXTEND (bản sao/NAS; cân nhắc chỉ dời head sau xác nhận) | AUDITED |
| S16 | Audit / security review | Chỉ ghi dòng `result = 'OK'`; giá trị `DENIED`/`ERROR` có trong CHECK (`0001_g1.sql:228`) nhưng không chỗ nào ghi (grep `"DENIED"` trong `crates/*/src`: 0 kết quả) → không có vết các lần bị từ chối | FIX | AUDITED |
| S17 | Feature flag | Không có cờ nào ở máy chủ (cũng không có ở client theo audit client) | EXTEND | AUDITED |
| S18 | Migration tương thích ngược | Chỉ thêm (ADR-0007, `CLAUDE.md`), nhúng `sqlx::migrate!`, chạy lúc khởi động (`main.rs:35`); 6 migration 0001–0006 | KEEP | AUDITED |
| S19 | Canary / rollback | Không có tài liệu rollback/canary; chỉ có systemd mẫu. Migration chỉ-thêm giúp quay về binary cũ, nhưng chưa ghi thành quy trình | EXTEND | AUDITED |
| S20 | Quota / rate-limit | Quota theo tenant, mặc định 0 = không giới hạn (`config.rs:14,58`, `uploads.rs:159-165`); không có rate-limit theo user/IP | EXTEND | AUDITED |
| S21 | Bằng chứng kiểm thử | 143 test khai báo, chưa chạy ở audit này. Test cần DB im lặng PASS khi thiếu `TEST_DATABASE_URL` (`db/src/testing.rs:21-25`) → CI có thể "xanh" mà không chạy gì | FIX (bắt buộc DB khi CI) | PENDING kết quả |
| S22 | License | Thiếu khai báo giấy phép của chính repo (S0 yêu cầu xác minh license) | FIX | AUDITED |
| S23 | Nguồn hợp đồng duy nhất | `docs/openapi.yaml:1` ghi "Not implemented" (đã cũ); README/CLAUDE.md trỏ tới bản gốc ở ubot-build `docs/ubotcad-cloud/` không tồn tại trên máy → hai bản (hoặc mất bản gốc) | FIX | AUDITED · ADR PENDING |
| S24 | Triển khai | Dockerfile/systemd/Apache đủ cho một máy; trạng thái production PENDING | KEEP | AUDITED · prod PENDING |
| S25 | AI Agent chỉ trong phạm vi | Mọi hành động `AI_AGENT` bị từ chối (`authorize.rs:57-59`); bảng principal cho phép `agent:` nhưng chưa có đường tạo | KEEP | AUDITED |
| S26 | Hợp đồng 06: `actor_id` | Máy chủ dùng `ubb:<uid>` làm khoá principal (ADR-0002), PI `sub` chỉ là cột phụ (`0001_g1.sql:13-21`). 06 đề xuất `actor_id` dùng chung giữa sản phẩm → cần CTO chốt dùng uid UbotBuild hay PI sub | PENDING (quyết định WP1) | — |
| S27 | Hợp đồng 06: `device_id`, sự kiện | Không có `device_id`. Sự kiện 06: `VERSION_COMMITTED` ≈ audit `revision.commit`; `CONFLICT_DETECTED`, `QUOTA_EXCEEDED`, `REPLICA_VERIFIED` không có; WebSocket `EventEnvelope` chỉ khai báo trong openapi (`openapi.yaml:793-808`), chưa làm (README "Not yet") | EXTEND | AUDITED |
| S28 | Kho lưu chung giữa tenant | `storage_object` không có `tenant_id`, `UNIQUE(location, sha256)` (`0001_g1.sql:56-66`): cùng nội dung ở hai tenant dùng chung một blob. Không lộ qua API (luôn phải tải đủ byte), nhưng sẽ vướng khi mã hoá theo tenant (cột `key_ref`, ADR-0010) | PENDING (ADR-0010) | — |

### 3.2 Drawing Package, xref, GC, API logic (spec 03)

| # | Yêu cầu | Hiện trạng (bằng chứng) | Quyết định | Trạng thái |
|---|---|---|---|---|
| P01 | Đầu ra là Drawing Package, không chỉ từng DWG | Không có thực thể package. Đơn vị là `cad_file` + `revision`. Bảng tên `manifest` (`0001_g1.sql:251-259`) thực ra là **bản ghi bền vững** (sha, `storage_refs`, `durable_at`), không phải manifest bản vẽ → trùng tên với `ubotcad.drawing-package` | EXTEND (bảng/endpoint mới, đặt tên khác để khỏi nhầm) | AUDITED |
| P02 | Manifest lưu root, xref, đường dẫn tương đối, phụ thuộc, font, plot, hash, version, unit/CRS | Chỉ có cạnh xref `xref_path → target_file_id + pinned_revision_id` (`0001_g1.sql:145-157`). Không lưu font mapping, plot asset, ảnh, đơn vị, CRS, `valid`, danh sách lỗi. Định dạng CTB/STB/SHX/TTF được nhận như tệp riêng (`uploads.rs:19`) nhưng không nối với bản vẽ nào | EXTEND | AUDITED |
| P03 | Kiểm phụ thuộc cơ bản | Rỗng/trùng/tự trỏ/không thuộc tệp/không đọc được → 422 `DEPENDENCY_INVALID` (`revisions.rs:195-225`); test `dependencies_must_pin_a_readable_revision_of_another_file` (`tests/api/revisions.rs:557-647`) | KEEP | AUDITED |
| P04 | Path traversal / đường dẫn tuyệt đối / sai hoa-thường (UB011) | Máy chủ coi `xref_path` là chuỗi nhãn, không chuẩn hoá. Test **khẳng định chấp nhận** `"..\\xref\\grid.dwg"` với status `OK` (`tests/api/revisions.rs:577-595`). Kho lưu theo SHA nên không có traversal trên đĩa, nhưng khác với manifest client (chặn `PATH_TRAVERSAL` mức `block`) | FIX (thêm `package_path` chuẩn hoá + kiểm; giữ `xref_path` nguyên văn) — cần chốt hợp đồng | AUDITED |
| P05 | Xref vòng (UB004) | Ở mức revision không thể vòng (revision ghim phải có trước). Ở mức **tệp** thì có thể: A@r2 ghim B@r1, sau đó B@r2 ghim A@r2 → mở mới nhất sẽ vòng. Không có kiểm | EXTEND | AUDITED |
| P06 | Xref thiếu (UB003) / tham chiếu xuyên quyền / invalidate khi xref đổi | `status` luôn là `OK` mặc định khi ghi (`db/src/revisions.rs:152-172`), không chỗ nào đặt `STALE`/`MISSING`/`FORBIDDEN` (grep). Quyền chỉ kiểm của **người commit**; người đọc sau không có quyền ở kho đích vẫn thấy `OK`. Đích chuyển head hay bị TRASHED không làm gì | EXTEND (tính status lúc đọc) | AUDITED |
| P07 | Revision ghim phải bền vững | `check_dependencies` không kiểm `durability` của `pinned_revision_id` → có thể ghim bản `SERVER_RECEIVED` chưa xác nhận | FIX | AUDITED |
| P08 | Publish package nguyên tử (UB009) | Publish là của **một review → một tệp** (`reviews.rs:252-345`); không xem phụ thuộc của revision đó (bền vững? đã duyệt? còn trỏ head?). Không có commit nhiều tệp trong một transaction: một gói N tệp = N commit riêng | EXTEND | AUDITED |
| P09 | Không tự merge DWG; giữ nhánh, so sánh, duyệt tay (UB010) | Không có mã merge; xung đột → nhánh (`branches.rs`), test `g_a_branch_keeps_an_edit_on_an_old_base_as_a_new_file` (`tests/api/revisions.rs:738`). Chưa có chế độ offline (spec 02 "offline branch") và chưa có API so sánh | KEEP (phần online) | AUDITED |
| P10 | Checkout/lease + optimistic version | Như S09; test `b_a_later_commit_needs_the_live_lease`, `h_of_two_concurrent_commits_on_one_lease_exactly_one_is_accepted` (`tests/api/revisions.rs:356,814`), `tests/api/leases.rs` (8 test) | KEEP | AUDITED |
| P11 | Chunk / checksum | Như S10; chunk lặp lại là no-op khi cùng nội dung (`uploads.rs:264-276`), test `tests/api/uploads.rs` (12) | KEEP | AUDITED |
| P12 | Resume | Phiên upload mới luôn `received_chunks: []` (`uploads.rs:202-208`); không có `GET /uploads/{id}` để hỏi chunk đã nhận. Resume chỉ được khi client gửi lại đúng Idempotency-Key cũ, mà client sinh khoá mới mỗi lần lưu (`save.ts:104-105`) → tải lại trang là tải lại từ đầu | EXTEND | AUDITED |
| P13 | Viewport tile/LOD, lazy xref, cache, benchmark 10/50/200 MB | Range có, nhưng nhảy tới vị trí bằng cách **đọc rồi bỏ** byte đầu (`routes/revisions.rs:125-134`) → đọc một đoạn cuối tệp 200 MB phải đọc 200 MB. Không có tile/LOD/cache, không có benchmark. Giới hạn: tệp 512 MiB (`config.rs:12`), mỗi request qua Apache 16 MiB, chunk 8 MiB | EXTEND | AUDITED · benchmark PENDING |
| P14 | GC không xoá asset đang được tham chiếu | Chỉ xoá blob không còn dòng `storage_object` trỏ tới, khoá chung với lúc ghép, đủ 10 phút (`maintenance.rs:42-112`); không có đường xoá `storage_object`/revision nên mọi thứ đã commit không bao giờ bị GC. Test `apps/server/tests/jobs.rs` (7) | KEEP | AUDITED |
| P15 | GC theo retention / legal hold / dry-run (spec 02) | Không có retention, cột `workspace.legal_hold` (`0001_g1.sql:38`) không được dùng, không dry-run, không thùng rác → hiện tại "không bao giờ xoá" (an toàn nhưng không có vòng đời) | EXTEND | AUDITED |
| P16 | API `cad/packages/manifest` | Không có | EXTEND | AUDITED |
| P17 | API `checkout` | `POST/DELETE /files/{id}/leases`, `POST …/leases/renew` | KEEP | AUDITED |
| P18 | API `commit` | `POST /files` + chunk + `POST /files/{id}/revisions` (+ `branches`) | KEEP | AUDITED |
| P19 | API `validate` | Không có (kiểm chỉ chạy bên trong commit) | EXTEND | AUDITED |
| P20 | API `versions` | `GET /files/{id}/revisions`, `GET …/revisions/{rid}`, `…/content` | KEEP | AUDITED |
| P21 | API `restore` (P0 "restore package đầy đủ") | Không có. Chỉ làm được ở client: tải bản cũ rồi commit lại như bản mới (gửi lại toàn bộ byte, mất phụ thuộc ghim) | EXTEND | AUDITED |
| P22 | Hình học (entity, bounds, block, attribute, layer, font, layout/plot) | Máy chủ không đọc DWG: lưu byte nguyên vẹn, đã băm. Phần máy chủ của UB001/UB006/UB007 là **giữ nguyên byte** (S10/S11). Kiểm hình học thuộc engine + golden LPC (BLOCKED ở audit client) | KEEP (phần máy chủ) | AUDITED |

### 3.3 Ma trận S0 (04_S0_Audit.csv) — phần máy chủ của các dòng UbotCAD

| Thành phần | repo_path (máy chủ) | Hiện trạng | Quyết định | Bằng chứng |
|---|---|---|---|---|
| DWG | `crates/cloud/src/uploads.rs`, `revisions.rs` | Byte nguyên vẹn, định dạng theo đuôi tên, `save_report` ADR-0005 + `LOSSY_SAVE_REFUSED` | KEEP | `uploads.rs:120-132`, `revisions.rs:310-312`, `save_report.rs` |
| DXF | như trên | như DWG | KEEP | như trên |
| Xref | `crates/cloud/src/revisions.rs`, bảng `dependency` | Cạnh ghim revision; thiếu status, vòng mức tệp, kiểm đường dẫn | EXTEND (+ FIX P04/P07) | `0001_g1.sql:145-157`, `revisions.rs:195-225` |
| font | — | Nhận SHX/TTF như tệp; không có ánh xạ font theo bản vẽ | EXTEND | `uploads.rs:19` |
| layer | — | Không áp dụng ở máy chủ (byte nguyên vẹn) | KEEP | P22 |
| block | — | như layer | KEEP | P22 |
| layout | — | như layer | KEEP | P22 |
| plot | — | Nhận CTB/STB như tệp; không nối với layout/bản vẽ | EXTEND | `uploads.rs:19` |
| manifest | bảng `manifest` (bền vững) | Không có manifest Drawing Package; trùng tên | EXTEND | `0001_g1.sql:251-259`, `db/src/jobs.rs:282-292` |
| checkout | `crates/cloud/src/leases.rs` | Lease + fencing + thu hồi khi đổi quyền | KEEP | `leases.rs:72-176`, `members.rs:149,189` |

### 3.4 Đếm

Tính trên 50 dòng của 3.1 + 3.2 (28 + 22); bảng 3.3 là cách nhìn khác của cùng các dòng, không đếm lại.

| Quyết định | Số | Dòng |
|---|---|---|
| KEEP | 22 | S01, S02, S03, S05, S06, S09, S10, S11, S12, S13, S18, S24, S25, P03, P09, P10, P11, P14, P17, P18, P20, P22 |
| FIX | 9 | S07, S08, S14, S16, S21, S22, S23, P04, P07 |
| EXTEND | 17 | S04, S15, S17, S19, S20, S27, P01, P02, P05, P06, P08, P12, P13, P15, P16, P19, P21 |
| REPLACE | 0 | Không thành phần nào cần thay: lõi lưu/lease/idempotency/tenant đúng hướng spec; thiếu là thiếu tầng package bên trên |
| PENDING (quyết định) | 2 | S26 (`actor_id`), S28 (blob chung giữa tenant / ADR-0010) |

## 4. Lệch hợp đồng: máy chủ ↔ client ubot-build ↔ manifest `ubotcad.drawing-package/0.1`

| # | Điểm | Máy chủ | Client ubot-build (a7afa09a2) | Manifest (cc-cloud 21df8dd) | Hệ quả |
|---|---|---|---|---|---|
| C1 | Tiền tố đường dẫn | `/api/v1` (`crates/api/src/lib.rs:92`) | `/cad-api/v1` (`client.ts:21`), Vite đổi `/cad-api`→`/api` (`vite.config.ts:69-72`), Apache ProxyPass tương ứng | — | Khớp |
| C2 | Phụ thuộc khi commit | Nhận `dependencies[]` | **Không gửi** (`save.ts:138-146`) | Có cây xref nhưng theo đường dẫn tệp, không có id Cloud | Tính năng phụ thuộc của máy chủ chưa từng được dùng thật |
| C3 | Khoá của xref | `xref_path` (nguyên văn trong DWG) → `target_file_id` + `pinned_revision_id` | — | `storedPath` + `packagePath` (tương đối gốc gói) + `sha256` + `bytes` + `units`; không có id Cloud | Cần bước "phân giải" packagePath → file_id/revision_id (ở client hay máy chủ: chưa chốt) |
| C4 | Đường dẫn vượt gốc gói | Chấp nhận `..\\` (test `revisions.rs:577-595`) | — | `PATH_TRAVERSAL` mức `block`, `valid=false` | Mâu thuẫn trực tiếp UB011: phải chốt máy chủ kiểm `package_path` |
| C5 | Kiểu tên trường | snake_case | snake_case | camelCase (`storedPath`, `packagePath`, `plotStyles`, `bigFont`…) | Phải chốt một kiểu trước WP1 |
| C6 | Font / plot / ảnh / đơn vị / CRS / `issues` / `valid` | Không có chỗ lưu | — | Có (`crs` = null) | Máy chủ cần bảng/JSON cho manifest |
| C7 | Tên "manifest" | Bảng `manifest` = bản ghi bền vững | — | Manifest gói bản vẽ | Đặt tên mới (vd. `drawing_package`, `package_manifest`) |
| C8 | Nhánh | `BranchRequest {base_revision_id, upload_session_id, content_sha256}`; trả `CadFile` không có `job_id` | Gửi đúng 3 trường (`cad-host.ts:296-300`), khoá idempotency mới mỗi lần (`client.ts:115` khi không truyền khoá) | — | Nhánh mất `save_report`; không chờ xác nhận bền vững; bấm lại sau lỗi mạng có thể tạo 2 nhánh |
| C9 | `Job.kind` | Có thể là `BRANCH` (`db/src/jobs.rs:241`) | `'COMMIT' \| 'PUBLISH'` (`types.ts:145`) | — | openapi (`openapi.yaml:788`) và TS thiếu `BRANCH` |
| C10 | Lỗi của job | `error: ErrorBody` suy ra từ state (`routes/jobs.rs:27-37`) | Đọc `job.error.code` (`save.ts:67-76`) | — | Khớp |
| C11 | Checksum khi tải về | `Digest` + `sha256` của revision | Không kiểm (`client.ts:133-138`) | `root.sha256` khi bản vẽ không có thay đổi chưa lưu | Không phát hiện được hỏng dữ liệu trên đường về |
| C12 | Báo cáo mất dữ liệu | `save_report` (5 nhóm), `LOSSY_SAVE_REFUSED` | Gửi `report` từ CAD (`cad-host.ts:281-283`) | `issues` mức `block` | Chưa có mã lỗi cho "gói không hợp lệ" — dùng lại `DEPENDENCY_INVALID` hay thêm mã mới: chưa chốt |
| C13 | Hợp đồng 06 | `tenant_id` (máy chủ), `file_id`, `revision_id`, `base_revision_id`, `sha256/content_sha256`, `Idempotency-Key`, `ubb:<uid>` | như máy chủ | — | `document_id`/`version_id`/`base_version`/`content_hash` ánh xạ được 1-1; `actor_id` (S26) và `device_id` (S27) chưa có |
| C14 | Định dạng tải lên | 8 định dạng | Chỉ DWG/DXF/DWT (`upload-file.ts:7`) | Liệt kê font/CTB cần trong gói | Gói cần tải được font/CTB, client hiện chặn |

## 5. QA UB001–UB011: phần máy chủ

| ID | Phần máy chủ hiện có | Trạng thái máy chủ |
|---|---|---|
| UB001 | Byte nguyên vẹn: SHA chunk + cả tệp + đọc lại (`a_first_commit_is_accepted_then_confirmed_durable`, `f_content_streams_whole_or_by_range_with_its_digest`) | AUDITED (test chưa chạy); hình học: BLOCKED golden LPC |
| UB002 | Ghim xref theo revision; lồng nhau chỉ gián tiếp qua phụ thuộc của revision ghim; không có API trả cả đồ thị | NOT_STARTED |
| UB003 | `MISSING` không bao giờ được đặt | NOT_STARTED |
| UB004 | Không kiểm vòng mức tệp | NOT_STARTED |
| UB005 | Không áp dụng (font hiển thị ở engine); máy chủ chưa lưu ánh xạ font | — |
| UB006 / UB007 | Byte nguyên vẹn như UB001 | AUDITED (phần byte) |
| UB008 | Không áp dụng (in ở engine); CTB chưa nối với gói | — |
| UB009 | Không có commit/publish gói | NOT_STARTED |
| UB010 | Xung đột online → nhánh (test `g_a_branch…`); offline chưa có; nhánh mất `save_report` (S14) | AUDITED (online) |
| UB011 | Máy chủ chấp nhận `..\\` (C4) | NOT_STARTED (trái kỳ vọng) |

## 6. Đề xuất đợt 1 phía máy chủ (nhỏ, an toàn trước)

Nguyên tắc: mỗi mục một PR riêng; migration chỉ-thêm; hành vi mới làm thay đổi kết quả với client cũ đặt sau cờ env
(mặc định tắt) cho tới khi client ubot-build cập nhật; chạy `bash scripts/test.sh` (Docker) — **không chạy trên máy này
khi ổ C/RAM còn chật**. Theo runbook bước 3, các mục đánh dấu ✱ đổi hợp đồng nên cần CTO ký (WP1) trước khi gộp.

| Thứ tự | Việc | Tệp chính | Migration | Cờ | QA / yêu cầu |
|---|---|---|---|---|---|
| 1 | Test cần DB phải **thất bại** khi CI đặt `REQUIRE_TEST_DB=1` mà thiếu `TEST_DATABASE_URL` (giữ bỏ qua khi chạy tay) | `crates/db/src/testing.rs`, `crates/api/tests/api/support.rs`, `scripts/test.sh` | — | — | S21; bằng chứng cho mọi QA |
| 2 | Khai báo giấy phép repo (`license` trong `[workspace.package]` + tệp LICENSE theo quyết định của LPC) và chạy `cargo deny check` trong `scripts/test.sh` | `Cargo.toml`, `scripts/test.sh` | — | — | S22 (S0 license). Câu chữ giấy phép: cần LPC quyết |
| 3 | Kiểm lại quyền trước khi trả kết quả phát lại khoá idempotency | `crates/cloud/src/revisions.rs:240`, `branches.rs:48`, `uploads.rs:144`, `workspaces.rs:69`, `reviews.rs:258` | — | — | S08 |
| 4 | Ghi audit `DENIED` cho các write bị từ chối (commit, branch, lease, publish, member, share) — không ghi tên tệp/nội dung | `crates/cloud/src/revisions.rs` (`audit_ok` → thêm `audit_denied`), `crates/db/src/audit.rs` | — | — | S16 (security review) |
| 5 | Revision ghim trong `dependencies` phải `DURABLE_CONFIRMED`/`REPLICATED` | `revisions.rs:195-225`, `db/src/revisions.rs:175-190` | — | `CLOUD_REQUIRE_DURABLE_PINS` | P07 · UB009 (một phần) |
| 6 | Tính `status` phụ thuộc **lúc đọc** (`getRevision`/`listRevisions`): `MISSING` (đích không còn ACTIVE/PUBLISHED), `FORBIDDEN` (người đọc không đọc được kho đích), `STALE` (head đích ≠ revision ghim); giữ cột lưu như hiện tại | `revisions.rs:366-401` (`with_dependencies`), `db/src/revisions.rs` | — | — (chỉ đổi giá trị đã có trong enum) | P06 · **UB003**, "invalidate khi xref đổi", tham chiếu xuyên quyền |
| 7 | Chặn xref vòng mức tệp lúc commit: duyệt đồ thị từ các revision ghim (giới hạn độ sâu/số nút như engine), gặp lại `file_id` đang commit → 422 `DEPENDENCY_INVALID` | `revisions.rs:195-225`, truy vấn đệ quy trong `db/src/revisions.rs` | — | `CLOUD_DEPENDENCY_CYCLE_CHECK` | P05 · **UB004**, UB002 (duyệt lồng) |
| 8 | Nhánh giữ đủ: `BranchRequest` thêm tuỳ chọn `save_report` (+ `dependencies`), lưu như commit; phản hồi thêm `job_id` (trường bổ sung, client cũ bỏ qua); openapi + `Job.kind` thêm `BRANCH`; ubot-build: gửi report, chờ job, giữ một khoá idempotency cho một lần bấm | `branches.rs:20-134`, `docs/openapi.yaml:309-333,788`; client `cad-host.ts:289-305`, `types.ts:135-147` | — | — (thêm trường, tương thích ngược) | S14 · **UB010**, P0 "không mất dữ liệu im lặng" |
| 9 | Idempotency-Key **tuỳ chọn** cho `comments.create`, `shares.create`, `reviews.create` (có khoá → dùng `request_replay`; bắt buộc ở đợt sau khi client gửi) | `crates/api/src/routes/comments.rs:37`, `shares.rs:7`, `reviews.rs:11`; `crates/cloud/src/comments.rs:82`, `shares.rs:49`, `reviews.rs:108` | — | — | S07 |
| 10 | ✱ Publish chỉ khi mọi phụ thuộc của revision đã duyệt `OK` (bền vững, đọc được, không `STALE` trừ khi người duyệt chấp nhận) | `reviews.rs:252-301`, `run_publish` `:304-345` | — | `CLOUD_PUBLISH_CHECKS_DEPENDENCIES` | P08 · **UB009** (một phần, trước khi có API gói) |
| 11 | ✱ Kiểm đường dẫn: thêm trường tuỳ chọn `package_path` cho mỗi phụ thuộc (giữ `xref_path` nguyên văn); máy chủ chuẩn hoá giống `package_path()` của engine (`package.rs:83-110`): từ chối tuyệt đối/ổ đĩa/UNC/URL, `..` vượt gốc, phần tử rỗng; báo trùng khi chỉ khác hoa/thường. Đổi test `revisions.rs:577-595` cho khớp quyết định | `revisions.rs:36-42,195-225`; migration `0007_dependency_package_path.sql` (`ALTER TABLE dependency ADD COLUMN package_path TEXT`) | 0007 (chỉ thêm, nullable) | `CLOUD_DEPENDENCY_PATH_CHECK` | P04 · **UB011**, UB003 (đường dẫn không phân giải) |
| 12 | ✱ `POST /files/{id}/revisions/{rid}/restore` (Idempotency-Key, `base_revision_id`, fencing token): tạo revision mới trỏ **cùng** `storage_object_id` và chép phụ thuộc ghim, không tải lại byte; kiểm như commit | `crates/api/src/lib.rs`, route + `crates/cloud/src/revisions.rs` | — | `CLOUD_RESTORE_ENABLED` | P21 · P0 "restore package đầy đủ", UB009 |

Để sang đợt 2 (cần WP1 ký hợp đồng gói trước, không nên làm khi hợp đồng còn `PROPOSED_VERIFY_AT_S0`):
thực thể gói + lưu manifest `ubotcad.drawing-package` (chốt kiểu tên trường C5, tên bảng C7); `POST …/validate`;
commit nhiều tệp nguyên tử; `GET /uploads/{id}` để resume (P12); Range không đọc bỏ (P13) + benchmark 10/50/200 MB;
rate-limit; sự kiện WebSocket/`dependency.invalidated`; tenant theo tổ chức PI (S04, chờ PI); retention/legal hold/
dry-run GC (P15); bản sao/NAS (S15); runbook canary/rollback (S19).

Phía client ubot-build (không thuộc repo này, ghi để đồng bộ): gửi `dependencies` khi CAD có xref (C2), kiểm `Digest`
khi tải về (C11), nhánh gửi report + chờ job + giữ khoá (C8), cho tải font/CTB khi gói cần (C14).

## 7. Vướng mắc chính

1. **Máy chủ chưa có Drawing Package**: chỉ có cạnh xref từng tệp, không lưu manifest, không có validate/restore/commit
   gói/publish gói. UB009 không thể PASS ở đợt 1; đợt 1 chỉ dựng nền (status, vòng, ghim bền vững, chặn publish, restore).
2. **Mâu thuẫn hợp đồng về đường dẫn xref (UB011)**: máy chủ chủ ý chấp nhận `..\\` (có test), manifest chặn ở mức
   `block`. Cần CTO chốt `xref_path` (nguyên văn) và `package_path` (chuẩn hoá) trước khi sửa.
3. **Client chưa gửi phụ thuộc** và bản CAD web đang chạy chưa có `ack` (audit client) → toàn bộ nhánh phụ thuộc phía
   máy chủ chưa từng chạy thật.
4. **Một tenant staging**; `/me` không có tổ chức PI; `actor_id`/`device_id` của hợp đồng 06 chưa khớp. Cô lập đa tenant
   thật phụ thuộc PI.
5. **Không kiểm chứng được**: bộ ADR/hợp đồng gốc (`ubot-build/docs/ubotcad-cloud/`) không có trên máy; test chưa chạy
   (và có thể PASS rỗng khi thiếu DB); trạng thái production của dịch vụ; `cargo deny`.
6. Thiếu cờ tính năng, canary/rollback, rate-limit; audit chỉ ghi thành công; repo chưa khai báo giấy phép.
