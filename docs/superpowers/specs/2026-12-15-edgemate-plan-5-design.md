# Edgemate — Đợt 5: Windows, macOS, CI build 3 OS, README và Releases

Ngày: 2026-12-15 (sửa sau review cùng ngày, mục 15) · Spec tổng: `docs/superpowers/specs/2026-12-14-edgemate-design.md` (mục 1, 2, 5, 7.1, 7.6, 9 bước 4) · Đợt trước: `2026-12-15-edgemate-plan-4-design.md` (đã cài đặt trên nhánh `plan-4-context-quota-settings`) · Tra cứu mã hiện có, mã nguồn crate trong `~/.cargo/registry` và tài liệu Tauri/Win32/AppKit ngày 2026-12-15 (tauri 2.13.1, tauri-runtime-wry 2.14.0, tao 0.38.0, windows 0.62.2, window-vibrancy 0.8.1, objc2-app-kit 0.3.2, agent-client-protocol 5.9.0 trong `Cargo.lock`).

Đánh dấu: **[chủ dự án]** đã chốt; **[đề xuất]** quyết định của assistant, sửa được khi duyệt; **[assistant chốt]** câu hỏi chủ dự án giao assistant quyết (mục 14), chủ dự án sẽ phản hồi sau khi thử; **[chưa kiểm]** điều tra cứu chưa xác nhận được, plan phải kiểm (có tiêu chí và đường lui) trước khi dựa vào. Không còn câu hỏi mở.

## 1. Mục đích

Edgemate là mã nguồn mở và phải cài được trên Linux, Windows, macOS (spec tổng mục 1). Hiện chỉ chạy trên Linux X11. Đợt 5 đưa dock sang Windows và macOS với đúng cảm giác "thanh bám cạnh phải, không phải cửa sổ app", và dựng đường phát hành: CI build 3 OS, gói cài trên GitHub Releases, README.

Chủ dự án chỉ test được trên Linux (spec tổng mục 5). Windows và macOS được kiểm bằng CI (build + test) và ghi "thử nghiệm" trong README cho tới khi có người thử máy thật.

## 2. Phạm vi

**Làm:**
1. Windows: dock giữ chỗ cạnh phải bằng **AppBar**, ẩn khỏi taskbar và Alt+Tab, focus thẳng vào ô nhập khi hiện, kính Acrylic (Windows 11 22H2+) hoặc nền tối đặc (còn lại).
2. macOS: **panel nổi** đè mép phải (không giữ chỗ được), không có icon Dock, không có trong Cmd+Tab, nhận bàn phím mà không kéo app khác ra trước, kính vibrancy.
3. Tray / menu bar trên cả hai (Hiện/Ẩn, Cài đặt, Thoát như Linux).
4. **Mọi** tiến trình con (CLI chat, `agy` ACP, thăm dò danh mục/hạn mức, lệnh đăng nhập/trạng thái của đợt 4) **luôn chết theo Edgemate** trên cả 3 OS, kể cả khi Edgemate bị giết hoặc crash (mục 3.1).
5. Tìm CLI đúng trên mỗi OS (npm `.cmd` trên Windows; PATH khi mở app từ Finder trên macOS; nvm/fnm/volta).
6. Phím tắt mặc định theo OS; `edgemate --toggle` chạy trên cả 3.
7. Các chức năng của đợt 2–4 chạy trên cả 3 OS (mục 8 liệt kê từng chỗ lệch): dán ảnh, thư mục làm việc, lịch sử, Cài đặt, đăng nhập (mở terminal của hệ thống), mở cùng máy, kéo đổi độ rộng, phím tắt trong dock, chọn thư mục. **Cài đặt là một panel trong dock** (đúng như đợt 4 mục 8.1 và mã hiện có, `Settings.svelte`), nên đợt 5 chỉ có **một cửa sổ** (`dock`). [assistant chốt]
8. Test chạy được trên cả 3 OS (phần chỉ có nghĩa trên Linux được gắn điều kiện).
9. GitHub Actions: CI (test mỗi lần push/PR) và Release (khi đẩy tag `v*`): 6 file gói: `.deb`, `.AppImage`, `.msi`, `.exe` (NSIS), `.dmg` Apple Silicon, `.dmg` Intel, kèm `SHA256SUMS.txt`.
10. README: giới thiệu, cài đặt theo OS (kèm cách mở app chưa ký), yêu cầu (CLI đã cài và đăng nhập), phím tắt, Wayland, quyền riêng tư, build từ mã nguồn, giấy phép MIT (thêm file `LICENSE` ở gốc repo; hiện chưa có).

**Không làm ở đợt này:**
- Ký app và notarize (spec tổng mục 3: không ký ở bản đầu). Chỉ ký ad-hoc trên macOS nếu cần để app mở được.
- Tự cập nhật (auto-update).
- Chọn màn hình; dock luôn ở **màn hình chính** (spec tổng 7.7).
- Wayland giữ chỗ (giữ như hiện nay: nổi đè, dùng `--toggle`).
- Build Linux ARM, gói Flatpak/Snap/rpm, Microsoft Store, Mac App Store.
- Tạo repo GitHub, push, tag (mục 9, 14).

## 3. Điều kiện cứng

- Giữ nguyên mọi điều kiện của spec tổng và đợt 2–4 (chỉ CLI chính chủ, không đọc token, lịch sử chỉ trên máy, quyền tự động, Thoát thì tắt hết).
- **Linux không được kém đi**: hành vi, test, hiệu năng trên Linux X11 giữ nguyên; mọi thay đổi chung phải qua test Linux hiện có. Mọi thứ mới mà Linux cũng chạy (kiểm tham số CLI ở 5.5, bộ tạo tiến trình ở 3.1, `quit`) phải để các test Linux hiện có xanh không sửa kỳ vọng, trừ chỗ spec này nêu rõ.
- Mục tiêu hiệu năng của spec tổng 7.6 áp dụng cho cả 3 OS (RAM rảnh ≲150 MB không tính CLI, hiện dock < 100 ms, CPU ~0% khi rảnh).
- Mã riêng từng OS nằm trong module riêng (`dock/windows.rs`, `dock/macos.rs`, `agent/process_windows.rs`, `agent/process_unix.rs`, `agent/guard_macos.rs`…) sau một giao diện chung; `shell.rs`, `lib.rs` chỉ gọi giao diện đó (để đợt 4 và đợt 5 ít đụng nhau).

### 3.1 Một cửa duy nhất để tạo tiến trình con

Mã hiện có tạo tiến trình ở bốn chỗ: `agent/jsonl.rs::Child::spawn` (claude, codex, thăm dò danh mục, hạn mức), `provider.rs` (`tokio::process::Command` cho `auth status`/`login`/`logout`, dòng 173–182), `agent/acp.rs:284` (`AcpAgent::new` của crate `agent-client-protocol`, **không lộ PID/handle**: `spawn_process` là `pub(crate)`; trên Windows crate chỉ `child.kill()` tiến trình đầu, trên Unix tự đặt `process_group(0)` nhưng Edgemate không biết PGID) và terminal đăng nhập. Nếu mỗi nơi tự lo, một nơi sót là con sống sót sau khi Edgemate chết.

**Quy tắc gốc [đề xuất]:** chỉ có **`agent/process.rs`** được gọi `Command::spawn`. Nó làm mọi việc theo OS (nhóm tiến trình, Job Object, guard, `CREATE_NO_WINDOW`, `PATH` đã gộp ở 6.4, kiểm tham số ở 5.5) và trả về một `GuardedChild` (stdin/stdout/stderr + `kill_tree()` + `wait()`). `jsonl::Child`, `provider.rs`, `acp.rs` đều đi qua nó.
- `acp.rs`: bỏ `AcpAgent`; tự tạo con bằng `process.rs` rồi nối vào `agent_client_protocol::ByteStreams::new(outgoing, incoming)` (`pub`, `jsonrpc.rs:7565`, cũng là thứ `stdio.rs` của crate dùng). **[chưa kiểm]** plan kiểm sớm rằng bộ test `acp_fake` hiện có vẫn xanh trên Linux; nếu `ByteStreams` không đủ, đường lui là giữ `AcpAgent` trên Linux (đã có `setpriv`) và bọc Job Object/guard cho Windows/macOS bằng cách đặt **cả tiến trình Edgemate** vào Job (5.4) hoặc đăng ký nhóm tiến trình theo PID tìm được qua cây tiến trình con của Edgemate (macOS 6.3).
- Test bảo vệ quy tắc: một test quét mã nguồn (`tests/spawn_rule.rs`) báo lỗi nếu `Command::new`/`AcpAgent::new` xuất hiện ngoài `agent/process.rs`, `terminal.rs` (cửa sổ terminal của người dùng, cố ý không chết theo) và test.
- Một chat **không** chiếm thêm chỗ ở giới hạn `MAX_LIVE = 4` của `manager.rs` cho guard (guard là của app, không phải agent); mọi thăm dò/hạn mức của đợt 4 vẫn đi qua `probe_permit` như hiện nay và đều qua `process.rs`.

## 4. Giao diện dock chung

Đã có trên Linux dưới dạng hàm trong `dock/mod.rs` (`show`, `hide`, `prepare`, `focus`, `before_show`, `before_hide`, `set_dock_width`), `dock/x11.rs`, `dock/geometry.rs`; `shell::show_now` (`shell.rs:139–145`) hiện tự gọi `win.show()`, `dock::before_show`, `win.set_focus()` ngoài `dock::*`. Đợt 5 tách thành một trait mà mỗi OS cài đặt; **`shell.rs` không còn gọi `win.show()/hide()/set_focus()` trực tiếp**, mọi thứ liên quan hiện/ẩn/focus đi qua trait (macOS: `set_focus()` của tao gọi `NSApp.activateIgnoringOtherApps(true)` — `tao-0.38.0/.../macos/window_delegate.rs:622` — sẽ kéo app ra trước và có thể lôi người dùng khỏi Space toàn màn hình).

```
trait DockPlatform {
    fn prepare(&self, app, win)                     // một lần: kiểu cửa sổ, ẩn khỏi taskbar/Alt+Tab, ActivationPolicy, subclass
    fn show(&self, app, win, width_logical) -> Option<Rect>  // giữ chỗ (nếu OS cho), đặt vị trí, hiện, focus ô nhập
    fn hide(&self, app, win)                        // bỏ giữ chỗ, ẩn
    fn focus(&self, win)                            // focus ô nhập khi người dùng bấm vào dock (Dock.svelte pointerdown → shell::focus_dock)
    fn resize(&self, app, win, width_logical, final_commit) -> Option<Rect>  // đợt 4: kéo mép; final_commit = cập nhật giữ chỗ
    fn quit(&self, app, win)                        // bỏ giữ chỗ chắc chắn, đồng bộ, trước khi thoát
    fn work_area(&self, app) -> Option<(Rect, Rect, f64)>  // (vùng làm việc, màn hình, scale), px vật lý, gốc trên-trái
    fn glass(&self, win) -> GlassMode               // áp kính gốc của OS, trả về kết quả thật (mục 5.3)
    fn dialog_begin(&self, win) / dialog_end(&self, win)   // bao quanh hộp thoại hệ thống (chọn thư mục): macOS hạ mức panel và kích hoạt app để NSOpenPanel không bị dock che
}
```

- Đơn vị và gốc toạ độ: `Rect` là **px vật lý, gốc trên-trái** (như `dock/geometry.rs`). `work_area` dùng `tauri::Monitor::work_area()` (đã có trong tauri 2.13.1, đã quy đổi `visibleFrame` của macOS sang px vật lý gốc trên-trái, trừ taskbar/menu bar/Dock) trên mọi OS ngoài Linux; Linux giữ `x11::workarea()`. Mã hiện có ngoài Linux dùng cả màn hình (`dock/mod.rs:88–91`): sẽ sửa.
- Độ rộng: logical px, kẹp [320, 50% chiều rộng màn hình chính] theo cùng đơn vị (đợt 4 đã sửa lỗi trộn logical/physical).
- Windows cũng cần `dialog_begin/end` rỗng; chỉ macOS làm việc thật.

## 5. Windows

### 5.1 Giữ chỗ (AppBar) và vòng lặp message
- **Chốt [đề xuất, đã kiểm]: `SetWindowSubclass` (comctl32) trên HWND của cửa sổ dock.** Hai hướng khác bị loại: `with_msg_hook` của tao có tồn tại (`tao-0.38.0/src/platform/windows.rs:87`) nhưng tauri 2.13.1 dùng nó cho phím tắt menu (`app.rs:2592–2607`) và không lộ ra cho app; cửa sổ message-only (`HWND_MESSAGE`) **không nhận message broadcast** (`TaskbarCreated`, `WM_DISPLAYCHANGE`, `WM_SETTINGCHANGE`) nên không dùng được cho mục 11.
- Hiện: `SHAppBarMessage(ABM_NEW)` với message callback `WM_APP + n`, cạnh `ABE_RIGHT`; `ABM_QUERYPOS` với `rcMonitor` của **màn hình chính** theo toạ độ màn hình ảo (màn hình chính nằm bên trái màn hình phụ vẫn đúng: `rc.right` giới hạn bằng `primary.right`, trừ khi Explorer đã dời `rc.right` vào trong vì taskbar bên phải), đặt `rc.left = rc.right - width`, `ABM_SETPOS`; di chuyển cửa sổ tới đúng `rc`.
- Ẩn: `ABM_REMOVE` (đúng như Linux bỏ strut khi ẩn, spec tổng 7.1).
- Bảng message mà subclass phải xử lý (đủ hợp đồng AppBar của Microsoft):

| Message | Việc |
|---|---|
| `WM_APP+n` / `ABN_POSCHANGED` | tính lại `QUERYPOS/SETPOS` (có chặn lặp, xem dưới) |
| `WM_APP+n` / `ABN_FULLSCREENAPP` | hạ dock xuống dưới app toàn màn hình khi có, trả lại khi hết |
| `WM_ACTIVATE` | `ABM_ACTIVATE` |
| `WM_WINDOWPOSCHANGED` | `ABM_WINDOWPOSCHANGED` |
| `TaskbarCreated` (đăng ký bằng `RegisterWindowMessageW`) | `ABM_NEW` lại (Explorer khởi động lại) |
| `WM_DISPLAYCHANGE`, `WM_DPICHANGED` | tính lại vị trí và giữ chỗ |
| `WM_STYLECHANGING` | giữ `WS_EX_TOOLWINDOW` (5.2) |
| `WM_ENDSESSION` (`wParam != 0`) | `ABM_REMOVE` **đồng bộ** rồi chuyển tiếp (tao gọi `std::process::exit(0)` ngay trong message này, `event_loop.rs:2343–2355`, bỏ qua `commands::quit`, `RunEvent::Exit` và `Drop`; subclass chạy trước nên kịp gỡ) |
| `WM_DESTROY` | `ABM_REMOVE` + `RemoveWindowSubclass` |

- **Chặn lặp:** `ABM_SETPOS` khiến Explorer gửi lại `ABN_POSCHANGED`. Chỉ gọi `SETPOS`/di chuyển cửa sổ khi `rc` mới khác `rc` đã đăng ký, và bỏ qua `ABN_POSCHANGED` đến trong lúc đang tự `SETPOS`. Phần tính (`rc` mới từ vùng + độ rộng + `rc` hiện tại) là hàm thuần để test không cần Windows thật.
- `commands::quit` (`commands.rs:1131`) hiện chỉ thoát qua app mà không gọi `dock::quit`: **thêm** `DockPlatform::quit(...)` đồng bộ trước `app.exit(0)`, và gọi cả khi thoát do tín hiệu/`RunEvent::ExitRequested` (mục 8.4). Thoát bình thường, cửa sổ bị huỷ và `WM_ENDSESSION` đều dẫn tới `ABM_REMOVE`; nếu không, Explorer giữ dải trống tới khi khởi động lại.
- Crate: `windows = "0.62"` (trùng bản tauri đang dùng) trong `[target.'cfg(windows)'.dependencies]` với feature `Win32_Foundation`, `Win32_Graphics_Dwm`, `Win32_Graphics_Gdi`, `Win32_System_JobObjects`, `Win32_System_Threading`, `Win32_System_SystemInformation`, `Win32_UI_Controls` (comctl32: `SetWindowSubclass`), `Win32_UI_Shell`, `Win32_UI_WindowsAndMessaging`. Plan chỉnh theo lỗi biên dịch thật.

### 5.2 Ẩn khỏi taskbar, Alt+Tab; focus
- `skipTaskbar: true` (đã có) **chưa đủ** cho Alt+Tab, và đặt `WS_EX_TOOLWINDOW` một lần lúc cửa sổ còn ẩn sẽ bị tao xoá: với cửa sổ không có owner tao đặt cờ `ON_TASKBAR`, `WindowFlags::to_window_styles` thêm `WS_EX_APPWINDOW` và không bao giờ thêm `WS_EX_TOOLWINDOW` (`window_state.rs:255–256`), còn mỗi lần đổi cờ (mọi `show()`, `hide()`, `set_always_on_top`) `apply_diff` gọi `SetWindowLongW(GWL_EXSTYLE, …)` ghi đè hết (`window_state.rs:430`).
- **Quy tắc gốc:** áp kiểu mở rộng ở nơi mọi lần ghi đều đi qua. Subclass xử lý `WM_STYLECHANGING` với `wParam == GWL_EXSTYLE`: sửa `STYLESTRUCT.styleNew = (styleNew | WS_EX_TOOLWINDOW) & !WS_EX_APPWINDOW`; ngoài ra `prepare()` đặt một lần lúc đầu. Hàm sửa cờ là hàm thuần (có test đơn vị); kiểm trên máy thật: sau chuỗi `show/hide/show`, `GetWindowLong(GWL_EXSTYLE)` vẫn có `TOOLWINDOW` và không có `APPWINDOW`.
- Focus: hiện bằng phím tắt → `win.set_focus()` **sau** `ShowWindow` (khôi phục nếu đang thu nhỏ). Tao đã làm đủ: `force_window_active` (`window.rs:1527–1553`) gọi `SetForegroundWindow`, nếu bị từ chối thì dùng `SendInput(VK_LMENU)` rồi gọi lại. Phím tắt đăng ký bằng `RegisterHotKey` nên tiến trình được quyền foreground khi nhận `WM_HOTKEY`. **Không dùng `AttachThreadInput`** (có thể treo UI nếu cửa sổ foreground không phản hồi). Giới hạn UIPI: không lấy được focus từ cửa sổ chạy quyền Administrator (cần `uiAccess` và ký), ghi vào README.
- Kiểm chấp nhận: hiện dock bằng phím tắt khi app khác (không phải Administrator) đang focus thì gõ được ngay.

### 5.3 Kính
- **Hợp đồng Rust ↔ trang (áp cho cả macOS và Linux):** `DockPlatform::glass(win)` áp kính gốc **và trả về kết quả thật** `GlassMode`: `Image` (Linux: ảnh nền mờ như hiện nay), `Native` (Acrylic/vibrancy áp được), `Solid` (không áp được). Lệnh mới `glass_mode` trả `{kind}`; trang đặt class `.dock.native` (nền trong suốt) hoặc mặc định `#16171c` đặc (hiện `src/styles/dock.css:9` đặt `#16171c` đặc, che hết kính gốc; Linux `Image` vẫn đi qua `glass_background` như cũ). "Độ trong của kính" (đợt 4, `glass_opacity`) đổi độ đậm của lớp phủ `.dock::before` ở `Image` và `Native`; ở `Solid` bỏ qua (nền đặc, không thấy xuyên). Cách này đóng cả hai hướng sai: trang luôn đặc làm mất kính; trang luôn trong suốt làm Windows 10 thành lớp xuyên thấu.
- Gọi **trực tiếp** `window-vibrancy = "0.8"` (thêm vào `[target.'cfg(any(windows, target_os = "macos"))'.dependencies]`) để thấy `Result`; không dùng `window.set_effects()` vì `tauri-2.13.1/src/vibrancy/windows.rs` nuốt lỗi.
- **Windows 11 build ≥ 22621 (22H2+): Acrylic** `apply_acrylic` → `DWMWA_SYSTEMBACKDROP_TYPE = DWMSBT_TRANSIENTWINDOW` (DWM chính thức, `window-vibrancy-0.8.1/src/windows.rs:62–70`; cảnh báo "giật khi kéo" trong README crate chỉ áp cho nhánh `SetWindowCompositionAttribute` của Windows 10 và Windows 11 build 22000). Chọn Acrylic thay Mica vì dock thường **không có focus** (đang đọc câu trả lời cạnh app khác) và Mica thành xám đặc khi mất focus; Acrylic vẫn mờ. [assistant chốt]
- Windows 10 và Windows 11 build < 22621: **không** áp `SetWindowCompositionAttribute` (giật khi kéo); `glass` trả `Solid` → nền tối đặc.
- Cần `DwmExtendFrameIntoClientArea(-1)` cho `transparent: true` + `decorations: false` để backdrop hiện đủ (tao dùng `DwmEnableBlurBehindWindow` rỗng cho `transparent`, `window.rs:1219–1230`); **[chưa kiểm]**, plan kiểm trên CI bằng ảnh chụp không có được → đưa vào checklist thử tay (mục 12) với đường lui `Solid` nếu `Result` lỗi.

### 5.4 Tiến trình con
- **Job Object cho cả tiến trình Edgemate [đề xuất]:** ngay khi khởi động (trước khi tạo bất kỳ con nào), tạo một Job với `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK` và `AssignProcessToJobObject(job, GetCurrentProcess())`. Mọi tiến trình con và cháu được tạo sau đó **tự vào Job lúc tạo** (không có khoảng hở giữa `spawn()` và gán; không cần `CREATE_SUSPENDED`, vốn không dùng được với `tokio::process::Command` vì không lộ `hThread`). Edgemate chết bằng cách nào cũng được, Windows đóng handle → cả cây (kể cả `node` cháu của shim `.cmd`) chết. Windows 8+ cho Job lồng nhau nên vẫn chạy khi Edgemate đã nằm trong Job khác; nếu `AssignProcessToJobObject` lỗi, ghi stderr và rơi về dưới đây (không chặn khởi động).
- Dừng **một** chat: mỗi con được gán thêm vào một Job con riêng ngay sau khi tạo (kịp vì con vừa tạo chưa sinh cháu đáng kể; lỗi gán thì bỏ qua); `kill_tree()` = `TerminateJobObject` của Job con, và nếu không có Job con thì duyệt cây tiến trình (`CreateToolhelp32Snapshot`) rồi `TerminateProcess` từng cái. Handle Job con do `GuardedChild` giữ tới khi `kill_tree()`/`wait()` xong rồi mới đóng (thay `kill_group` của Unix, hiện là no-op ngoài Unix: `agent/jsonl.rs:193`).
- Terminal đăng nhập (`terminal.rs`) tạo với `CREATE_BREAKAWAY_FROM_JOB` để cửa sổ của người dùng không chết theo Edgemate.
- `CREATE_NO_WINDOW` cho mọi tiến trình con (không nháy cửa sổ console), gồm các lệnh ngắn của đợt 4 (`auth status`, `--version`, `login --status`…).

### 5.5 Tìm CLI và tham số
- `find_program` (`agent/launch.rs:30`): thêm hậu tố theo thứ tự **`.exe`, `.cmd`, `.bat`** (không lấy nguyên `PATHEXT`: có `.VBS`, `.JS`, `.MSC`) và thư mục `%APPDATA%\npm`, `%USERPROFILE%\.local\bin`, `%LOCALAPPDATA%\Microsoft\WinGet\Links`, `%USERPROFILE%\scoop\shims`, và (thay cho `%LOCALAPPDATA%\Programs`, nơi chỉ có thư mục con theo app) thư mục `bin` của từng thư mục con trực tiếp của `%LOCALAPPDATA%\Programs` có tên chứa tên CLI hoặc `Antigravity`. Vị trí cài `agy` trên Windows **[chưa kiểm]**: plan tra tài liệu chính chủ của Antigravity; không tìm được thì thẻ "chưa cài" chỉ hướng dẫn.
- Unix: `find_program` hiện chỉ kiểm `is_file()` (`launch.rs:40`), nên một file không chạy được nằm sớm trong PATH che mất CLI thật. **Sửa:** yêu cầu thêm `mode & 0o111 != 0` (không đổi hành vi Linux với CLI cài đúng).
- **Tham số CLI không còn là "cờ cố định":** `agent/claude.rs:485–493` nối `--resume <id>`, `--model <m>`, `--effort <e>` vào argv; `model`/`effort` đến từ trang (`commands.rs` `send_prompt`) không kiểm, `resume` đến từ SQLite/CLI. Khi chạy shim `.cmd`, Rust ≥1.77.2 từ chối ký tự không thoát được (lỗi `InvalidInput`), nhưng `cmd.exe` vẫn mở rộng `%VAR%` và các ký tự `& | ^ < > ! "` còn nhạy. **Quy tắc gốc:** một hàm `agent::argcheck::safe_arg(&str) -> bool` trong `process.rs` (áp cho mọi OS, trước khi tạo con): chỉ `[A-Za-z0-9._:/@+\[\]-]`, dài 1..=128, không bắt đầu bằng `-`. `model`/`effort`/`resume` sai thì trả lỗi `StartFailed` rõ ràng, không tạo tiến trình. Plan kiểm mọi giá trị model/effort/id có thật trong fixture và danh mục (ví dụ `claude-opus-4-1[1m]`) đều qua; test Linux hiện có không đổi kỳ vọng. Sửa câu "Edgemate chỉ truyền cờ cố định" trong tài liệu thành đúng như trên. Prompt vẫn đi qua stdin (không ở argv).
- Tuỳ chọn không làm ở đợt này: giải shim npm `.cmd` thành `node.exe <script.js>` để bỏ hẳn `cmd.exe` [chấp nhận, mục 15].
- Lệnh cài chính chủ trong thẻ "chưa cài": bảng ở 8.3.

### 5.6 Khác
- Phím tắt mặc định `Ctrl+Alt+A` (spec tổng 7.1). Ghi chú README: một số bàn phím châu Âu coi Ctrl+Alt là AltGr.
- `edgemate --toggle`: plugin single-instance chuyển tham số sang bản đang chạy (đã có). **Khi Edgemate chưa chạy**, `--toggle` khởi động app và hiện dock ngay (hiện `setup()` bỏ qua tham số, app khởi động ẩn): sửa chung cho 3 OS (`std::env::args().any(|a| a == "--toggle")` → `shell::show` sau `setup`); Linux chỉ khác ở chỗ lần `--toggle` đầu giờ hiện dock thay vì không làm gì.
- Terminal để đăng nhập (đợt 4): mục 8.3.
- Mở cùng máy: plugin autostart (registry `Run`).

## 6. macOS

### 6.1 Panel
- `ActivationPolicy::Accessory` lúc khởi động (trong `prepare`): không icon Dock, không có trong Cmd+Tab.
- Cửa sổ dock là **NSPanel không kích hoạt** (`NonactivatingPanel`), mức nổi (floating), `canBecomeKeyWindow = true`, `canBecomeMainWindow = false`, `collectionBehavior = CanJoinAllSpaces | FullScreenAuxiliary | IgnoresCycle`.
- **Hiện/focus không kích hoạt app:** `DockPlatform::show/focus` dùng `makeKeyAndOrderFront`/`orderFrontRegardless` + `makeKey` và `makeFirstResponder(WKWebView)` để gõ được ngay; **không** gọi `win.set_focus()` của tao (nó `activateIgnoringOtherApps(true)`). Tương tự `shell::focus_dock` (gọi từ `Dock.svelte` khi `pointerdown`).
- **Cách làm, theo thứ tự thử [assistant chốt]:** (1) `tauri-nspanel` (nhánh v2) ghim vào một commit đã chạy được với tauri 2.13/tao 0.38. Rủi ro cụ thể đã kiểm: `TaoWindow` là lớp con `NSWindow` do `define_class!` sinh ra **có ivar Rust** (`window.rs:46–95`), và `tauri-nspanel` đổi lớp bằng `object_setClass`; nếu `NSPanel` chiếm bố cục bộ nhớ khác thì hỏng bộ nhớ. Plan thêm test khởi động (tạo cửa sổ, đổi sang panel, hiện/ẩn 100 lần, không crash; so `class_getInstanceSize` của lớp mới với `TaoWindow`) chạy trên CI macOS **[chưa kiểm: runner có window server không]**. (2) Nếu (1) không qua: dùng **cửa sổ `TaoWindow` nổi + `Accessory` + `CanJoinAllSpaces | FullScreenAuxiliary`, có kích hoạt app khi focus** — đơn giản, chắc chắn nhận `Cmd+C/V`, đánh đổi: hiện dock sẽ kích hoạt Edgemate (có thể kéo người dùng khỏi Space toàn màn hình). README ghi giới hạn này nếu rơi vào (2). Không tự viết `NSPanel` bằng `objc2-app-kit` rồi chuyển webview sang (nhiều mã native không kiểm được ở đây).
- **Phím sao chép/dán trong panel không kích hoạt:** menu bar lúc đó thuộc app khác nên `Cmd+C/V/X/A/Z` có thể không tới `WKWebView`. Cách làm: dựng một menu ứng dụng có mục Edit chuẩn (`PredefinedMenuItem` copy/paste/cut/select-all/undo/redo) để phím tắt có chỗ đi; **[chưa kiểm]**, nếu không chạy thì chuyển `Cmd+C/V/X/A/Z` thành lệnh của trang (`document.execCommand`, `navigator.clipboard`) bằng bắt `keydown` trên macOS. Mục thử tay bắt buộc: dán chữ và ảnh vào ô nhập khi dock không kích hoạt.
- Vị trí: mép phải của vùng làm việc (`visibleFrame`) màn hình chính; cao bằng nó. Không giữ chỗ (macOS không cho; spec tổng 7.1).

### 6.2 Kính và menu bar
- Vibrancy `NSVisualEffectView` (vật liệu HUD) qua `window-vibrancy` **với `state = Active`** (mặc định `FollowsWindowActiveState`, mà app panel không bao giờ "active", nên sẽ thành xám đặc); cần cửa sổ trong suốt. `apply_vibrancy(...)` trả `Err` thì `glass` trả `Solid`. Cờ `macOSPrivateApi: true` giữ trong cấu hình macOS (tauri 2.13 vốn đã luôn bật, không hại).
- Icon menu bar dạng **template** đơn sắc đen + alpha, 22 px và `@2x` 44 px (thêm vào `src-tauri/icons`, nạp bằng `include_bytes!` trên macOS), gọi `TrayIconBuilder::icon_as_template(true)` (`shell.rs:126` hiện dùng icon màu của app); menu như tray Linux.

### 6.3 Tiến trình con: guard
macOS không có `PR_SET_PDEATHSIG`. **[đề xuất]** Một tiến trình canh (**guard**): chính binary Edgemate chạy với `--guard`.
- **Vào guard trước mọi thứ:** `main.rs` (`#[cfg(unix)]`) kiểm `--guard` ở dòng đầu và chạy `guard::run()` **mà không đụng Tauri/AppKit/single-instance** (nếu không, tiến trình guard sẽ nối vào socket single-instance, gọi `shell::on_second_instance` làm dock bật lên rồi `exit(0)`, hoặc khởi tạo cửa sổ/WebView/SQLite thứ hai).
- **Cách tạo:** `process.rs` tạo guard một lần khi khởi động với `stdin(Stdio::piped())`, `stdout/stderr(Stdio::null())`, `process_group(0)` (nhóm riêng, nên `Ctrl+C` trong terminal không giết nó trước app), guard bỏ qua `SIGINT/SIGTERM/SIGHUP`. Đầu ghi của pipe là `ChildStdin` của std, mặc định `O_CLOEXEC`; có test kiểm CLI con **không** kế thừa đầu ghi (nếu kế thừa, pipe không bao giờ EOF khi app chết và guard vô dụng).
- **Giao thức** (dòng ASCII, mỗi dòng ≤ 64 byte, tối đa 64 nhóm đang theo dõi, vượt thì từ chối dòng đó): `+ <pgid>\n` đăng ký, `- <pgid>\n` bỏ đăng ký, `Q\n` thoát sạch. Guard chỉ chấp nhận `pgid > 1 && pgid != pgid_của_guard && pgid != pid_cha` (`kill(-1, SIGKILL)` giết cả phiên đăng nhập của người dùng, nên kiểm cứng). Pipe EOF mà không có `Q`: `SIGKILL` cho `-pgid` mọi nhóm còn đăng ký rồi thoát. `Q` thì thoát, không giết gì.
- **Tránh tái dùng PID:** `process.rs` gửi `- <pgid>` **ngay khi `child.wait()` trả về** (trước khi OS có thể cấp lại PID), kể cả ở lệnh ngắn của đợt 4. Mỗi CLI con vẫn chạy trong nhóm riêng (`process_group(0)`, đã có).
- **Thoát bình thường:** `commands::quit` đợi `mgr.shutdown_all()`, `catalogs.shutdown()` và các lệnh một lần xong, rồi mới gửi `Q\n` và đóng pipe (đóng sớm làm guard `SIGKILL` các CLI còn đang ghi dở).
- Test: tích hợp trên Unix chạy `env!("CARGO_BIN_EXE_edgemate")` với `--guard`: đăng ký một nhóm `node` treo, đóng stdin, kiểm nhóm chết; kiểm `pgid` 0/1 bị từ chối; kiểm `Q` không giết.
- Lý do không chọn: shell `sh -c 'while kill -0 …'` cho từng con (thêm một tiến trình mỗi CLI, kiểm theo giây); quét tiến trình mồ côi lúc mở lại (vẫn sót tới lần mở sau).
- Linux giữ `setpriv --pdeathsig` hiện có; guard chỉ bật trên macOS (và Linux khi không có `setpriv`).

### 6.4 PATH khi mở từ Finder
- App mở từ Finder chỉ có PATH tối thiểu; CLI cài qua npm là script `#!/usr/bin/env node` nên `node` cũng phải tìm thấy.
- **Chỉ macOS** [đề xuất, thu hẹp so với bản đầu để Linux không đổi]: đọc PATH của shell đăng nhập một lần, bất đồng bộ, kết quả vào một `OnceCell<OsString>` dùng chung. `setup()` (tray, phím tắt) **không chờ**; `refresh_all_catalogs` (`lib.rs:97`) và `process.rs` chờ nó tối đa 3 giây (nếu không, các thăm dò đầu chạy với PATH nhỏ, thất bại `NotFound` và bị ngưng `RETRY_SECS = 60`, `catalog.rs:272`).
- Cách đọc: lấy `$SHELL`, chỉ nhận nếu có trong `/etc/shells`, chia theo tên file: `zsh`/`bash`/`sh` → `-lic 'printf …; printenv PATH; printf …'` (in PATH giữa hai dấu mốc); `fish` → `-lc 'printf …; string join : $PATH; printf …'`; khác hoặc không hợp lệ → `/bin/zsh`. Luôn `stdin(Stdio::null())`, `process_group(0)`, hết 3 giây thì `kill(-pgid, SIGKILL)` rồi bỏ.
- **Không bao giờ `std::env::set_var`** (`unsafe` trong edition 2024, UB khi có luồng khác). PATH đã gộp được truyền qua `Command::env("PATH", …)` trong `process.rs` cho mọi con.
- `find_program` thêm thư mục của nvm (`~/.nvm/versions/node/*/bin`: ưu tiên bản `~/.nvm/alias/default` nếu giải được; không thì sắp theo **(major, minor, patch) số, giảm dần**, không theo thứ tự chữ vì `v9` đứng trước `v22`), fnm, volta, bun, pnpm.
- Linux: không đổi (không đọc PATH shell; test không bao giờ chạy `$SHELL -ilc`).

### 6.5 Khác
- Phím tắt mặc định: spec tổng ghi `Option+A`, nhưng đăng ký `Option+A` toàn cục thì người dùng không gõ được `å` ở mọi app. **`Ctrl+Option+A`** [assistant chốt, mục 14].
- `--toggle`: README chỉ đường dẫn binary bên trong (`Edgemate.app/Contents/MacOS/edgemate --toggle`); `open -a` không chuyển tham số. Cold start: 5.6.
- Terminal để đăng nhập (đợt 4): mục 8.3.
- Mở cùng máy: plugin autostart (LaunchAgent).
- Dán ảnh: mục 8.3 (7).

## 7. Linux

- Không đổi hành vi. Mặc định phím tắt giữ `Ctrl+Alt+A` (Super bị menu Cinnamon chiếm; spec tổng 7.1 ghi Super+A — sửa spec tổng theo mã [assistant chốt]).
- **Cấu hình theo OS và bẫy RFC 7396:** tauri gộp `tauri.{linux,windows,macos}.conf.json` vào `tauri.conf.json` bằng JSON Merge Patch (`tauri-utils-2.11.1/src/config/parse.rs:170–185`), thay **cả mảng** `app.windows`. Một tệp chỉ có `{"app":{"windows":[{"transparent":true}]}}` sẽ xoá `label: "dock"`, `decorations`, `skipTaskbar`, `visible`, `alwaysOnTop`…. Quy tắc: `tauri.windows.conf.json` và `tauri.macos.conf.json` mang **nguyên** `app.windows[0]` (bản sao đầy đủ của `tauri.conf.json` cộng `"transparent": true`); `tauri.linux.conf.json` chỉ cần nếu có khác (Linux **không** đặt `transparent`: giữ nguyên hành vi). Một test Rust đọc cả ba/bốn tệp và kiểm `windows[0]` của bản OS bằng bản gốc trừ `transparent` (chống lệch khi sửa một nơi).
- `bundle.targets` đặt theo OS ở các tệp này (mục 9), không còn `"all"`.

## 8. Chức năng đợt 2–4 trên Windows/macOS, và test

### 8.1 Ràng buộc
Cài đặt là panel trong dock (mục 2.7). Nếu sau này đổi thành cửa sổ riêng, phạm vi đợt 5 tăng (cửa sổ thứ hai cũng cần ẩn taskbar, kính, thứ tự panel) và phải làm lại spec này.

### 8.2 Thoát từ hệ điều hành
`lib.rs` hiện dùng `.run(generate_context!())` không xử lý `RunEvent::ExitRequested`. Trên macOS menu mặc định có `Cmd+Q`, và đăng xuất gửi `applicationShouldTerminate:` → `RunEvent::ExitRequested { code: None, .. }`, đều **bỏ qua** `commands::quit` (không tắt agent, không `dock::quit`, không ghi nốt lịch sử). Đổi thành `.build(...)?.run(|app, ev| …)`: gặp `ExitRequested { code: None, api, .. }` thì `api.prevent_exit()` và gọi `commands::quit(app, force)` với `force = true` khi hệ điều hành đang tắt máy/đăng xuất (đã có `QuitFrom::Signal` → `quit_is_forced`), `false` khi người dùng bấm `Cmd+Q`. `RunEvent::ExitRequested` do chính `commands::quit` gọi (`code: Some(_)`) thì cho qua.

### 8.3 Từng chỗ lệch
1. **Phím tắt trong dock (đợt 4 mục 9):** `hotkey_new_chat` mặc định `Ctrl+N` đè phím điều khiển con trỏ kiểu Emacs của macOS trong `<textarea>`. Mặc định trên macOS: **`Cmd+N`** và **`Cmd+Shift+M`** (`hotkey_model`) [assistant chốt]; Windows/Linux giữ `Ctrl+N`, `Ctrl+Shift+M`. `config.rs` chọn mặc định theo OS; bộ so phím của trang nhận `Cmd` = `metaKey`. Chữ gợi ý `"Ctrl+Alt+A"` viết cứng trong `Dock.svelte:682,703` đổi thành giá trị mặc định lấy từ cấu hình.
2. **Ngôn ngữ tray:** `shell::is_vi` (`shell.rs:111`) chỉ đọc `LC_ALL/LC_MESSAGES/LANG`, không có trên Windows và khi mở từ Finder → tray tiếng Anh khi trang tiếng Việt. Thêm crate `sys-locale` (`get_locale()`) làm nguồn khi biến môi trường không có; Linux đọc biến môi trường trước như hiện nay.
3. **Nhãn thư mục:** `Dock.svelte:198` tách theo `"/"`, hỏng với `C:\Users\a\proj`. Tách theo `/[/\\]/`.
4. **Terminal đăng nhập (`terminal.rs`):** mã hiện có đã **không** chờ terminal ("The terminal is not waited for: the caller reads the sign-in state instead", `terminal.rs:31–32`), tức là hoàn tất đăng nhập được xác định bằng đọc lại trạng thái (↻/tự thăm dò), không bằng mã thoát; spec không đổi điều này trên Windows/macOS. Windows: `wt` nếu có, không thì `cmd /c start "" cmd /k <bin> <args>`, chỉ tham số cố định, plan kiểm với đường dẫn có dấu cách bằng test dùng fake. **macOS: không dùng `osascript … tell application "Terminal"`** (cần quyền Automation/TCC và `NSAppleEventsUsageDescription`, hỏng lặp lại với bản ký ad-hoc). Thay bằng: ghi một file `.command` tạm (quyền `0700`, trong thư mục dữ liệu của app, tên ngẫu nhiên, chứa đúng một lệnh với đường dẫn đã trích dẫn) rồi `open -a Terminal <file>`; xoá file sau khi trạng thái đăng nhập đổi hoặc khi thoát. Cả hai: không mở được terminal nào → thẻ hiện lệnh để người dùng tự chép.
5. **Hộp thoại chọn thư mục:** `pick_folder` và `choose_default_folder` mở `NSOpenPanel` có thể bị panel nổi che hoặc không có focus dưới `Accessory`. Bao bằng `DockPlatform::dialog_begin/dialog_end` (macOS: hạ mức panel về bình thường và kích hoạt app trong lúc hộp thoại mở, đưa lại khi đóng; đây là thao tác người dùng chủ động nên chấp nhận kích hoạt).
6. **Lệnh cài chính chủ và `hint_for(NotFound)`:** `hint_for(.., NotFound)` hiện trả `"which {cli}"` (`agent/mod.rs`; test ở `manager.rs`, `codex_fake.rs`, `claude_fake.rs`, `agent/mod.rs` kiểm chuỗi này). Giữ nguyên trên Linux/macOS; **Windows trả `where {cli}`** (gắn `#[cfg]`, test Linux không đổi). Thẻ "chưa cài" thêm dòng **lệnh cài chính chủ** từ một bảng cố định theo CLI (không lấy từ đầu ra CLI): `claude` → `npm install -g @anthropic-ai/claude-code`; `codex` → `npm install -g @openai/codex`; `agy` → chỉ liên kết trang tải chính chủ của Antigravity (**[chưa kiểm]** có lệnh cài chuẩn không; plan tra tài liệu). Cùng một lệnh cho mọi OS (đều qua npm cần Node; thẻ nói rõ). Bảng nằm ở `agent/mod.rs`, có test chống để chuỗi lạ.
7. **Dán ảnh macOS:** `arboard 3.7.0` `get_image()` chỉ đọc `NSPasteboardTypeTIFF` (`osx.rs:225–231`), bỏ sót clipboard chỉ có PNG (ảnh chụp màn hình, vài app). Trên macOS đọc `NSPasteboardTypePNG` trước (qua `objc2-app-kit`), rồi mới `arboard`. Windows dùng `arboard` như hiện có (có thể `CF_DIB`/PNG; plan kiểm bằng clipboard giả hoặc checklist thử tay). Linux giữ GTK như hiện có.
8. **Tên giới hạn tiến trình:** guard không chiếm chỗ `MAX_LIVE = 4`; các thăm dò đợt 4 vẫn qua `probe_permit` (mục 3.1).

### 8.4 Test chạy trên 3 OS
- Gắn `#[cfg(unix)]` / `#[cfg(target_os = "linux")]` cho phần chỉ có nghĩa trên Linux/Unix, cụ thể (đã kiểm hiện không có cfg): `attachments.rs:442,493,515,526` (`std::os::unix::fs::symlink`), `attachments.rs:449` và `commands.rs:1108,1149,1172,1219` (`PermissionsExt`), `tests/jsonl.rs:136` (`libc::kill`), `acp_fake.rs:1038` (`pgrep -f`). Các test này vẫn chạy nguyên trên Linux/macOS; Windows có bản tương đương khi làm được (ví dụ liên kết thư mục bằng `std::os::windows::fs`, cần quyền nên cho phép bỏ qua nếu không tạo được).
- `tests/fixtures/jsonl-echo.mjs:11,22` gọi `spawn("sleep", ["30"])` (không có trên Windows): thay bằng `spawn(process.execPath, ["-e", "setTimeout(()=>{},30000)"])`. Fixture `node` còn lại chạy trên cả 3 OS (CI cài Node); `find_program` tìm `node.exe` trên Windows.
- **Một hàm `process_running(pid: u32) -> bool` duy nhất** (thay `agent/catalog.rs:491` chỉ đọc `/proc`) dùng chung cho `catalog.rs` (`shutdown()`, `:482–487`) và 5 file test (`acp_fake.rs:34`, `jsonl.rs:21`, `codex_fake.rs:38`, `claude_fake.rs:38`, `catalog_fake.rs:93,140`): Linux `/proc` (như nay, kể cả trạng thái zombie); **macOS: `kill(pid, 0)` cộng `ps -o stat= -p <pid>`, trạng thái `Z` coi là đã chết** (macOS không có `/proc`, và `kill(pid,0)` thành công với zombie nên các vòng chờ sẽ treo tới hết giờ); Windows `OpenProcess` + `GetExitCodeProcess != STILL_ACTIVE`.
- Test mới cho mỗi OS (chạy trên CI của OS đó): hàm thuần tính vị trí từ vùng làm việc; hàm thuần AppBar (`rc` mới, chặn lặp, sửa `exstyle`) **không điều kiện**; các lệnh `SHAppBarMessage` thật chỉ chạy khi `FindWindowW("Shell_TrayWnd")` có (runner `windows-latest` thường không có Explorer, `ABM_NEW` trả `FALSE`); tiến trình con chết khi tiến trình cha bị giết (Windows Job Object; macOS guard, 6.3) dùng fixture `node` treo; test quy tắc một cửa tạo tiến trình (3.1); test `safe_arg`.
- Linux chạy đủ bộ test hiện có trên CI; Windows/macOS chạy `cargo test` (phần đã gắn điều kiện) + vitest. `tests/live_cli.rs` **không** chạy trên CI (dùng tài khoản thật).

## 9. CI và Releases

- Không có repo GitHub trong đợt này [chủ dự án]. Workflow được viết và kiểm cú pháp tại máy (`actionlint`); chạy thật khi chủ dự án tạo repo và yêu cầu push.
- Toolchain: Rust stable **≥ 1.88** (`agent-client-protocol-5.9.0` đặt `rust-version = "1.88.0"`; edition 2024 chỉ cần 1.85 nhưng 1.88 mới đủ). Ghi vào CI, README, `rust-version` của `src-tauri/Cargo.toml`.
- **`.github/workflows/ci.yml`:** mỗi push và PR; `permissions: contents: read`; ma trận `ubuntu-22.04`, `windows-latest`, `macos-latest`; bước: `npm ci`, `npm run check`, `npx vitest run`, `cargo test` (trừ `live_cli`), `cargo build`. Ubuntu cài `libwebkit2gtk-4.1-dev libappindicator3-dev librsvg2-dev patchelf xdg-utils` (và gói Tauri prerequisites yêu cầu). Cache Rust. Thêm bước kiểm phiên bản (dưới).
- **`.github/workflows/release.yml`:** khi đẩy tag `v*`, và `workflow_dispatch` (chạy thử: build và tải gói lên artifact của run, **không** tạo GitHub Release; thay cho tag thử). `tauri-apps/tauri-action@v1` ghim theo commit SHA đầy đủ (plan tra SHA lúc viết). Cấu trúc để không tạo hai bản nháp song song:
  1. job `verify`: `github.ref_name == v<version>` và `version` trong `package.json`, `src-tauri/tauri.conf.json`, `src-tauri/Cargo.toml` (đúng cái `env!("CARGO_PKG_VERSION")` mà `catalog.rs:115` nhúng) trùng nhau; sai thì dừng;
  2. job `create-release` (`permissions: contents: write`, chỉ job này và job tải gói): tạo **một** bản nháp, xuất `release_id`;
  3. ma trận build 4 nhánh truyền `releaseId` cho `tauri-action` (`retryAttempts: 3`): Ubuntu `deb,appimage`; Windows `msi,nsis`; macOS `dmg` hai lần (`--target aarch64-apple-darwin`, `--target x86_64-apple-darwin`; `macos-latest` là arm64 nên cài thêm `rustup target add x86_64-apple-darwin`) [đã chốt — mục 14]. 6 file gói;
  4. job cuối tạo và tải `SHA256SUMS.txt` lên cùng bản nháp. Chủ dự án tự bấm Publish.
  Không ký; macOS ký ad-hoc bằng `signingIdentity: "-"` trong `tauri.macos.conf.json` (đã kiểm: `codesign -s -`, không notarize, không cần secret Apple, áp cho cả hai kiến trúc); **[chưa kiểm]** app Intel ad-hoc có mở được sau khi tải về không, ghi vào checklist.
- `bundle.targets` không còn `"all"` (tránh `.rpm`, `.app` lẻ), đặt theo OS ở các tệp cấu hình riêng (mục 7).
- Không có bí mật nào trong workflow ngoài `GITHUB_TOKEN`; `permissions` tối thiểu như trên.
- Tạo repo GitHub, push, tag: chỉ khi chủ dự án yêu cầu (quy tắc hiện có; remote `github-personal`).

## 10. README

- Một đoạn Edgemate là gì (dock hỏi nhanh nhiều agent, chỉ gọi CLI chính chủ) và ảnh chụp.
- Yêu cầu: đã cài và đăng nhập ít nhất một trong `claude`, `codex`, `agy` (kèm lệnh cài chính chủ, bảng ở 8.3).
- Cài đặt theo OS: Linux (`.deb`, `.AppImage`), Windows (`.msi`/`.exe`; cảnh báo SmartScreen → "More info → Run anyway"), macOS (`.dmg`; app chưa ký). **Cách mở app macOS chưa ký:** macOS 15 Sequoia trở lên đã bỏ cách "chuột phải → Open": mở app một lần → bấm **Done** → **System Settings → Privacy & Security → Open Anyway**; macOS 14 trở xuống vẫn dùng chuột phải → Open. Hoặc lệnh hẹp hơn `xattr -dr com.apple.quarantine /Applications/Edgemate.app` (không dùng `xattr -cr` vì xoá mọi thuộc tính mở rộng). Windows và macOS ghi **"thử nghiệm"**. Kèm cách kiểm `SHA256SUMS.txt`.
- Phím tắt mặc định từng OS (cả phím trong dock trên macOS, 8.3.1); Wayland và `--toggle`; dock ở màn hình chính; giới hạn UIPI trên Windows (5.2); giới hạn guard và kích hoạt app nếu rơi vào đường lui (6.1, 11).
- Quyền riêng tư: không proxy, không đọc token, lịch sử chỉ trên máy; **đổi agent giữa chừng gửi nguyên văn các dòng lệnh trước và 2.000 ký tự cuối của đầu ra lệnh cho nhà cung cấp của agent mới** (đợt 3 mục 11.7), phần chat cũ chỉ gửi cho agent người dùng chuyển sang.
- Quyền của agent: tự động hết (đọc/sửa file, chạy lệnh) — nói rõ.
- Build từ mã nguồn (Rust ≥ 1.88, Node); chạy test; giấy phép MIT (file `LICENSE` ở gốc repo, thêm ở đợt này).
- Có bản tiếng Việt và tiếng Anh **[đề xuất → assistant chốt: `README.md` tiếng Anh, `README.vi.md` tiếng Việt]**.

## 11. Lỗi và trường hợp biên

- Explorer khởi động lại khi dock đang hiện → AppBar mất đăng ký; nhận `TaskbarCreated` → đăng ký lại.
- Đổi độ phân giải / scale khi dock đang hiện → tính lại vị trí và giữ chỗ (Windows `ABN_POSCHANGED`/`WM_DISPLAYCHANGE`/`WM_DPICHANGED`; macOS thông báo đổi màn hình).
- Màn hình chính đổi (cắm màn hình) → dock theo màn hình chính mới ở lần hiện tiếp theo.
- Guard macOS không khởi động được → app vẫn chạy, ghi stderr, Thoát bình thường vẫn tắt hết; README ghi giới hạn. Job Object Windows gán lỗi → ghi stderr, vẫn dừng được từng chat (5.4).
- Đọc PATH shell đăng nhập quá 3 giây hoặc lỗi → dùng PATH hiện có + thư mục mặc định.
- CLI cài kiểu không chuẩn → thẻ "chưa cài" kèm lệnh cài; đường dẫn tuỳ chỉnh là việc của đợt sau (đợt 4 mục 2).
- `model`/`effort`/`resume` không qua `safe_arg` → lỗi bắt đầu rõ ràng, không chạy tiến trình (5.5).
- Panel macOS rơi vào đường lui có kích hoạt app (6.1) → ghi trong README.

## 12. Kiểm chấp nhận

- Linux: toàn bộ test và cách dùng hiện có không đổi.
- Tại máy: test Linux xanh; `cargo check` cho `x86_64-pc-windows-gnu` (khi cài được target) để bắt lỗi biên dịch mã Windows; workflow qua `actionlint`; test quét quy tắc một cửa tạo tiến trình xanh; test lệch cấu hình OS xanh.
- Khi có repo (chủ dự án yêu cầu push): CI xanh trên 3 OS; chạy `workflow_dispatch` của Release kiểm đủ 6 gói + `SHA256SUMS.txt` trong artifact, rồi mới tới tag thật (không cần tag thử `v0.0.0-test`, vốn sẽ không qua bước `verify`).
- Windows/macOS: không có máy thật → checklist thử tay trong README/`docs/` cho người có máy (hiện bằng phím tắt và gõ ngay, giữ chỗ/đè đúng, ẩn khỏi taskbar/Alt+Tab/Cmd+Tab **sau nhiều lần hiện/ẩn**, kính **kể cả khi dock không có focus**, tray, dán chữ và ảnh khi dock không kích hoạt (macOS), gửi một câu cho mỗi CLI **gồm `agy`**, Thoát tắt hết, giết app bằng Task Manager/`kill -9` thì mọi CLI (kể cả `agy`) cũng chết, `Cmd+Q`/đăng xuất vẫn tắt agent, chọn thư mục hiện trước dock).

## 13. Các hướng đã cân nhắc

| Chủ đề | Hướng | Chọn |
|---|---|---|
| Giữ chỗ Windows | AppBar / cửa sổ luôn trên cùng đè mép | AppBar (spec tổng 7.1) |
| Message AppBar | `SetWindowSubclass` / `with_msg_hook` / cửa sổ message-only | Subclass, hai hướng kia không dùng được (5.1) |
| Ẩn Alt+Tab Windows | đặt `TOOLWINDOW` một lần / chặn `WM_STYLECHANGING` | Chặn `WM_STYLECHANGING` (tao ghi đè mỗi lần đổi cờ) |
| Panel macOS | `tauri-nspanel` / tự viết `NSPanel` / cửa sổ nổi có kích hoạt | `tauri-nspanel` ghim commit; không qua test thì cửa sổ nổi có kích hoạt **[assistant chốt]** |
| Con chết theo cha macOS | guard qua pipe / shell canh từng con / quét mồ côi | Guard **[đề xuất]** |
| Con chết theo cha Windows | Job Object theo từng con sau spawn / Job cho cả tiến trình Edgemate / theo dõi PID | Job cho cả Edgemate (không có khoảng hở) + Job con để dừng một chat |
| Tạo tiến trình | mỗi nơi tự làm / một cửa `agent/process.rs` | Một cửa, có test quét |
| Kính Win11 | Mica / Acrylic DWM (22H2+) | Acrylic **[assistant chốt]** |
| Hợp đồng kính | trang tự đoán / Rust trả `GlassMode` | `GlassMode` |
| Cấu hình theo OS | patch từng phần / nguyên `windows[0]` | Nguyên `windows[0]` + test lệch (RFC 7396 thay cả mảng) |
| Terminal macOS | `osascript` Terminal / `.command` + `open -a Terminal` | `.command` (không cần quyền Automation) |
| Quyền tạo bản nháp release | mỗi nhánh ma trận tự tạo / job tạo một bản nháp | Một bản nháp (tránh trùng) |
| Gói macOS | hai `.dmg` theo kiến trúc / một universal | Hai `.dmg` **[đã chốt — mục 14]** |

## 14. Các câu đã chốt

Chủ dự án giao assistant tự chốt (2026-12-15) và sẽ phản hồi sau khi thử. Ba mục đầu giữ nguyên từ bản trước:
1. Phím tắt mặc định macOS: **`Ctrl+Option+A`** (spec tổng 7.1 sửa theo).
2. Repo GitHub: **chưa tạo trong đợt này**. Workflow CI/Release được viết và kiểm cú pháp tại máy (`actionlint` nếu có); chạy thật khi chủ dự án tạo repo và yêu cầu push.
3. macOS: **hai `.dmg`** (Apple Silicon, Intel).

Các câu reviewer nêu thêm, **[assistant chốt]**:
4. **Phím trong dock trên macOS:** `Cmd+N` (chat mới) và `Cmd+Shift+M` (đổi model); Windows/Linux giữ `Ctrl+N`, `Ctrl+Shift+M`. Lý do: `Ctrl+N` trong `<textarea>` của macOS là "xuống dòng" kiểu Emacs; `Cmd` là phím quen thuộc của macOS. Đổi được trong Cài đặt như mọi phím khác.
5. **Cài đặt là panel trong dock** (đợt 4 mục 8.1, đã đúng như mã). Lý do: một cửa sổ nên Windows/macOS chỉ phải xử lý một dock; thêm cửa sổ thứ hai nhân đôi việc ẩn taskbar, kính, thứ tự panel.
6. **Kính Windows 11 22H2+: Acrylic (DWM `TRANSIENTWINDOW`)**, Windows 10 và Windows 11 cũ: nền tối đặc. Lý do: dock hay nằm ở trạng thái không focus và Mica thành xám đặc khi mất focus; nhánh DWM của Acrylic không giật khi kéo (chỉ nhánh cũ giật).
7. **Panel macOS:** thử `tauri-nspanel` ghim commit; nếu test khởi động/bộ nhớ không qua thì dùng **cửa sổ nổi `TaoWindow` có kích hoạt app khi focus** (không tự viết `NSPanel`). Lý do: giữ phím `Cmd+C/V` chắc chắn chạy và ít mã native không kiểm được khi không có máy macOS; đánh đổi là hiện dock có thể kéo người dùng khỏi Space toàn màn hình, ghi vào README.
8. **Xác nhận các `[đề xuất]`:** (a) sửa spec tổng 7.1 `Super+A` → `Ctrl+Alt+A` cho Linux; (b) `README.md` tiếng Anh + `README.vi.md` tiếng Việt; (c) phát hành `SHA256SUMS.txt` cùng các gói chưa ký.

## Phụ lục A. Nguồn tra cứu

- Mã hiện có: `dock/{mod,x11,geometry}.rs` (strut `_NET_WM_STRUT_PARTIAL`, `_NET_ACTIVE_WINDOW`; hàm `show/hide/prepare/focus`), `shell.rs` (`show_now`, `is_vi`, tray), `glass.rs` (gsettings, nền đặc ngoài Linux), `src/styles/dock.css:9` (`.dock` nền `#16171c`), `agent/launch.rs` (`setpriv --pdeathsig`, `find_program`), `agent/jsonl.rs:37,193` (`process_group(0)`, `kill_group` no-op ngoài Unix), `agent/acp.rs:284` (`AcpAgent::new`), `agent/claude.rs:485–493` (`--resume/--model/--effort`), `provider.rs:173–182` (một lần), `terminal.rs`, `agent/catalog.rs:482–491` (`/proc`), `commands.rs:1131` (`quit`), `config.rs` (`Ctrl+Alt+A`, `Ctrl+N`, `Ctrl+Shift+M`), `Settings.svelte`.
- `Cargo.lock`: tauri 2.13.1, tauri-runtime-wry 2.14.0, tao 0.38.0, windows 0.62.2, window-vibrancy 0.8.1 (đã kéo theo tauri), objc2 0.6.5, objc2-app-kit 0.3.2, agent-client-protocol 5.9.0, arboard 3.7.0.
- Mã crate đã đọc: `tao-0.38.0` (`window_state.rs`, `event_loop.rs` `WM_ENDSESSION`, `macos/window_delegate.rs`), `tauri-utils-2.11.1/src/config/parse.rs`, `window-vibrancy-0.8.1/src/windows.rs` và `README.md`, `agent-client-protocol-5.9.0` (`ByteStreams`, `rust-version`), `arboard-3.7.0/src/platform/osx.rs`.
- Tài liệu: Tauri v2 "Distribute → GitHub pipelines" (v2.tauri.app/distribute/pipelines/github), README `tauri-apps/tauri-action`, README `tauri-apps/window-vibrancy`, README `ahkohd/tauri-nspanel`, Win32 `SHAppBarMessage`, Job Objects, message-only windows.

## 15. Sửa sau review spec (2026-12-15)

Nguồn: `.superpowers/sdd/2026-12-15-edgemate-plan-5/REVIEW-spec.md`. Mọi khẳng định Critical/Important đã kiểm với mã trong repo hoặc mã crate; không có khẳng định nào sai hoàn toàn (hai chỗ đúng một phần ghi rõ).

- C1 — đúng (`acp.rs:284`, `AcpAgent` không lộ PID). Thêm 3.1 "một cửa tạo tiến trình" `agent/process.rs` cho jsonl, provider, acp; acp chuyển sang `ByteStreams`; lệnh một lần của đợt 4 cũng được bảo vệ; test quét quy tắc; 5.4/6.3 áp cho mọi con.
- C2 — đúng (`main.rs` vào thẳng `run()`, có single-instance). 6.3 viết lại: chặn `--guard` đầu `main.rs`, pipe qua `stdin` (CLOEXEC), giao thức dòng ASCII có giới hạn, kiểm `pgid > 1`, bỏ đăng ký ngay khi `wait()`, bỏ qua tín hiệu, `Q` sau khi mọi thứ dừng xong, các test.
- C3 — đúng (`window_state.rs:255,430`). 5.2 đổi sang chặn `WM_STYLECHANGING` trong subclass + hàm thuần có test + mục thử tay sau nhiều lần hiện/ẩn.
- C4 — đúng (`window_delegate.rs:622`, `TaoWindow` ivar, `Active` của vibrancy); phần `Cmd+C/V` là rủi ro suy luận nên ghi **[chưa kiểm]** kèm đường lui. Mục 4: `show/hide/focus` vào trait, `shell.rs` hết gọi `set_focus`; 6.1: `makeFirstResponder`, test khởi động `tauri-nspanel`, đường lui cửa sổ nổi có kích hoạt, menu Edit/JS cho phím sao chép; 6.2: `state = Active`.
- C5 — đúng (`claude.rs:485–493`, model/effort từ trang không kiểm). 5.5: bỏ câu sai, thêm `safe_arg` cho mọi OS và lỗi `StartFailed` rõ ràng.
- C6 — đúng (`dock.css:9`, RFC 7396, `vibrancy/windows.rs` nuốt lỗi). 5.3: hợp đồng `GlassMode` + lệnh `glass_mode`, gọi `window-vibrancy` trực tiếp, Win10 `Solid`; mục 7: cấu hình OS mang nguyên `windows[0]` + test lệch; chuyển Mica → Acrylic (câu hỏi 6) vì cảnh báo README chỉ áp cho nhánh cũ.
- I1 — đúng. 5.1: chốt subclass, bỏ `HWND_MESSAGE`/`with_msg_hook`, bảng message đầy đủ (gồm `ABM_ACTIVATE`, `ABM_WINDOWPOSCHANGED`, `WM_ENDSESSION`), chặn lặp `SETPOS`, màn hình chính bên trái, `dock::quit` đồng bộ trong `commands::quit`.
- I2 — đúng. 5.4: Job Object cho cả tiến trình Edgemate (con vào Job lúc tạo, không khoảng hở) + Job con best-effort để dừng một chat, đường lui duyệt cây, quản lý handle, `BREAKAWAY` cho terminal.
- I3 — đúng (`window.rs:1527–1553`, `RegisterHotKey`). 5.2: bỏ `AttachThreadInput`, dùng `set_focus()`, ghi giới hạn UIPI.
- I4 — đúng. 6.4: chỉ macOS, `OnceCell` bất đồng bộ có chờ 3 giây, kiểm `/etc/shells`, theo tên shell (fish riêng), `stdin` null + nhóm riêng + giết khi quá giờ, cấm `set_var`, nvm sắp theo số; Linux không đổi.
- I5 — đúng. Mục 4: trait đổi chữ ký theo hàm hiện có (`app`, `focus`, `work_area` dùng `Monitor::work_area`, đơn vị/gốc toạ độ, `GlassMode`, `dialog_begin/end`).
- I6 — đúng 7/8; điểm 4 đúng một phần: `terminal.rs` vốn đã không chờ mã thoát (xác định bằng đọc lại trạng thái), nên không cần đổi luồng, nhưng phần TCC của macOS đúng → dùng `.command` + `open -a Terminal`. Mục 8.3: phím macOS, `sys-locale`, tách `/[/\\]/`, terminal, `NSOpenPanel`, `hint_for` Windows + bảng lệnh cài, PNG macOS, guard ngoài `MAX_LIVE`.
- I7 — đúng. Mục 9: `verify` + `create-release` một bản nháp, `permissions` tối thiểu, ghim SHA, `retryAttempts`, `rustup target add`, 3 tệp phiên bản, `SHA256SUMS.txt`, `workflow_dispatch` thay tag thử, 6 gói; mục 12 sửa theo.
- I8 — đúng. Mục 10: cách mở macOS 15+, `xattr -dr com.apple.quarantine`.
- I9 — đúng. Mục 8.4: danh sách cfg cụ thể, sửa `jsonl-echo.mjs`, một hàm `process_running` (macOS thêm `ps -o stat=`), AppBar test gắn `Shell_TrayWnd`, test guard bằng `CARGO_BIN_EXE_edgemate`.
- I10 — đúng. Mục 2.7/8.1: chốt Settings là panel trong dock (mã đã vậy: `Settings.svelte`); 8.2: xử lý `RunEvent::ExitRequested` cho `Cmd+Q`/đăng xuất.
- M1 — sửa: Rust ≥ 1.88 (mục 9, 10).
- M2 — sửa: `.exe/.cmd/.bat`, thêm WinGet/scoop, `Programs\*\bin`, bit thực thi trên Unix (5.5).
- M3 — sửa: icon template 22/44 px + `icon_as_template(true)` (6.2).
- M4 — sửa: `--toggle` khi chưa chạy hiện dock (5.6), thêm `LICENSE` (mục 2.10, 10), README nêu việc gửi đầu ra lệnh khi đổi agent (mục 10).
- M5 — sửa: liệt kê crate và feature (`windows`, `window-vibrancy`, `sys-locale`, `tauri-nspanel`/`objc2-app-kit`) ở 5.1, 5.3, 6.1, 8.3; `raw-window-handle` vẫn chỉ Linux, vì tauri đã có `hwnd()`/`ns_window()`.
- Câu hỏi 1–3 — giữ nguyên (mục 14). Câu hỏi 4–8 — chốt ở mục 14 (4: `Cmd+N`/`Cmd+Shift+M` trên macOS; 5: Settings trong dock; 6: Acrylic; 7: `tauri-nspanel` rồi cửa sổ nổi có kích hoạt; 8: chấp nhận cả ba).
- Chấp nhận không làm: giải shim npm `.cmd` thành `node.exe <script.js>` (an toàn đã đủ nhờ `safe_arg`, thêm việc không cần); chỉnh sắc độ/độ mờ kính (cần máy thật, nằm ở checklist); chữ ký ad-hoc cho Intel chưa kiểm được (ghi vào checklist).
