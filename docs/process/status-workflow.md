# Trạng thái công việc (V6.3 GOV-02)

Mỗi hạng mục (ticket, mục trong báo cáo đối chiếu) có đúng một trạng thái dưới đây. Không dùng
"DONE" chung chung: một mục chỉ xong khi đã `RELEASED`.

| Trạng thái | Nghĩa | Điều kiện để chuyển sang |
|---|---|---|
| `NOT_STARTED` | Chưa ai xem | — |
| `AUDITED` | Đã đối chiếu với mã, biết có gì và thiếu gì (đường dẫn, hàm) | Có ghi chép nguồn (repo/nhánh/commit/module/hàm) |
| `DESIGNED` | Đã có thiết kế: đầu vào, thuật toán, đầu ra, lỗi, test | Task contract đủ các mục (mẫu `.gitlab/issue_templates/Task contract.md`) |
| `IMPLEMENTED` | Có mã chạy thật trên nhánh, không mock và không stub trả success | MR mở, CI xanh |
| `TESTED` | Có test tự động: happy path, đầu vào sai, biên, lưu/mở lại, Undo/Redo khi liên quan | Test chạy trong `cargo xtask ci` (hoặc e2e) và được nêu tên trong MR |
| `UAT_APPROVED` | Người dùng nghiệp vụ (KTS, KS kết cấu, MEP, dự toán, CAD Manager) đã duyệt trên dữ liệu thật | Có biên bản ký |
| `RELEASED` | Đã phát hành (web hoặc bản cài), có ghi chú phát hành và cách rollback | Release Owner phê duyệt |
| `BLOCKED` | Chờ thứ nằm ngoài nhóm phát triển: dữ liệu, giấy phép, quyết định | Ghi rõ chờ gì, chờ ai |

Quy tắc:
- Thiếu bằng chứng của trạng thái hiện tại thì lùi về trạng thái trước (GOV-05).
- Một mục chỉ có giao diện (nút, menu, hộp thoại, thông báo thành công) mà không chạy được luồng
  thật thì tối đa là `AUDITED`.
- Báo cáo đối chiếu (`docs/ubotcad-*-audit.md`) dùng đúng các trạng thái này.
