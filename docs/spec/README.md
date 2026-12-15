# Đặc tả sản phẩm Edgemate

Đây là **đặc tả của chính dự án**: Edgemate PHẢI làm gì, hiện đã đạt tới đâu và kiểm bằng gì. Khác với spec/plan của superpowers (file làm việc cục bộ trong `.superpowers/`, không commit), thư mục này được commit và là nguồn sự thật về hành vi hiện tại.

## Cách dùng

- Đọc theo vùng: mỗi vùng một file `<vùng>.vi.md`. Muốn biết dock làm gì thì đọc `dock.vi.md`.
- Đổi hành vi thì sửa dòng yêu cầu **trong cùng thay đổi** (cùng PR/commit với code). Spec mô tả hiện tại, không ghi lịch sử, không số đợt/kế hoạch.
- Spec/plan của superpowers chỉ là đầu vào để viết lại ở đây; không trích dẫn chúng từ file trong thư mục này.

## Các vùng

| File | Vùng |
|---|---|
| `product.vi.md` | Mục tiêu, ngoài phạm vi, nền tảng, riêng tư |
| `dock.vi.md` | Cửa sổ dock: vị trí, độ rộng, thu gọn, ẩn/hiện, phím tắt toàn cục |
| `chat.vi.md` | Khung chat: gửi, dừng, ảnh, gợi ý `/ $ @`, đổi agent, ngữ cảnh, quota |
| `agents.vi.md` | Kết nối agent CLI, quyền, phiên, đăng nhập, catalog |
| `history.vi.md` | Lịch sử, mở lại, `/resume`, chuyển tiếp ngữ cảnh |
| `settings.vi.md` | Cài đặt và phím tắt |
| `reliability.vi.md` | Ổn định: focus WebKit, phục hồi renderer, dọn tiến trình |

## Định dạng một yêu cầu

Mỗi file là các bảng Markdown, mỗi hàng đúng một yêu cầu:

```
| ID | Yêu cầu | Trạng thái | Xác minh |
```

- **ID** có dạng `AREA-N`: `AREA` là tên file viết hoa (`DOCK`, `CHAT`, …), `N` là số tăng dần. ID không bao giờ dùng lại; yêu cầu bỏ đi thì xoá hàng, số cũ để trống.
- **Yêu cầu** viết một câu kiểm được, dùng **PHẢI** (bắt buộc), **KHÔNG ĐƯỢC** (cấm), **NÊN** (mong muốn, không chặn phát hành). Mỗi hàng một ý; con số cụ thể (px, giây, giới hạn) viết thẳng vào câu.
- **Trạng thái** là một trong:
  - `Đạt`: đã có kiểm tra tự động hoặc chạy tay thật trên Linux X11 và đang xanh.
  - `Chưa chạy`: code có nhưng chưa từng chạy trên máy thật (Windows, macOS) hoặc chưa kiểm được tự động.
  - `Chưa làm`: yêu cầu có, code chưa có.
- **Xác minh** chỉ ra cách kiểm cụ thể: lệnh test (`npm run test:rail`, `cargo test … dock::`), file Vitest, ca `EDGE_CASE=…`, hoặc mục trong `docs/testing/hardware-checklist.md`. Không để trống.

`src-tauri/tests/docs.rs` kiểm định dạng này: ID đúng vùng và không trùng, trạng thái hợp lệ, có cột xác minh.
