# Sản phẩm

Edgemate là ô chat dán vào mép phải màn hình, điều khiển các agent CLI đã cài sẵn trên máy (`claude`, `codex`, `agy`).

| ID | Yêu cầu | Trạng thái | Xác minh |
|---|---|---|---|
| PRODUCT-1 | Edgemate PHẢI chỉ điều khiển CLI của người dùng đã cài và đăng nhập; KHÔNG ĐƯỢC tự cài CLI hay giữ khoá API/mật khẩu của người dùng. | Đạt | README mục Privacy; `cargo test --test docs` |
| PRODUCT-2 | Agent PHẢI chạy với quyền tự động hoàn toàn trong thư mục làm việc đã chọn, và README PHẢI nói rõ điều này. | Đạt | README mục Agent permissions; `cargo test --test docs` |
| PRODUCT-3 | Edgemate KHÔNG ĐƯỢC gửi dữ liệu ra ngoài ngoài những gì CLI của người dùng tự gửi; không telemetry. | Chưa chạy | Chỉ kiểm bằng đọc code; chưa có kiểm tra tự động chặn kết nối mạng |
| PRODUCT-4 | Linux X11 là nền tảng được xác minh; Windows và macOS PHẢI build được trong CI. | Đạt | Workflow CI 3 hệ điều hành, `scripts/check-workflows.py` |
| PRODUCT-5 | Windows (AppBar) và macOS (panel nổi) PHẢI hoạt động như Linux về hành vi dock. | Chưa chạy | `docs/testing/hardware-checklist.md` |
| PRODUCT-6 | Giao diện PHẢI có đủ tiếng Việt và tiếng Anh cho mọi chuỗi. | Đạt | `src/lib/i18n.test.ts` |
| PRODUCT-7 | Khi rảnh (dock ẩn, không có lượt chạy) Edgemate PHẢI gần như không dùng CPU. | Chưa chạy | Chưa có phép đo CPU; `npm run test:stress` chỉ kiểm ổn định |
| PRODUCT-8 | Ngoài phạm vi: nhiều màn hình (chỉ màn hình chính), Wayland gốc, dock mép trái/trên/dưới, plugin bên thứ ba, đồng bộ đám mây. | Đạt | Không có mã cho các mục này |
