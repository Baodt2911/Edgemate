# Ổn định

| ID | Yêu cầu | Trạng thái | Xác minh |
|---|---|---|---|
| RELIABILITY-1 | Nút bấm KHÔNG ĐƯỢC giữ con trỏ khi nhấn chuột; trước khi gỡ/ẩn phần tử đang focus PHẢI chuyển focus sang phần tử an toàn đang hiện. | Đạt | `npm run test:focus`, `src/lib/focus.test.ts` |
| RELIABILITY-2 | Rail và Cài đặt PHẢI giữ focus ở container `tabindex="-1"`, không ở nút (không hiện viền focus sau khi bấm chuột). | Đạt | `EDGE_CASE=rail npm run test:focus` |
| RELIABILITY-3 | KHÔNG ĐƯỢC xoá vùng chọn tài liệu khi một ô nhập đang focus. | Đạt | `src/lib/focus.test.ts` |
| RELIABILITY-4 | Mỗi lớp phủ mới PHẢI có một ca trong `scripts/webkit-focus.js`. | Đạt | `npm run test:focus` |
| RELIABILITY-5 | Renderer chết PHẢI được nạp lại một lần rồi chờ lần hiện kế tiếp; bản nháp PHẢI khôi phục từ RAM của Rust; KHÔNG ĐƯỢC phát lại lượt gửi. | Đạt | `npm run test:restore`, `cargo test --lib recovery::` |
| RELIABILITY-6 | Người ghi cũ (epoch hết hạn) PHẢI bị từ chối khi ghi bản nháp. | Đạt | `cargo test --lib recovery::`, `src/lib/recovery.test.ts` |
| RELIABILITY-7 | 100 chu kỳ ẩn/hiện/đổi agent/model liên tiếp KHÔNG ĐƯỢC làm WebKit sập. | Đạt | `npm run test:stress` |
| RELIABILITY-8 | Điều hướng của webview chỉ được phép tới trang của ứng dụng (bản debug thêm `localhost:1420`). | Đạt | `cargo test --lib shell::` |
