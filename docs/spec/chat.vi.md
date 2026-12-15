# Khung chat

| ID | Yêu cầu | Trạng thái | Xác minh |
|---|---|---|---|
| CHAT-1 | Gửi tin PHẢI cuộn xuống cuối; nếu gửi bị từ chối PHẢI trả vị trí đọc cũ. | Đạt | `src/components/Dock.history.test.ts`, `npm run test:webkit` |
| CHAT-2 | Nút Dừng (hình vuông to, căn giữa) PHẢI dừng lượt trong 5 giây; câu đang gõ dở KHÔNG ĐƯỢC mất. | Đạt | `EDGE_CASE=stream npm run test:focus` |
| CHAT-3 | Đính ảnh tối đa 10 ảnh, mỗi ảnh tối đa 5 MB; vượt giới hạn PHẢI báo lỗi rõ, KHÔNG ĐƯỢC gửi âm thầm bỏ ảnh. | Đạt | `src/lib/attachments.test.ts` |
| CHAT-4 | Gõ `/`, `$`, `@` PHẢI gợi ý lệnh, skill và tệp của agent đang chọn (gồm `/resume`). | Đạt | `src/lib/autocomplete.test.ts` |
| CHAT-5 | Mỗi câu trả lời PHẢI có nhãn gồm biểu tượng agent và tên model (mờ). | Đạt | `src/components/Message.test.ts` |
| CHAT-6 | Đổi agent giữa chừng PHẢI hiện một dòng mảnh "Đã chuyển sang …"; các dòng đổi liên tiếp PHẢI gộp thành một. | Đạt | `src/lib/chatStore.test.ts`, `npm run test:webkit` (đúng 8 dòng chuyển) |
| CHAT-7 | Không đổi agent được khi đang có lượt chạy; nút bị mờ kèm gợi ý. | Đạt | `src/components/SwitchAgent.test.ts` |
| CHAT-8 | Vòng context PHẢI hiện `used/window` của (chat, agent) đang mở; xám khi chưa có số; vàng từ 70%, đỏ từ 85%. | Đạt | `src/lib/quota.test.ts`, `cargo test --lib agent::`, `cargo test --test provider_fake` |
| CHAT-9 | Vòng quota PHẢI hiện khung hiệu lực cao nhất của agent; khung hết hạn KHÔNG ĐƯỢC tính vào màu; agy không báo quota thì ẩn vòng. | Đạt | `src/lib/quota.test.ts` |
| CHAT-10 | Hết quota PHẢI hiện dải cảnh báo đóng được và nút "Dùng agent khác" mở bộ chọn model (không phải menu nhỏ); chọn xong KHÔNG ĐƯỢC tự gửi. | Đạt | `EDGE_CASE=quota npm run test:focus` |
| CHAT-11 | Lỗi của lượt PHẢI hiện bằng chuỗi đã dịch theo mã lỗi, KHÔNG ĐƯỢC hiện chuỗi lỗi thô của CLI. | Đạt | `src/lib/chatStore.test.ts` |
| CHAT-12 | Chat 500 tin PHẢI vẫn cuộn và gõ mượt, không mất tin. | Đạt | `npm run test:long` |
