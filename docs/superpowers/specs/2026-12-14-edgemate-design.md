# Edgemate — thiết kế

Ngày: 2026-12-14 · Giấy phép: MIT · Repo: GitHub cá nhân của chủ dự án (chưa tạo)

## 1. Mục đích và lý do

Chủ dự án hiện phải mở terminal rồi chạy `claude`, `codex`, `agy` mỗi khi muốn hỏi agent.
Edgemate là một thanh chat dạng **dock bám cạnh phải màn hình**, gọi ra bằng **phím tắt**,
dùng được nhiều agent, để hỏi nhanh mà không mở terminal.

Việc code chính đã có Orca lo. Edgemate là **trợ lý hỏi đáp hằng ngày**: giao diện và trải nghiệm
xoay quanh hỏi–đáp, không xoay quanh code. Agent vẫn đầy đủ năng lực (đọc/sửa file, chạy lệnh,
tra web), nhưng giao diện không có những thứ kiểu IDE.

Điều kiện cứng: **chỉ gọi CLI chính chủ** đã cài và đăng nhập trên máy người dùng, qua giao thức
chính thức của từng CLI. Không proxy, không server trung gian, app không đọc/lưu/chuyển token.

Mã nguồn mở (MIT), cài được trên Linux, Windows, macOS; mỗi người dùng tài khoản riêng.

## 2. Mục tiêu

- Dock bám cạnh phải, không cảm giác là "cửa sổ app": không thanh tiêu đề, không có trên taskbar/Dock, không có trong Alt+Tab.
- Chỉ hiện/ẩn bằng phím tắt toàn cục (và mục Hiện/Ẩn trên tray). Esc cũng ẩn. Có lệnh `edgemate --toggle` để gán phím ở nơi phím tắt toàn cục không chạy (Wayland).
- Icon ở tray / menu bar; menu: Hiện/Ẩn, Cài đặt, Thoát. Cài đặt là popup nhỏ.
- **Trong app cũng có đủ những gì tray có**: nút ⚙ trên thanh đầu dock mở menu Ẩn dock · Cài đặt… · Thoát; Cài đặt mở cùng popup như từ tray. Không có chức năng nào chỉ vào được qua tray.
- Agent: Claude Code, Codex, Antigravity (agy); người dùng thêm được agent ACP khác bằng cấu hình (lệnh + tham số).
- Hiển thị markdown + code block có nút copy; streaming câu trả lời; nút dừng.
- **Chọn model và mức suy nghĩ** ở ô nhập: chip "model · mức" mở popover gồm tab agent, danh sách model (chỉ tên model, không mô tả) (đọc lúc chạy từ CLI: `claude --model` alias, `codex app-server` model list, `agy models`), và thanh chọn mức suy nghĩ theo những mức CLI đó hỗ trợ.
- **Hai vòng tròn ở hàng dưới ô nhập** (cạnh nút gửi), số % nằm giữa vòng; vàng ≥70%, đỏ ≥85%:
  - **Context**: token đã dùng / cửa sổ context của model trong hội thoại hiện tại. Bấm → chi tiết: x / y token, còn lại, thanh chia phần (hệ thống + công cụ, CLAUDE.md/AGENTS.md/skill/MCP, hội thoại), ghi chú agent tự nén, nút Hội thoại mới. Nguồn: Claude `usage` trong stream-json, Codex `thread/tokenUsage/updated`, agy nếu ACP báo.
  - **Quota**: khung đang gần hết nhất của agent đang chọn. Bấm → chi tiết kiểu T3 Code: mỗi khung (5 giờ, tuần, tuần theo model…) một dòng gồm tên khung, thanh % đã dùng, thời gian tới lúc đặt lại (giữ đơn giản, không hiện nhịp tiêu thụ); dưới cùng là tóm tắt hai agent còn lại.
  - **Cảnh báo** ≥90% hoặc hết quota: dải đỏ trên ô nhập, kèm nút chuyển sang agent khác (giống thông báo fallback của T3 Code). Nguồn chỉ từ CLI chính chủ: Claude `rate_limit_event` trong stream-json, Codex `account/rateLimits/read` + `account/rateLimits/updated`, agy nếu ACP có báo (không có thì ẩn). Tắt được trong Cài đặt.
- **Provider (đăng nhập nhanh)** trong Cài đặt → tab Provider: mỗi CLI hiện trạng thái (đã/chưa đăng nhập, kiểu tài khoản, phiên bản, chưa cài thì chỉ lệnh cài) và nút Đăng nhập / Đăng xuất. Nút chỉ gọi luồng đăng nhập chính chủ của CLI, CLI tự mở trình duyệt và tự lưu credential: Claude `claude auth login|logout|status`, Codex app-server `account/login/start` · `account/logout` · `account/read`, agy `agy acp --login` (hoặc `authenticate` của ACP). Chọn agent chưa đăng nhập → khung chat hiện thẻ "chưa đăng nhập" với nút Đăng nhập.
- **Gợi ý khi gõ `/` `$` `@`** trong ô nhập: `/` = lệnh/skill/plugin agent báo (Claude: `slash_commands` trong message init; agy: ACP `available_commands_update`; Codex: không có lệnh / qua app-server) + lệnh riêng của Edgemate (/new, /model, /clear); `$` = skill của Codex (skills list/`skills/changed`); `@` = file trong thư mục làm việc (Codex `fuzzyFileSearch`, còn lại Edgemate tự tìm, gửi dạng đường dẫn hoặc ACP `resource_link`). Skill, plugin, MCP, hook, CLAUDE.md/AGENTS.md do CLI tự nạp từ cấu hình của người dùng. Lệnh chỉ dành cho terminal (/login, /config…) không có; Edgemate thay bằng giao diện riêng.
- **Dán / kéo-thả ảnh** vào ô nhập, gắn vào đoạn chat như Orca: mỗi ảnh được đánh số và chèn token `[Image #1]`, `[Image #2]`… ngay tại vị trí con trỏ, nên biết ảnh nằm ở đâu trong câu. Thumbnail phía trên ô có nhãn #n và nút ✕ luôn hiện để bỏ ảnh (bỏ ảnh thì xoá luôn token; xoá token bằng tay thì bỏ ảnh). Bấm thumbnail để xem ảnh lớn, đóng bằng ✕ hoặc Esc. Tin nhắn đã gửi hiện dải ảnh và token dạng chip, rê chuột vào chip thấy ảnh. Đánh số lại từ #1 ở mỗi tin nhắn; văn bản gửi cho CLI giữ nguyên token và đính kèm ảnh theo đúng thứ tự. Gửi qua kênh chính chủ: Claude khối image trong stream-json, Codex `localImage` trong UserInput của app-server, ACP khối image (khi agent báo hỗ trợ ảnh trong promptCapabilities; không hỗ trợ thì báo rõ).
- **Thanh cuộn** mảnh, trong suốt, bo tròn, sáng hơn khi rê chuột; áp dụng cho khung chat, danh sách, popup.
- **Icon agent** dạng trong suốt, không nền (logo OpenAI đảo sang trắng trên nền tối; Antigravity dùng logo chữ A chính chủ, không phải logo Gemini).
- **Kéo mép trái dock để đổi độ rộng** (không cần vào Cài đặt): con trỏ đổi thành mũi tên ngang, có vạch sáng khi rê, hiện số px khi kéo; tối thiểu 320px, **tối đa 50% chiều rộng màn hình**; bấm đúp để về 420px; độ rộng được nhớ. Thanh trượt trong Cài đặt dùng cùng giới hạn. Trên Linux/Windows phần giữ chỗ (strut/AppBar) cập nhật theo.
- **Cài đặt chia tab**: Chung · Provider · Phím tắt.
- **Đổi phím tắt** trong Cài đặt: bấm vào ô phím rồi nhấn tổ hợp mới (mở/ẩn khung chat, hội thoại mới, đổi model).
- **Ngôn ngữ giao diện**: Tiếng Việt và English, đổi trong Cài đặt (mặc định theo ngôn ngữ hệ thống).
- Icon agent dùng logo thật: Claude (Simple Icons), OpenAI, Antigravity (icon chính chủ của app Antigravity). Chip model ở ô nhập chỉ hiện tên model, không icon.
- Giao diện kính mờ (frosted glass) trên nền desktop; độ trong suốt chỉnh được trong Cài đặt.
- Thư mục làm việc **tuỳ chọn**: mặc định là một thư mục riêng của Edgemate; người dùng có thể chọn thư mục khác cho từng hội thoại.
- **Không giới hạn quyền**: agent được đọc/sửa file, chạy lệnh, tra web mà không hỏi duyệt
  (chế độ bỏ qua duyệt quyền chính thức của từng CLI). Trong dock chỉ hiển thị gọn một dòng
  "đã sửa file X / đã chạy lệnh Y", bấm để xem chi tiết.
- Lịch sử hội thoại: lưu trên máy, danh sách gần đây + ô tìm theo tiêu đề/nội dung, bấm để hỏi tiếp
  (agent nhớ ngữ cảnh), mở app quay lại cuộc gần nhất, xoá từng cuộc.
- Phát hành: GitHub Actions build `.deb` + `.AppImage`, `.msi`/`.exe`, `.dmg` lên Releases.

## 3. Không làm (non-goals)

- Không tự gọi API của Anthropic/OpenAI/Google, không nhận API key, không đăng nhập thay CLI.
- Giao diện kiểu IDE: không cây file, không editor, không diff viewer, không terminal nhúng, không git/worktree/PR.
- Không chạy nhiều agent song song trong một hội thoại.
- Không đồng bộ lịch sử lên mạng.
- Không ký app macOS/Windows ở bản đầu.
- Bản đầu chưa nhập các phiên đã chat trong terminal vào lịch sử.

## 4. Anti-goals (coi là thất bại dù chạy được)

- Bất kỳ đường nào khiến token/credential của CLI đi qua code của Edgemate.
- Dock cảm giác như một cửa sổ thường.
- Giao diện rối như công cụ code (nhiều panel, nhiều nút kỹ thuật).
- App nặng khi chạy thường trực.

## 5. Ràng buộc

- Máy dev: Linux Mint, Cinnamon, **X11**, một màn hình 1920×1080. Có `claude` 2.1.346, `codex` 0.177.4,
  `agy` 1.5.28, Node 26. **Chưa có Rust** (cần rustup + thư viện webkit2gtk/gtk dev; có thể cần sudo).
- Chỉ test trực tiếp trên Linux. Windows/macOS build trên CI, README ghi "thử nghiệm" tới khi có người thử máy thật.
- CLI có thể thiếu/chưa đăng nhập: dock báo rõ và chỉ lệnh cần chạy, không crash.

## 6. Các hướng đã cân nhắc

| Hướng | Ưu | Nhược | Kết luận |
|---|---|---|---|
| **Tauri 2** (Rust + web UI) | Nhẹ, một codebase 3 OS, có tray + global-shortcut, Rust gọi API OS làm dock | Viết code dock riêng từng OS | **Chọn** |
| Electron | Dễ | 150–300 MB RAM | Loại |
| GTK4 / applet Cinnamon / extension Chrome | Gốc trên Linux / giống Gemini-in-Chrome | Một nền tảng hoặc chỉ trong trình duyệt | Loại |

Kiểu hiển thị: chủ dự án chọn **dock giữ chỗ cạnh phải** (không phải ô chat nổi kiểu Copilot/Gemini Mac).
Lưu lịch sử: tham khảo T3 Code (SQLite riêng + lưu mã phiên CLI để resume) nhưng bỏ phần event-sourcing cho gọn.

## 7. Những gì đã chốt

### 7.1 Dock theo từng OS
| | Linux X11 | Windows | macOS |
|---|---|---|---|
| Giữ chỗ cạnh phải | Cửa sổ không viền + `_NET_WM_STRUT_PARTIAL` (không dùng type DOCK vì Muffin/nhiều WM không cho DOCK nhận bàn phím) | AppBar (`SHAppBarMessage`) | Không thể; panel nổi đè mép phải |
| Ẩn khỏi taskbar / Alt+Tab | skip taskbar/pager | `WS_EX_TOOLWINDOW` | Activation policy Accessory |
| Tray | khay hệ thống | system tray | menu bar |
| Phím tắt mặc định | Ctrl+Alt+A | Ctrl+Alt+A | Ctrl+Option+A |

Hiện dock → focus thẳng vào ô nhập. Ẩn → gỡ phần giữ chỗ. Wayland: không giữ chỗ (nổi đè), dùng `--toggle`.

### 7.2 Kết nối agent (CLI chính chủ, tiến trình con, stdio)
- **agy**: `agy acp` (ACP chính chủ), bật `--dangerously-skip-permissions` nếu bản ACP nhận cờ này; yêu cầu quyền ACP (`session/request_permission`) nào tới vẫn tự chọn "cho phép".
- **Quyền mặc định của cả ba agent: Tự động (auto) hết**, không có hộp duyệt. Bản đầu không có tuỳ chọn "hỏi trước".
- **Codex**: `codex app-server` (JSON-RPC chính chủ), sandbox `danger-full-access`, approval policy `never` (không hỏi duyệt).
- **Claude Code**: binary `claude` non-interactive, stream-json vào/ra, chế độ bỏ qua duyệt quyền chính thức của CLI (`--permission-mode bypassPermissions` / `--dangerously-skip-permissions`). Không dùng Agent SDK hay adapter bên thứ ba.
- **Agent ACP tuỳ thêm**: cấu hình lệnh + tham số, dùng chung lớp ACP với agy.
- Lớp trong app: interface `AgentBackend` (start/resume session, send prompt, stream events, cancel, stop).
- Agent khởi động khi gửi câu đầu tiên, tự tắt sau 10 phút không dùng (resume lại khi cần).

### 7.3 Lịch sử
- SQLite trong thư mục dữ liệu chuẩn của OS. Bảng `conversations` (id, tiêu đề, agent, thư mục, mã phiên CLI, thời gian) và `messages` (vai trò, nội dung, các dòng hoạt động tool dạng tóm tắt).
- Tiêu đề lấy từ câu hỏi đầu. Hỏi tiếp: Claude `--resume <id>`, Codex resume thread của app-server, ACP `session/load` (nếu agent không hỗ trợ: mở phiên mới và báo người dùng là agent không nhớ ngữ cảnh cũ).
- Đổi agent giữa chừng → hội thoại mới.

### 7.4 Giao diện dock
```
┌─ dock (mặc định 420px) ────────┐
│ ☰  [Claude ▾]  📁(tuỳ chọn)  ＋ │
│────────────────────────────────│
│ hỏi / đáp (markdown, 📋 copy)   │
│ ▸ đã sửa 2 file · đã chạy 1 lệnh│
│────────────────────────────────│
│ [ ô nhập ...             ⏎ ]   │
└────────────────────────────────┘
☰ mở danh sách hội thoại gần đây (có ô tìm, nút xoá).
```
Enter gửi, Shift+Enter xuống dòng, Esc ẩn.

### 7.5 Cài đặt (popup nhỏ từ tray)
Các phím tắt (đổi được) · hiện quota · độ trong suốt kính · độ rộng dock · agent nào bật + model mặc định · thư mục mặc định · tự khởi động cùng máy · đường dẫn tuỳ chỉnh tới CLI · agent ACP tuỳ thêm.

### 7.6 Hiệu ứng kính và hiệu năng
- Mockup làm mờ ảnh nền trong trang bằng CSS; app thật không làm thế được vì desktop nằm ngoài webview. Cách làm:
  - **macOS**: vibrancy gốc (NSVisualEffectView), **Windows 11**: Acrylic/Mica (ví dụ crate `window-vibrancy`), Windows 10: nền tối mờ đặc.
  - **Linux X11**: dock giữ chỗ riêng nên phía sau chỉ có hình nền → đọc hình nền hiện tại (Cinnamon/GNOME: gsettings `picture-uri` + `picture-options`), cắt đúng vùng dock theo cách hiển thị (zoom/scaled…), làm mờ một lần, dùng làm nền; đổi hình nền hoặc độ rộng thì tính lại. Không lấy được hình nền → nền tối đặc.
  - Wayland/không giữ chỗ được → nền tối đặc.
- Mục tiêu: RAM của Edgemate (không tính CLI) khi rảnh ≲150 MB; hiện dock bằng phím tắt < 100 ms (giữ webview sống khi ẩn); CPU ~0% khi rảnh; streaming markdown chỉ render phần mới.
- Mockup tham chiếu: `docs/mockups/dock.html` (bản v7). Nguồn sự thật cho bố cục, màu, chữ, trạng thái.

### 7.7 Các quyết định bổ sung (sau lần rà soát thứ hai, do assistant đề xuất)
- **Dữ liệu khi chưa có hội thoại**: được chạy tiến trình CLI ngắn, không gửi prompt, để lấy trạng thái đăng nhập (`claude auth status`, `codex login status` / `account/read`, agy), danh sách model (`agy models`, `codex app-server` model list; Claude dùng danh sách alias cố định), quota Codex (`account/rateLimits/read`). Chạy lúc mở app và khi mở popup liên quan, kết quả cache kèm thời điểm. **Quota Claude** chỉ có khi đang có lượt trả lời (`rate_limit_event`): hiện giá trị lần cuối kèm "cập nhật lúc …", chưa có thì vòng xám. Danh sách lệnh `/` của Claude lấy từ message init lần gần nhất (cache), chưa có thì chỉ hiện lệnh của Edgemate.
- **Context**: CLI chỉ báo tổng token, nên popup context chỉ hiện tổng đã dùng / cửa sổ, còn lại, ghi chú tự nén, nút Hội thoại mới. **Bỏ thanh chia phần** trong mockup (không ước lượng).
- **Nút "Dùng agent khác" khi hết quota**: mở hội thoại mới với agent đó và chuyển sang **chỉ câu đang gõ dở**, không chuyển lịch sử.
- **Đăng nhập cần dán mã** (device code / headless): Edgemate không nhận mã; mở terminal của hệ thống chạy đúng lệnh đăng nhập của CLI để người dùng làm bước đó. Luồng mặc định qua trình duyệt thì làm ngay trong app.
- **Ẩn dock không dừng gì cả**: ẩn chỉ là ẩn cửa sổ; webview, tiến trình CLI và các câu trả lời đang chạy vẫn tiếp tục, hiện lại là thấy phần đã chạy thêm. Chỉ có Thoát (tray) mới dừng mọi tiến trình. Hẹn giờ tắt agent rảnh 10 phút tính từ lúc agent trả lời xong, không tính từ lúc ẩn dock.
- **Nhiều hội thoại chạy cùng lúc** (chủ dự án chọn): mỗi hội thoại có tiến trình CLI riêng; chuyển sang hội thoại khác thì câu trả lời đang chạy vẫn tiếp tục ngầm và ghi vào SQLite; danh sách lịch sử có dấu "đang chạy" và dấu "có trả lời mới chưa xem"; có thể chạy đồng thời với agent khác nhau. Giới hạn mềm số tiến trình sống (ví dụ 4); vượt thì tắt tiến trình rảnh lâu nhất (resume lại khi cần). Thoát app thì dừng mọi tiến trình.
- **Nhiều màn hình**: bản đầu dock luôn nằm ở **màn hình chính**, giới hạn 50% tính theo màn hình đó; README ghi rõ. Chọn màn hình để sau.

## 8. Để người làm tự quyết
Framework UI, thư viện markdown, cấu trúc thư mục, cách test, định dạng file cấu hình, icon, auto-update (có thể bỏ ở bản đầu), mục tiêu RAM khi rảnh (~150 MB là hợp lý).

## 9. Thứ tự làm đề xuất
1. Khung Tauri + tray + phím tắt + dock giữ chỗ trên Linux X11.
2. Backend agy (ACP) end-to-end, rồi Codex, rồi Claude.
3. Lịch sử + resume, thư mục tuỳ chọn, cài đặt.
4. Dock Windows + macOS, CI build 3 OS, README + Releases.
