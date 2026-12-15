# Edgemate đợt 6 — Ổn định WebView

Bản đề xuất ngày 15/12/2026 để duyệt trước khi triển khai. Nguồn yêu cầu là trao đổi về Plan 6 và các ca crash đã tái hiện. Kế thừa [đợt 4](2026-12-15-edgemate-plan-4-design.md) và [đợt 5](2026-12-15-edgemate-plan-5-design.md).

## 1. Hiện trạng và giới hạn kết luận

Linux Mint 22.3, X11, WebKitGTK 2.52.6. Một số lần đổi focus sau câu trả lời, đóng lịch sử và xem ảnh có cùng dấu vết SIGABRT. Trong thử nghiệm đối chứng với preview, bỏ quy tắc giữ focus và đăng ký listener AT-SPI làm renderer chết. Giữ quy tắc với listener hoạt động đã qua. Hai SIGSEGV khác có frame NVIDIA EGL. Chưa đủ dữ liệu quy hai nhóm về cùng nguyên nhân. [WebKit 279313](https://bugs.webkit.org/show_bug.cgi?id=279313) là trường hợp tương tự. [Runtime Tauri](https://v2.tauri.app/reference/webview-versions/) khác nhau trên ba hệ điều hành.

Workspace đã có bảo vệ mousedown trong Dock, chuyển focus trước khi đóng History, chặn Enter khi preview, watch_renderer trên Linux, test:plans, test:focus, test:renderer, test:resize. Cần giữ các kiểm tra này. Nhánh plan-5-windows-macos-release ở 18b3010 chưa chứa toàn bộ thay đổi trên. Trước khi thực thi, đối chiếu git status với workspace, mang cả file mới liên quan sang mốc thực thi được người dùng chấp nhận. Không tự stash, reset hoặc commit gộp các thay đổi đang dở.

## 2. Ràng buộc chung

- Giữ Tauri 2, Svelte 5, Rust stable ≥ 1.88, giao diện hiện tại, agent và giao thức CLI. Không thêm runtime dependency.
- Giữ MAX_LIVE = 4, MAX_IMAGES = 10, MAX_BYTES = 5 * 1024 * 1024, dock 320 px đến 50% màn hình chính, mặc định 420 px.
- Không tắt trợ năng, đổi driver hay biến môi trường toàn máy. Không ghi nội dung chat, ảnh, thư mục, token hoặc ID hội thoại vào log.
- Chỉ dùng fixture, tài khoản giả, SQLite tạm và clipboard Xvfb. Không dùng live_cli, CLI thật, login/logout hoặc dữ liệu cá nhân.
- Trước mỗi lượt test kiểm tra free -m (available ≥ 6144 MiB), uptime (load 1 phút < nproc) và không có Jest/Vitest khác. Nếu thiếu tài nguyên thì chờ. Chạy tuần tự qua npm scripts, Vitest --maxWorkers=50%, Rust một luồng cho bài mới.
- Chỉ chạy nhóm liên quan. Không push, merge, tag hay phát hành. Không kết luận QA máy thật từ kết quả CI hoặc Xvfb.

Mỗi lệnh test trong kế hoạch ngầm gồm bước kiểm tra tài nguyên trên. Xem [hướng dẫn runner](../../test-plans.vi.md). Mỗi thay đổi frontend chạy npm run check, thay đổi Rust build --locked qua package script. Các commit là mốc cho giai đoạn triển khai. Chỉ stage đúng phần của task bằng git add -p trên file đã theo dõi và git add theo tên trên file mới. Giữ nguyên các thay đổi khác.

## 3. 6A — Focus và vòng đời lớp giao diện

- A1. Có một chính sách phân loại thao tác ở cấp dock. Kiểm kê button, liên kết, input, vùng soạn, dropdown và dialog trên cả ba nền tảng. Phân biệt giữ caret, nhập liệu, thao tác native và focus bàn phím. Không chặn toàn bộ mousedown. Giữ vùng chọn, IME tiếng Việt, Tab, Shift+Tab, Enter, Space, kéo thả, resize, clipboard và nút chuột phụ.
- A2. Khi đóng lớp bằng Esc, click ngoài, chọn mục, bị thay thế hoặc ẩn dock, đóng đúng lớp, chuyển focus an toàn trước khi tháo DOM. Lớp cũ không lấy lại focus từ lớp mới. Giữ thứ tự Esc của Dock, quyền ưu tiên của autocomplete, hotkey recorder và lightbox. Mở lại dock focus đúng ô khi không có lớp cần nhập liệu.
- A3. Bảo vệ sau phản hồi nhiều đoạn, cả khi streaming. Giữ bản nháp và vùng chọn khi chuyển agent, context, quota, lịch sử, ảnh, Settings và hộp chọn thư mục. Không tự gửi khi xem ảnh. Control thêm sau này phải có đường kiểm tra tự động.

## 4. 6B — Phục hồi, chẩn đoán và hiệu năng

- B1. Giữ reload đầu tiên và chờ lần hiện tiếp theo nếu renderer Linux chết lần nữa trong 10 giây. Khôi phục trạng thái đã được Rust nhận, gồm hội thoại hiện tại, văn bản, ảnh đã lưu và ngữ cảnh chat mới. Luôn nạp lại lịch sử từ recorder và theo dõi đúng lượt đang chạy. Không phát lại send, không phục hồi popup hay hồi sinh chat đã xóa.
- B2. Đề xuất giữ snapshot trong RAM tiến trình Rust, không lưu thêm xuống đĩa. Chỉ đảm bảo đến bản đã xác nhận trước khi renderer chết. Ảnh đang đọc chưa có file và phím gõ chưa đến Rust có thể mất. Bỏ marker tạm, báo ảnh thiếu bằng vi/en. Quit giải phóng snapshot. Khôi phục cả ứng dụng sau khi tiến trình Rust chết nằm ngoài phạm vi.
- B3. Phân biệt renderer chết, reload, đợi hiện lại và khôi phục thành công. Thu log chẩn đoán tối thiểu. So sánh GPU mặc định và software trên cùng máy khi có NVIDIA, không suy luận từ SIGABRT sang SIGSEGV. Không tự đổi thiết lập sản phẩm.
- B4. Hội thoại 500 tin nhắn có Markdown, bảng, code và ảnh. Đo nhập, cuộn, render và bộ nhớ trước/sau. Giữ lọc HTML, ảnh thu nhỏ, giới hạn cache hiện có, vị trí đọc và khả năng theo dõi cuối chat. Chỉ tối ưu điểm nghẽn có bằng chứng.

## 5. 6C — Tự động hóa và kiểm thử đa nền tảng

- C1. Dùng IPC giả trên WebKitGTK với AT-SPI, chạy lại được từng ca trên build và dev. Sau tin trả lời kiểm tra model, effort, context, quota, tìm/mở/xóa lịch sử, ảnh paste/preview/gỡ/drop, chọn/copy code/paste chữ, 3 tab Settings, chọn/hủy thư mục, resize, ẩn/hiện, streaming và phục hồi.
- C2. Một lượt stress hoàn tất 100 lần chuyển agent/model, 100 lần mở/đóng popup, 50 lần preview ảnh, 100 chu kỳ ẩn/hiện. Mỗi lần phải kiểm tra kết quả. 500 tin nhắn, cuộn và nhập ổn định. Không crash, mất bản nháp đã xác nhận, gửi trùng hoặc màn hình đen. Báo số lần thực, thời gian và bộ nhớ. Chưa đặt ngưỡng tuyệt đối CPU/RAM khi chưa có baseline.
- C3. Phân biệt sự kiện IPC giả với phím tắt hệ thống và cửa sổ thật. Ghi riêng Linux X11, Windows WebView2, macOS WKWebView. Kiểm tra máy thật với trợ năng bật và tắt trong môi trường QA được phép. Ghi NOT RUN khi thiếu máy hoặc quyền, không tự thay đổi máy người dùng.

## 6. Trình tự và nghiệm thu

Ưu tiên [6A](../plans/2026-12-15-edgemate-plan-6a-focus.md), tiếp theo [6B](../plans/2026-12-15-edgemate-plan-6b-recovery.md) và [6C](../plans/2026-12-15-edgemate-plan-6c-validation.md). Mỗi phần có thể kiểm tra độc lập trên mốc workspace nêu ở §1. Ca kết hợp chỉ được đánh dấu đạt khi cả tính năng và kiểm thử tương ứng đã chạy. Quyết định cần duyệt gồm phạm vi RAM của B2, đo hiệu năng tương đối và phương thức thực thi.
