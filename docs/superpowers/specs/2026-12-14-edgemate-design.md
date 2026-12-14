# Edgemate — thiết kế

Ngày: 2026-12-14 · Giấy phép: MIT · Repo: GitHub cá nhân của chủ dự án (chưa tạo)

## 1. Mục đích và lý do

Chủ dự án hiện phải mở terminal rồi chạy `claude`, `codex`, `agy` mỗi khi muốn hỏi agent.
Edgemate là một thanh chat dạng **dock bám cạnh phải màn hình**, gọi ra bằng **phím tắt**,
dùng được nhiều agent, để hỏi nhanh mà không phải mở terminal.

Điều kiện cứng: **chỉ gọi CLI chính chủ** đã cài và đăng nhập trên máy người dùng, qua giao thức
chính thức của từng CLI. Không proxy, không server trung gian, app không đọc/lưu/chuyển token —
để không vi phạm chính sách và không bị khoá tài khoản.

Mã nguồn mở (MIT), ai cũng cài được trên Linux, Windows, macOS; mỗi người dùng tài khoản riêng.

## 2. Mục tiêu

- Dock bám cạnh phải, không cảm giác là "cửa sổ app": không thanh tiêu đề, không có trên
  taskbar/Dock, không xuất hiện trong Alt+Tab.
- Chỉ hiện/ẩn bằng phím tắt toàn cục (và mục "Hiện/Ẩn" trên tray). Esc cũng ẩn.
- Icon ở tray/menu bar; menu: Hiện/Ẩn, Cài đặt, Thoát. Cài đặt là popup nhỏ.
- Chọn agent trong dock: Claude Code, Codex, Antigravity (agy). Kiến trúc cho phép thêm agent ACP khác bằng cấu hình.
- Hiển thị markdown + code block; streaming câu trả lời.
- Thư mục làm việc: mặc định home, đổi được trong dock.
- Quyền: mặc định agent chỉ đọc; yêu cầu sửa file / chạy lệnh hiện hộp Cho phép / Từ chối trong dock.
- Phát hành: GitHub Actions build `.deb` + `.AppImage` (Linux), `.msi`/`.exe` (Windows), `.dmg` (macOS) lên Releases.

## 3. Không làm (non-goals)

- Không tự gọi API của Anthropic/OpenAI/Google, không nhận API key, không đăng nhập thay CLI.
- Không phải IDE: không cây file, không editor, không diff viewer đầy đủ (bản đầu).
- Không chạy nhiều agent song song trong một cuộc hội thoại; không worktree.
- Không đồng bộ lịch sử lên mạng. Lịch sử để CLI tự lưu (mở lại trong terminal vẫn tiếp tục được).
- Không ký app macOS / Windows ở bản đầu.

## 4. Anti-goals (coi là thất bại dù chạy được)

- Bất kỳ đường nào khiến token/credential của CLI đi qua code của Edgemate.
- Dock cảm giác như một cửa sổ thường (có viền, có trên taskbar, lạc trong Alt+Tab).
- Agent sửa file / chạy lệnh mà người dùng không duyệt (khi đang ở chế độ mặc định).
- App nặng, chiếm nhiều RAM khi chạy thường trực.

## 5. Ràng buộc

- Máy dev: Linux Mint, Cinnamon, **X11**, một màn hình 1920×1080. Có `claude` 2.1.346, `codex` 0.177.4,
  `agy` 1.5.28, Node 26. **Chưa có Rust** (cần cài rustup + thư viện webkit2gtk/gtk dev; có thể cần sudo).
- Chỉ test được trực tiếp trên Linux. Windows/macOS: build trên CI, ghi "thử nghiệm" trong README cho tới khi có người thử máy thật.
- CLI có thể thiếu trên máy người dùng: dock phải báo rõ "chưa cài / chưa đăng nhập" và hướng dẫn lệnh, không crash.

## 6. Các hướng đã cân nhắc

| Hướng | Ưu | Nhược | Kết luận |
|---|---|---|---|
| **Tauri 2** (Rust + web UI) | Nhẹ, một codebase 3 OS, có sẵn tray + global-shortcut, Rust gọi được API OS để làm dock | Phải viết code dock riêng cho từng OS | **Chọn** |
| Electron | Dễ, hệ sinh thái lớn | 150–300 MB RAM, nặng cho app thường trực | Loại (anti-goal) |
| GTK4 / applet Cinnamon / extension Chrome | Gốc trên Linux / gần Gemini-in-Chrome | Chỉ một nền tảng hoặc chỉ trong trình duyệt | Loại (cần 3 OS) |

Kiểu hiển thị: chủ dự án đã chọn **dock giữ chỗ cạnh phải** (thay vì ô chat nổi kiểu Copilot/Gemini Mac).

## 7. Những gì đã chốt

### 7.1 Dock theo từng OS
| | Linux X11 | Windows | macOS |
|---|---|---|---|
| Giữ chỗ cạnh phải, cửa sổ khác co lại | `_NET_WM_WINDOW_TYPE_DOCK` + `_NET_WM_STRUT_PARTIAL` | AppBar (`SHAppBarMessage`) | Không thể; panel nổi đè mép phải |
| Ẩn khỏi taskbar / Alt+Tab | skip taskbar/pager | `WS_EX_TOOLWINDOW` | Activation policy Accessory (không icon Dock) |
| Tray | AppIndicator / khay hệ thống | system tray | menu bar |
| Phím tắt mặc định | Super+A | Ctrl+Alt+A | Option+A |

Khi ẩn: gỡ phần giữ chỗ để cửa sổ khác giãn lại. Wayland: GNOME không giữ chỗ được → nổi đè; compositor có layer-shell thì dùng nếu dễ, không bắt buộc ở bản đầu.
Màn hình: dock nằm ở màn hình đang có con trỏ chuột (bản đầu có thể chỉ màn hình chính).

### 7.2 Kết nối agent (chỉ CLI chính chủ, tiến trình con, stdio)
- **agy**: `agy acp` (ACP chính chủ). Đăng nhập: `agy acp --login` hoặc chạy `agy` trong terminal.
- **Codex**: `codex app-server` (JSON-RPC chính chủ của OpenAI, cách T3 Code dùng).
- **Claude Code**: binary `claude` chính chủ ở chế độ non-interactive, I/O stream-json
  (`claude -p --input-format stream-json --output-format stream-json` …). Không dùng Agent SDK
  hay adapter bên thứ ba để tránh vùng chính sách chưa rõ. Duyệt quyền qua cơ chế permission prompt chính thức của CLI.
- Lớp trong app: một interface `AgentBackend` (start session, send prompt, stream events, permission request/response, cancel, stop),
  ba bản cài đặt ở trên + một bản ACP chung cho agent ACP do người dùng tự thêm trong cấu hình.

### 7.3 Giao diện dock
```
┌─ dock (rộng mặc định 420px) ─┐
│ [Claude ▾]   ＋ hội thoại mới │
│ 📁 ~/đường-dẫn  (bấm để đổi)   │
│───────────────────────────────│
│ tin nhắn, markdown, code      │
│ [hộp duyệt quyền khi cần]     │
│───────────────────────────────│
│ [ ô nhập ...            ⏎ ]   │
└───────────────────────────────┘
```
Hiện dock → focus thẳng vào ô nhập. Enter gửi, Shift+Enter xuống dòng, Esc ẩn, có nút dừng khi agent đang trả lời.

### 7.4 Cài đặt (popup nhỏ từ tray)
Phím tắt · độ rộng dock · agent nào bật + agent mặc định · thư mục làm việc mặc định · tự khởi động cùng máy · đường dẫn tuỳ chỉnh tới từng CLI.
Lưu ở file cấu hình trong thư mục config chuẩn của từng OS.

## 8. Để người làm tự quyết
Framework UI (React/Svelte), thư viện markdown, cấu trúc thư mục, cách test, định dạng file cấu hình, icon/brand, cơ chế auto-update (có thể bỏ ở bản đầu).

## 9. Thứ tự làm đề xuất
1. Khung Tauri + tray + phím tắt + dock giữ chỗ trên Linux X11.
2. Backend agy (ACP) end-to-end, rồi Codex, rồi Claude.
3. Duyệt quyền, đổi thư mục, cài đặt.
4. Dock Windows + macOS, CI build 3 OS, README + Releases.
