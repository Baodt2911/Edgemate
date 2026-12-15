# Cài đặt

| ID | Yêu cầu | Trạng thái | Xác minh |
|---|---|---|---|
| SETTINGS-1 | Cài đặt PHẢI là panel trong dock (nút ← quay lại) với ba tab Chung, Provider, Phím tắt; thay đổi lưu ngay, không có nút Lưu. | Đạt | `npm run test:webkit` |
| SETTINGS-2 | Chỉ `commit_config` được ghi cấu hình: lưu trước, rồi bộ nhớ, rồi sự kiện `config-updated`. | Đạt | `cargo test --lib config::` |
| SETTINGS-3 | Tab Chung PHẢI có: ngôn ngữ, agent mặc định, thư mục làm việc mặc định, độ rộng dock, độ trong kính, hiện quota, mở cùng máy. | Đạt | `src/components/Settings.test.ts` |
| SETTINGS-4 | Tab Provider PHẢI hiện phiên bản, trạng thái đăng nhập, Đăng nhập/Đăng xuất (có xác nhận) và làm mới cho từng CLI. | Đạt | `src/components/Settings.test.ts` |
| SETTINGS-5 | Phím tắt: phím không phải F1–F24 PHẢI có ít nhất Ctrl/Alt/Super; hai hành động KHÔNG ĐƯỢC trùng phím; ghi phím bằng `e.code`; Esc huỷ ghi. | Đạt | `cargo test --lib commands::` (ca `set_hotkey_*`), `src/lib/hotkeys.test.ts` |
| SETTINGS-6 | Đổi phím toàn cục PHẢI đăng ký phím mới trước rồi mới gỡ phím cũ. | Đạt | `cargo test --lib commands::` (ca `set_hotkey_*`) |
| SETTINGS-7 | Esc PHẢI đóng lớp trên cùng trước (gợi ý > ghi phím > lightbox/xác nhận > popover > Cài đặt > ẩn dock). | Đạt | `src/lib/escChain.test.ts` |
| SETTINGS-8 | Đổi ngôn ngữ PHẢI áp ngay cho cả menu tray và giao diện. | Đạt | `cargo test --test tray_icon`, `src/lib/i18n.test.ts` |
