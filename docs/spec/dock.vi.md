# Dock

| ID | Yêu cầu | Trạng thái | Xác minh |
|---|---|---|---|
| DOCK-1 | Dock PHẢI nằm sát mép phải màn hình chính, cao hết vùng làm việc, và giữ chỗ (strut) để cửa sổ khác không bị che. | Đạt | `npm run test:resize` |
| DOCK-2 | Độ rộng PHẢI nằm trong khoảng 320 px đến nửa chiều rộng màn hình chính, tính bằng px logic; giá trị ngoài khoảng bị kẹp. | Đạt | `cargo test --lib config::`, `cargo test --lib dock::` |
| DOCK-3 | Kéo dải 6 px ở mép trái PHẢI đổi độ rộng; strut và kính chỉ tính lại khi thả chuột; bấm đúp về 420 px; độ rộng được nhớ. | Đạt | `npm run test:resize`, `npm run test:resize` |
| DOCK-4 | Nút `»` ở đầu header PHẢI thu dock thành thanh dọc rộng 52 px (rail), có nút mở rộng, nút `+` và nút lịch sử; độ rộng đã lưu KHÔNG ĐƯỢC bị đổi khi thu. | Đạt | `npm run test:rail`, `EDGE_CASE=rail npm run test:focus` |
| DOCK-5 | Khi thu gọn, kéo mép trái KHÔNG ĐƯỢC làm độ rộng xuống dưới 52 px hay lưu 52 px làm độ rộng. | Đạt | `npm run test:rail` (kéo về 52) |
| DOCK-6 | Mở dock (phím tắt, tray, `--toggle`) PHẢI luôn mở đầy đủ, kể cả khi đang thu gọn; ẩn dock PHẢI xoá trạng thái thu gọn. | Đạt | `cargo test --lib dock::`, `src/components/Dock.history.test.ts`, `npm run test:rail` |
| DOCK-7 | Khi hiện dock, cửa sổ PHẢI có đúng kích thước trước khi được map; KHÔNG ĐƯỢC thấy khung nhỏ rồi mới giãn ra. | Đạt | `npm run test:rail` (theo dõi bề rộng cửa sổ lúc hiện) |
| DOCK-8 | Trên Linux, gợi ý kích thước tối thiểu của cửa sổ PHẢI cố định bằng bề rộng rail (trình quản lý cửa sổ đọc bất đồng bộ). | Đạt | `npm run test:rail` dưới metacity |
| DOCK-9 | Phím tắt toàn cục (mặc định `Ctrl+Alt+A`) và `edgemate --toggle` PHẢI mở/ẩn dock; ẩn dock KHÔNG ĐƯỢC dừng lượt đang chạy. | Đạt | `npm run test:webkit` (hide/show) |
| DOCK-10 | Thanh kính (glass) PHẢI theo nền sau dock và cập nhật lại khi độ rộng đổi; không có kính thì dùng nền đặc. | Đạt | `src/lib/glass.test.ts` |
| DOCK-11 | Windows: dock PHẢI là AppBar giữ chỗ ở mép phải; thứ tự `show()` PHẢI đặt kích thước trước khi hiện. | Chưa chạy | `docs/testing/hardware-checklist.md` |
| DOCK-12 | macOS: dock PHẢI là panel nổi sát mép phải, không chiếm Dock/menu bar. | Chưa chạy | `docs/testing/hardware-checklist.md` |
