# Kiểm thử Edgemate đợt 4 và 5

Từ thư mục gốc trên Linux, chạy `npm run test:plans` trước khi bàn giao. Khi chỉ sửa giao diện, chọn `npm run test:plans -- ui`.

| Lệnh | Phạm vi |
| --- | --- |
| `npm run test:plans -- ui` | Test giao diện, kiểm tra kiểu, build frontend, chạy dock trên WebKitGTK và kiểm tra khôi phục renderer |
| `npm run test:plans -- 4` | Nhóm UI, cấu hình, context, quota, lịch sử, provider, phím tắt, thay đổi chiều rộng, CLI giả |
| `npm run test:plans -- 5` | Nhóm UI, tìm và quản lý tiến trình CLI, guard, logic nền tảng, cấu hình Tauri, workflow, phiên bản, tài liệu |
| `npm run test:plans -- stress` | Build frontend, `test:counts`, rồi 100 lần đổi agent/model, 100 lần mở đóng popup, 50 lần preview ảnh, 100 chu kỳ ẩn/hiện trên WebKitGTK với IPC giả. Ghi RSS, tối đa 900 giây |
| `npm run test:plans` | Hợp hai nhóm 4 và 5, mỗi bước chung chỉ chạy một lần |

## Chuẩn bị và đọc kết quả

Cài phụ thuộc [build Linux](../README.vi.md), chạy `npm ci` khi mới lấy mã nguồn. Ngoài ra cần Bash, util-linux, procps, Xvfb, xauth, dbus-run-session và Python hệ thống có PyGObject với Gtk 3, WebKit2 4.1. Trên Ubuntu, các gói tương ứng gồm `xvfb xauth dbus-daemon python3-gi python3-xlib gir1.2-atspi-2.0 at-spi2-core gir1.2-gtk-3.0 gir1.2-webkit2-4.1`. Đợt 5 cần thêm PyYAML và `actionlint` trong PATH.

Script in thư mục log ở dòng `Logs`. Mở `summary.txt` để xem các bước đã qua. Nếu một bước lỗi, script dừng với mã khác 0, in cuối log và giữ toàn bộ log của bước đó trong cùng thư mục. Chỉ coi lượt chạy hoàn thành khi có dòng `Local checks passed`. Nếu hiện `Waiting for machine capacity`, script đang chờ đủ 6 GiB RAM khả dụng, tải thấp hơn số lõi và không có Jest/Vitest khác chạy.

Các bài test dùng CLI giả. Không đăng nhập, gửi prompt thật, sửa cài đặt của ứng dụng đang chạy, tạo tag hay tải gói lên GitHub. Bài WebKit dùng bản frontend vừa build trong màn hình ảo và mô phỏng IPC. Nó kiểm tra ba tab Settings, màu công tắc quota, sự kiện kéo và lưu độ rộng, 30 lần mở context và chọn agent/model bằng chuột X11 với AT-SPI sau câu trả lời tiếng Việt của ba agent giả, cùng 10 chu kỳ ẩn/hiện và lấy lại focus. Một bài riêng dừng renderer hai lần, kiểm tra tự tải lại và chờ mở lại cửa sổ nếu lỗi lặp ngay.

## Quy tắc ghi kết quả theo hệ điều hành

- Thiếu thiết bị, phiên bản runtime, phím tắt thật hoặc kết quả thật thì ghi **NOT RUN**.
- Bài chạy trên Xvfb, IPC giả hoặc CI chỉ được ghi **SIMULATED PASS** và ghi rõ runtime là WebKitGTK. Không dùng làm kết quả cho WebView2 hay WKWebView.
- Ba dòng Linux X11 (WebKitGTK), Windows (WebView2), macOS (WKWebView) trong [checklist](hardware-test-checklist.md) mặc định NOT RUN. Ghi kết quả từng lượt vào bản sao, không sửa mẫu.
- `npm run test:workflows` kiểm tra workflow CI (worker giới hạn, bước WebKit chỉ chạy trên Linux) và các dòng NOT RUN trong checklist.

## Kiểm tra nền ô nhập khi cuộn

Bài WebKit so sánh các điểm ảnh bên trong ô nhập khi hiện và ẩn nội dung hội thoại đã cuộn, với cả ô nhập bình thường và nhiều dòng. Mặc định bài này chạy bản build. Để kiểm tra riêng CSS do Vite phục vụ, khi dev server đang mở ở cổng 1420, chạy `EDGE_VITE=1 EDGE_WIDTH=437 npm run test:webkit`.

## Kiểm tra thu gọn dock trên Linux

`npm run test:rail` mở Edgemate trong Xvfb cùng trình quản lý cửa sổ `metacity` (như trên máy thật, nó ép vùng chừa và gợi ý kích thước tối thiểu) và bấm nút thu gọn bằng chuột X11, 3 lần. Đặt `EDGE_SAVED_WIDTH=387` để thử với chiều rộng đã lưu khác 420 px. Cửa sổ phải về 52 px sát mép phải, vùng chừa của X11 đổi theo, rồi trở lại 420 px mà không đổi chiều rộng đã lưu. Cần bản build có giao diện nhúng sẵn, không cần Vite: `npm run build` rồi `cargo build --manifest-path src-tauri/Cargo.toml --locked --features tauri/custom-protocol`. Bản build dev thường chỉ nạp giao diện từ cổng 1420 nên không dùng được ở đây. Windows và macOS dùng cùng lệnh `set_dock_collapsed` nhưng chưa được thử: **NOT RUN**.

## Kiểm tra kéo mép cửa sổ Linux

Chạy riêng `npm run test:resize` sau khi build bằng `cargo build --manifest-path src-tauri/Cargo.toml --locked -j 3` và mở Vite bằng `npm run dev` ở cổng 1420 nếu chưa có. Script mở bản debug của Edgemate trong Xvfb với cấu hình tạm và CLI giả. Nó kéo nhanh qua mép trái, đảo hướng, thả chuột trước khung hình tiếp theo và bấm đúp để về 420 px. Bài kiểm tra đối chiếu kích thước cửa sổ, vị trí mép phải, vùng chừa của X11 và chiều rộng đã lưu.

## Phần cần kiểm tra trên máy thật

### Đợt 4 và Linux X11

- [ ] Khi ứng dụng khác đang có focus, bấm phím tắt toàn cục 20 lần ẩn/hiện theo cặp. Mỗi lần mở phải gõ được ngay, không thấy dock đen. Thử thêm biểu tượng khay và lệnh `--toggle`.
- [ ] Trong một chat thử nghiệm, đổi Claude → Antigravity → Codex nhiều lần, chọn model, ẩn rồi mở lại. Kiểm tra tin nhắn cũ, trạng thái agent, con trỏ và bản nháp. Đổi agent không tự gửi tin.
- [ ] Kéo mép trái tới hai giới hạn, thả chuột, nhấp đúp để về 420 px. Phóng to một cửa sổ khác để kiểm tra vùng chừa bên phải. Ẩn dock phải trả lại vùng này. Kiểm tra nền kính sau đổi hình nền và sau khởi động lại.
- [ ] Ở 320 và 420 px, kiểm tra ba tab Settings, công tắc, độ tương phản, đổi ngôn ngữ, chọn thư mục và Esc. Thử phím tắt trùng. Ghi lại cấu hình cũ, kiểm tra lưu sau khi mở lại rồi hoàn nguyên.
- [ ] Nếu có môi trường thử riêng, kiểm tra tự khởi động sau đăng nhập hệ điều hành, luồng đăng nhập và hủy đăng nhập. Không đăng xuất tài khoản đang dùng để thử.

**Đợt 4, Task 16 còn riêng.** Chỉ thu mẫu thật sau khi chủ tài khoản cho phép dùng quota. Cần ghi nhận `rate_limit_event` của Claude, `thread/tokenUsage/updated` của Codex và `UsageUpdate` của Antigravity. Loại bỏ email, tổ chức và mã định danh trước khi đưa mẫu vào fixture. Script không thực hiện bước này. Khi gửi tiếp sau khi đổi agent, lịch sử chat có thể được chuyển sang nhà cung cấp mới, nên chỉ dùng dữ liệu thử.

### Đợt 5

Theo [checklist Windows và macOS](hardware-test-checklist.md) để kiểm tra phím tắt, focus, vùng màn hình, độ mờ, clipboard, terminal, thoát ứng dụng và trình cài đặt. Cần kết quả CI trên cả ba hệ điều hành. Trước khi phát hành, chạy thử workflow Release thủ công để kiểm tra sáu gói. Kiểm tra checksum ở bản nháp khi được phép tạo tag.

## Kiểm tra focus sau câu trả lời trên Linux

Chạy `npm run build` để cập nhật giao diện thử nghiệm. Bài kiểm tra độc lập `npm run test:focus` chạy trên Xvfb, dùng WebKitGTK với AT-SPI, chuột và bàn phím X11 mô phỏng. Nếu renderer chết, bài kiểm tra dừng để giữ nguyên dấu vết lỗi. Muốn chạy riêng từng trường hợp, dùng biến môi trường, ví dụ `EDGE_CASE=saved npm run test:focus`.

| EDGE_CASE | Thao tác sau câu trả lời giả |
| --- | --- |
| `history`, `outside` | Lịch sử trống, đóng bằng Esc hoặc bấm ra ngoài |
| `saved`, `saved-outside` | Lịch sử có hội thoại hiện tại, đóng bằng Esc hoặc bấm ra ngoài |
| `row` | Bấm lại hàng của hội thoại hiện tại |
| `switch-chat` | Đổi qua lại 10 lần giữa hai hội thoại, kiểm tra nội dung, focus và bản nháp |
| `preview` | Mở hội thoại cũ, dán PNG bằng Ctrl+V trong Xvfb, mở ảnh, thử Enter, đóng bằng Esc, nút ✕ và bấm ra ngoài, rồi gỡ ảnh |
| `tab` | Di chuyển qua các nút bằng Tab |
| `menu` | Mở Settings, Provider, làm mới, ghi và hủy phím tắt |
| `quota`, `dismiss` | Bấm "Dùng agent khác" mở bảng chọn model (cùng chỗ, cách ô chat 8 px), Esc đóng. Hoặc ẩn cảnh báo |
| `new` | Tạo chat mới từ thanh trên và từ Context |
| `list` | Hàng hội thoại gần đây và Lịch sử có nhóm theo ngày, lọc theo agent. Mọi nút tròn phải một dòng (kiểm ở 320 và 420 px bằng `EDGE_WIDTH`), lọc rồi chọn lại Tất cả, mở một hội thoại từ hàng gần đây |
| `overlays` | Cảnh báo phím tắt, hộp thoát khi còn tin chưa lưu, Lịch sử, Cài đặt và kéo thả ảnh cùng lúc: thông báo không đè nhau, không trong suốt, không che ô tìm kiếm, hộp thoát luôn bấm được (chạy ở 320 và 420 px) |
| `rail` | Nút thu gọn đầu thanh tiêu đề đưa dock về thanh dọc 52 px: chỉ còn các nút của thanh dọc, bản nháp và focus còn nguyên, bấm biểu tượng đồng hồ trên thanh dọc thì mở rộng và mở Lịch sử |
| `actions` | Lọc và xoá lịch sử (chỉ đúng hội thoại, giữ bản nháp), Copy code, dán chữ, thả và gỡ ảnh. IPC và clipboard đều giả |
| `stream` | Khi đang trả lời: nút model bị khoá, không đổi agent hay gửi thêm. Sau đó chọn model, effort, folder (chọn, huỷ, kết quả đến trễ không đổi chat khác) |

Bộ `test:plans` tự chạy tuần tự `saved`, `saved-outside`, `row`, `switch-chat`, `preview`, `actions`, `stream`, `menu`, `quota`, `dismiss`, `tab`, `new`, `list`, `overlays` và `rail` sau khi build.

Trên Windows và macOS, thử lại các thao tác này với Narrator hoặc VoiceOver bật và tắt. Sau mỗi thao tác kiểm tra khả năng nhập tiếp, vị trí con trỏ, nội dung bản nháp và việc giao diện có tải lại ngoài ý muốn hay không. Bài kiểm tra Xvfb chỉ đại diện cho Linux.

### Focus khi dùng chuột và bàn phím

| Nhóm | Mousedown trái | Bàn phím |
|---|---|---|
| Nút trên dock, đổi agent, chọn model, mức suy nghĩ, Context, Quota, folder | Mặc định giữ caret cho button và option | Tab rồi Enter hoặc Space |
| Lịch sử, xác nhận xoá, đăng nhập, Settings, Copy kể cả nút sinh từ Markdown | Mặc định giữ caret cho button | Tab rồi Enter hoặc Space |
| Gợi ý | option giữ caret | Mũi tên và Enter |
| Ảnh đính kèm, nền preview và lớp phía sau menu | keep | Tab tới nút, Escape đóng |
| Tìm kiếm, soạn tin, slider, switch, label, liên kết, vùng chọn, kéo mép | native | Tab, phím chỉnh sửa, mũi tên hoặc Space tùy control. Có thể đổi độ rộng trong Settings |
| Ghi phím tắt | native tường minh | Tab rồi Enter, tổ hợp mới hoặc Escape |

### Phục hồi xuyên tiến trình

Ba tầng được ghi kết quả riêng, tầng này đạt không thay cho tầng khác.

| Tầng | Lệnh | Chứng minh | Không chứng minh |
| --- | --- | --- | --- |
| Rust thật | `npm run test:renderer` | `watch_renderer` tải lại sau khi tiến trình web chết và chờ lần hiện tiếp theo | Giao diện khôi phục bản nháp |
| Giao diện, Rust giả | `npm run test:restore` | Trang mới lấy snapshot, giữ bản nháp và ảnh trả về trễ, không gửi hay dừng lại lượt đang chạy | Lệnh Rust và recorder thật |
| Đầu cuối trên bản QA | Thủ công, **NOT RUN** | Cả hai cùng lúc | |

Ca đầu cuối: chạy bản QA với thư mục cấu hình và recorder tạm cùng CLI giả. Mở một chat đang trả lời, nhập bản nháp, dán một ảnh, đợi 1 giây rồi `kill` đúng tiến trình `WebKitWebProcess` của bản QA đó. Kiểm tra cửa sổ tải lại một lần, bản nháp và ảnh còn nguyên, câu trả lời không nhân đôi, CLI giả không nhận thêm prompt.

### Phân loại sự cố và thử GPU

Dùng `python3 scripts/renderer-report.py` với stdin chỉ gồm tín hiệu và tên module đã lọc, ví dụ `SIGSEGV libnvidia-eglcore.so`. Kết quả chỉ cho biết frame xuất hiện. Không gửi core, câu hỏi, đường dẫn hoặc ảnh. Log của dock cho biết lần reload, chờ map và khôi phục xong. Bản nháp chỉ phục hồi đến lần Rust xác nhận trong RAM, mất khi Quit. Kiểm tra lịch sử nếu gửi tin chưa có phản hồi.

Trên cùng máy QA NVIDIA với cùng build, fixture và số vòng, chạy Edgemate mặc định rồi chạy một tiến trình riêng với `WEBKIT_DISABLE_COMPOSITING_MODE=1`. Ghi phiên bản driver, WebKitGTK, số vòng, tín hiệu, lần remap và số lần phục hồi của từng lượt. **NOT RUN** trên NVIDIA. Xvfb dùng compositing tắt chỉ kiểm tra chức năng.

### Hội thoại dài

Chạy `npm run build` rồi `npm run test:long`. Trên Linux Xvfb, WebKitGTK 2.52.6, build 2bc53aa, 3 lượt mở luân phiên hai chat 500 tin có 250 bảng, 250 nút Copy và 10 PNG cho trung vị 222 ms tới frame chứa 9 ảnh, P95 gõ 17 ms và P95 cuộn 17 ms (30 mẫu mỗi loại mỗi lượt). Tổng RSS cây fixture trước/sau mỗi lượt lấy trung vị 553868/583432 KiB, có thể đếm lặp trang chia sẻ. Lần đầu mở 608 ms. Chưa đặt ngưỡng hoặc kết luận rò bộ nhớ từ ba lượt.
