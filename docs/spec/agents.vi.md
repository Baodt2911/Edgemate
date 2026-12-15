# Agent

| ID | Yêu cầu | Trạng thái | Xác minh |
|---|---|---|---|
| AGENTS-1 | Mỗi CLI PHẢI có adapter riêng: Claude (stream-json qua stdio), Codex (app-server JSON-RPC), agy (Agent Client Protocol). | Đạt | `cargo test --test claude_fake`, `--test codex_fake`, `--test acp_fake` |
| AGENTS-2 | Tối đa 4 phiên sống cùng lúc (`MAX_LIVE`); khi đầy PHẢI dừng một phiên rảnh để lấy chỗ; nếu cả 4 đang chạy thì PHẢI từ chối (Busy), KHÔNG ĐƯỢC dừng phiên đang chạy. | Đạt | `cargo test --lib agent::manager` |
| AGENTS-3 | Tiến trình con PHẢI chết cùng ứng dụng, kể cả khi ứng dụng bị kill. | Đạt | `cargo test --test guard` |
| AGENTS-4 | Tìm file thực thi PHẢI chạy được cả khi khởi động từ GUI với PATH tối thiểu. | Đạt | `cargo test --lib agent::launch`, `agent::login_path` |
| AGENTS-5 | Catalog model, lệnh, skill PHẢI lấy từ CLI; CLI chưa cài PHẢI hiện "chưa cài" kèm `which <cli>`. | Đạt | `cargo test --lib agent::catalog`, `cargo test --test catalog_fake` |
| AGENTS-6 | Đăng nhập PHẢI chạy ngoài `MAX_LIVE`, chỉ mở URL `https`, và KHÔNG ĐƯỢC gửi URL đăng nhập tới webview. | Đạt | `cargo test --lib provider::`, `terminal::` |
| AGENTS-7 | Đăng xuất PHẢI dừng mọi phiên của agent đó và xoá quota đã lưu của nó. | Đạt | `cargo test --lib agent::`, `cargo test --test provider_fake` |
| AGENTS-8 | Lỗi `auth_required` PHẢI hiện nút Đăng nhập; KHÔNG ĐƯỢC tự gửi lại câu hỏi sau khi đăng nhập. | Đạt | `src/components/SignIn.test.ts` |
| AGENTS-9 | Lượt đã gửi KHÔNG ĐƯỢC tự gửi lại (khi mất phiên, khi renderer nạp lại, sau đăng nhập). | Đạt | `cargo test --test claude_fake` |
