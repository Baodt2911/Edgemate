# Lịch sử

| ID | Yêu cầu | Trạng thái | Xác minh |
|---|---|---|---|
| HISTORY-1 | Hội thoại PHẢI lưu trong SQLite (`history.sqlite`) do Rust ghi; webview KHÔNG ĐƯỢC ghi trực tiếp. | Đạt | `cargo test --lib history::`, `recorder::` |
| HISTORY-2 | Danh sách PHẢI nhóm theo ngày, lọc theo agent bằng chip không xuống dòng ở 320 px, và có hàng chat gần đây. | Đạt | `src/lib/conversations.test.ts`, `EDGE_CASE=list npm run test:focus`, `EDGE_WIDTH=320 npm run test:webkit` |
| HISTORY-3 | Mở lại chat PHẢI hiện đủ tin và cho hỏi tiếp; hỏi tiếp bằng agent khác PHẢI mang ngữ cảnh cũ (handoff) tối đa 16k token / 64 KB, kết quả lệnh cắt ở 2.000 ký tự. | Đạt | `cargo test --lib handoff::` |
| HISTORY-4 | `/resume` PHẢI cho chọn và tiếp tục phiên cũ của agent đang chọn. | Đạt | `src/lib/autocomplete.test.ts` |
| HISTORY-5 | Xoá chat PHẢI xoá hẳn khỏi SQLite và KHÔNG ĐƯỢC hiện lại sau khi phục hồi renderer. | Đạt | `cargo test --lib history::`, `recovery::` |
| HISTORY-6 | Danh sách dài PHẢI nạp thêm khi cuộn (`hasMore`), không treo giao diện. | Đạt | `src/components/History.test.ts` |
