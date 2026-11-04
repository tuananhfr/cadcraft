# Definition of Done (V6.3 GOV-08)

Một tính năng chỉ được coi là xong khi cả 12 điều kiện dưới đây đều PASS và có bằng chứng.
Thiếu một điều kiện thì mục đó ở trạng thái `BLOCKED` hoặc lùi về trạng thái trước
([status-workflow.md](status-workflow.md)).

| # | Điều kiện | Bằng chứng |
|---|---|---|
| 1 | **Code**: mã nằm trong MR, không có `todo!`/`unimplemented!`/mock trong mã chạy thật | Liên kết MR |
| 2 | **Execution**: chạy được luồng nghiệp vụ thật từ giao diện và từ lệnh (command/JSON) | Video hoặc ảnh chụp, lệnh đã chạy |
| 3 | **Params**: tham số được kiểm tra; sai tham số trả lỗi rõ ràng, không làm hỏng bản vẽ | Test đầu vào sai |
| 4 | **Exceptions**: lỗi giữa chừng không để lại thay đổi dở dang và không panic | Test lỗi chèn vào |
| 5 | **Compatibility**: DWG/DXF đọc và ghi đúng phiên bản; điều gì không giữ được thì có báo | Test round-trip |
| 6 | **Fidelity**: hình học, chữ, nét in đúng so với bản gốc hoặc AutoCAD | DWG diff hoặc ảnh so sánh |
| 7 | **Undo**: một thao tác là một bước Undo; Undo/Redo trả đúng trạng thái | Test Undo/Redo |
| 8 | **Performance**: không chậm hơn ngưỡng đã thống nhất trên máy chuẩn | Số đo P50/P95/P99 trước và sau |
| 9 | **Security**: không vượt sandbox; giới hạn tài nguyên cho dữ liệu từ ngoài | Test thù địch |
| 10 | **Roundtrip**: lưu, mở lại, kết quả giữ nguyên | Test save/reopen |
| 11 | **UAT**: người dùng nghiệp vụ đã duyệt trên dữ liệu thật | Biên bản UAT |
| 12 | **Release**: có ghi chú phát hành, cách rollback, Release Owner phê duyệt | Ghi chú phát hành, commit triển khai |

Mẫu MR (`.gitlab/merge_request_templates/Default.md`) có sẵn danh sách này để đánh dấu.
