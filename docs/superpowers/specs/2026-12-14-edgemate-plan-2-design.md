# Edgemate — Đợt 2: Codex + Claude, chọn model, ảnh, gợi ý `/ $ @`

Ngày: 2026-12-14 · Spec tổng: `docs/superpowers/specs/2026-12-14-edgemate-design.md` (spec này chi tiết hoá phần của đợt 2; chỗ nào hai bản khác nhau thì ghi rõ ở mục 9) · Giao diện tham chiếu: `docs/mockups/dock.html` (v7).

## 1. Mục đích

Sau đợt 1, dock chỉ chat được với agy. Đợt 2 đưa vào **Codex** và **Claude Code** (CLI chính chủ), cho **chọn agent, model, mức suy nghĩ** ngay ở ô nhập, **dán/kéo ảnh** gắn vào câu dạng `[Image #n]`, và **gợi ý khi gõ `/` `$` `@`**. Đây là những tính năng chủ dự án thấy thiếu nhất khi dùng thử ("chẳng có tính năng nào cả").

## 2. Phạm vi

**Làm:**
1. Backend Codex qua `codex app-server` (JSON-RPC trên stdio).
2. Backend Claude qua `claude -p --input-format stream-json --output-format stream-json`.
3. agy (ACP) bổ sung: gửi ảnh, đổi model / mức suy nghĩ, nhận danh sách lệnh `/`.
4. Bộ chọn agent · model · mức suy nghĩ (chip ở hàng dưới ô nhập + popover có tab agent).
5. Ảnh: dán, kéo-thả, token `[Image #n]`, thumbnail có ✕, xem ảnh lớn, tin đã gửi hiện dải ảnh.
6. Gợi ý `/` (lệnh/skill của agent + lệnh Edgemate), `$` (skill Codex), `@` (file trong thư mục làm việc).
7. Icon agent thật (đã có trong `docs/mockups/files/`).

**Không làm ở đợt này** (đã có chỗ ở đợt sau): lịch sử / resume / danh sách hội thoại (đợt 3); vòng context, vòng quota, cảnh báo quota, tab Provider, nút Đăng nhập, cài đặt chia tab, đổi phím tắt, kéo đổi độ rộng (đợt 4); Windows/macOS (đợt 5).

## 3. Điều kiện cứng (giữ từ spec tổng)

- Chỉ gọi CLI chính chủ đã cài trên máy, qua giao thức chính thức của nó, làm tiến trình con trên stdio. Không proxy, không API key, Edgemate không đọc/lưu/chuyển token.
- Quyền: tự động hết, không hộp duyệt. Codex: `sandbox: "danger-full-access"`, `approvalPolicy: "never"`. Claude: `--permission-mode bypassPermissions`. agy: như đợt 1. Yêu cầu duyệt nào vẫn tới (Codex `item/*/requestApproval`, Claude `can_use_tool`, ACP `request_permission`) đều tự trả lời "cho phép", trừ khi lượt đang bị Dừng thì trả lời từ chối/huỷ.
- Mỗi hội thoại một tiến trình CLI riêng; khởi động khi gửi câu đầu; rảnh 10 phút thì tắt; Thoát app thì tắt hết; trên Linux tiến trình con chết theo Edgemate (`setpriv --pdeathsig KILL`, đã có ở đợt 1) — áp dụng cho cả ba agent.
- Thiếu CLI / chưa đăng nhập: dock báo rõ và chỉ đúng lệnh cần chạy, không crash.

## 4. Giao thức từng agent (đã kiểm tra trên máy dev, không gửi prompt)

Phiên bản: `claude` 2.1.346, `codex` 0.177.4, `agy` 1.5.30.

### 4.1 Codex — `codex app-server`
- Khung tin: JSON-RPC 2.0 kiểu dòng (một JSON mỗi dòng), **không có trường `jsonrpc`**.
- Mở đầu: `initialize { clientInfo: { name: "edgemate", version }, capabilities: null }` → rồi gửi thông báo `initialized`.
- Mở phiên: `thread/start { cwd, model?, sandbox: "danger-full-access", approvalPolicy: "never" }` → `thread.id`.
- Gửi lượt: `turn/start { threadId, input: UserInput[], model?, effort? }`. `UserInput`: `{type:"text", text, text_elements: []}`, `{type:"localImage", path}`, `{type:"skill", name, path}`.
- Nhận: `item/agentMessage/delta` (chữ), `item/started` (công cụ: `commandExecution` → lệnh, `fileChange` → sửa file, `webSearch`/`mcpToolCall`/khác → khác), `turn/completed { turn.status: completed|interrupted|failed, turn.error }`, `error`.
- Dừng: `turn/interrupt { threadId, turnId }` (turnId lấy từ `turn/started` hoặc phản hồi `turn/start`).
- Danh mục: `model/list` → `data[] { id, displayName, hidden, isDefault, supportedReasoningEfforts[].reasoningEffort, defaultReasoningEffort, inputModalities }`; `skills/list { cwds }` → skill (name, description, path, enabled); `account/read` để biết đã đăng nhập chưa.
- Mức suy nghĩ thấy trên máy: low, medium, high, xhigh, max, ultra, persistent (tuỳ model) — **hiện đúng danh sách model báo, không tự đặt ra**.

### 4.2 Claude Code — `claude -p --input-format stream-json --output-format stream-json --verbose --include-partial-messages --permission-mode bypassPermissions [--model M] [--effort E]`
- Một tiến trình sống suốt hội thoại; mỗi lượt là một dòng `{"type":"user","message":{"role":"user","content":[...]}}` gửi vào stdin; `content` gồm khối `text` và khối `image` (`source: {type:"base64", media_type, data}`).
- Điều khiển: `{"type":"control_request","request_id","request":{"subtype":...}}`, CLI trả `control_response`. Dùng: `initialize` (trả `models[]` với `value`, `displayName`, `supportedEffortLevels`, và `commands[]` với `name`, `description`, `argumentHint`, và `account`), `interrupt` (Dừng), `set_model`. Mức suy nghĩ đổi giữa chừng: `update_settings` với `effortLevel` (nếu bản CLI từ chối thì áp cho hội thoại mới và báo nhẹ).
- Nhận: `stream_event` có `content_block_delta`/`text_delta` (chữ), `assistant` có khối `tool_use` (công cụ), `result` (hết lượt; `is_error`, `subtype`), `system` `init` (session_id, model), `rate_limit_event` (để dành cho đợt 4).
- Ánh xạ công cụ: `Bash` → lệnh (`input.command`); `Edit`, `Write`, `MultiEdit`, `NotebookEdit` → sửa file (`input.file_path`); còn lại → khác (tên công cụ).

### 4.3 agy — `agy acp --dangerously-skip-permissions` (ACP, như đợt 1)
- `initialize` báo `promptCapabilities.image = true` → gửi khối `image` (base64) trong `session/prompt`.
- `session/new` trả `configOptions`: `model` (danh sách model gốc, ví dụ Gemini 4 Neon, Claude Opus 5.5) và `thought_level` (low/medium/high/xhigh). Đổi bằng `session/set_config_option { sessionId, configId, value }`.
- Lệnh `/`: thông báo `available_commands_update` sau `session/new`.

## 5. Hành vi

### 5.1 Chọn agent · model · mức suy nghĩ
- Hàng dưới ô nhập có chip `tên model · mức` (chỉ chữ, không icon) — giống `#mchip` trong mockup. Bấm chip → popover `#picker`: hàng tab agent có icon (Claude, Codex, Antigravity), danh sách model (**chỉ tên**, không mô tả), thanh chọn mức (`#seg`) chỉ gồm các mức model đó hỗ trợ.
- Danh mục (model, mức, lệnh `/`, skill `$`) lấy bằng tiến trình CLI ngắn, **không gửi prompt**: Claude `initialize`, Codex `model/list` + `skills/list`, agy `initialize` + `session/new`. Chạy nền lúc mở app; lưu cache trong bộ nhớ và `catalog.json` (thư mục cấu hình) kèm thời điểm; mở popover mà cache cũ hơn 10 phút thì làm mới nền. Đang tải lần đầu → popover hiện "Đang tải…"; CLI thiếu → tab agent đó hiện "Chưa cài <cli>" + lệnh kiểm tra (`which <cli>`), không chọn được.
- Model ẩn (`hidden`) của Codex không hiện. Claude: hiện các model không có `overflow`, mục "Default" đứng đầu.
- Mặc định: lựa chọn lần trước của agent đó (lưu trong `config.json`), chưa có thì model mặc định CLI báo và mức mặc định của model.
- **Đổi model hoặc mức** giữa hội thoại: áp dụng từ lượt sau (Codex truyền theo `turn/start`; Claude `set_model`/`update_settings`; agy `set_config_option`). Đang chạy lượt thì chip bị khoá.
- **Đổi agent**: luôn sang hội thoại mới; câu đang gõ dở (và ảnh đính kèm) được giữ lại trong ô nhập. Hội thoại hiện tại còn đang chạy thì không đổi được (giống nút +).
- Agent mặc định lúc mở app: agent lần trước dùng (lưu), lần đầu là agy.

### 5.2 Ảnh
- Dán (Ctrl+V) hoặc kéo-thả ảnh vào ô nhập. Nhận png, jpeg, gif, webp; tối đa 10 ảnh mỗi tin, mỗi ảnh ≤ 5 MB (vượt thì báo và bỏ ảnh đó).
- Mỗi ảnh được đánh số theo thứ tự xuất hiện trong văn bản và chèn token `[Image #n]` tại con trỏ. Thumbnail phía trên ô nhập (`#atts`) có nhãn #n và nút ✕ luôn hiện. Bỏ ảnh (✕) → xoá token; xoá token bằng tay → bỏ ảnh; số được đánh lại liên tục từ #1.
- Bấm thumbnail → xem ảnh lớn (`#lb`), đóng bằng ✕ hoặc Esc (Esc lúc này đóng ảnh, không ẩn dock).
- Gửi: văn bản giữ nguyên token; ảnh đi kèm theo đúng thứ tự số. Rust lưu ảnh vào `<app data>/attachments/<uuid>.<ext>` (Codex cần đường dẫn; Claude và agy đọc file đó và gửi base64). Đợt 2 không tự xoá các file này (đợt 3 gắn chúng với lịch sử).
- Tin đã gửi hiện dải thumbnail; token trong chữ hiện dạng chip, rê chuột vào chip thấy ảnh.
- Agent không nhận ảnh (Codex model không có `image` trong `inputModalities`, hoặc ACP báo không hỗ trợ): nút gửi vẫn bật nhưng hiện thông báo rõ và không gửi.

### 5.3 Gợi ý `/ $ @`
- Kích hoạt khi ký tự đó đứng đầu ô nhập hoặc ngay sau khoảng trắng, cho tới khoảng trắng tiếp theo. Popup `#ac` phía trên ô nhập, tối đa 8 dòng thấy được (cuộn được), mỗi dòng: tên + mô tả ngắn một dòng (cắt bớt). ↑↓ chọn, Enter/Tab chèn, Esc đóng popup (không ẩn dock), gõ tiếp thì lọc (khớp theo thứ tự ký tự, ưu tiên khớp đầu tên).
- `/`: lệnh Edgemate (`/new` hội thoại mới, `/model` mở bộ chọn, `/clear` = `/new`) + lệnh/skill của agent đang chọn (Claude từ `initialize.commands`; agy từ `available_commands_update`; Codex không có). Chọn lệnh Edgemate → chạy ngay; lệnh agent → chèn `/tên ` vào ô và gửi như chữ bình thường.
- `$` (chỉ khi agent là Codex): skill từ `skills/list` (chỉ skill `enabled`). Chèn `$tên `; khi gửi, mỗi `$tên` còn trong văn bản được gửi thêm một `UserInput` `skill` (name, path).
- `@`: file và thư mục trong thư mục làm việc của hội thoại (mặc định `~/.edgemate/work`), Edgemate tự tìm cho cả ba agent: duyệt cây theo `.gitignore`, bỏ thư mục ẩn, tối đa 20 kết quả, khớp mờ theo đường dẫn. Chèn `@đường/dẫn/tương/đối ` vào văn bản; agent tự đọc file.

### 5.4 Chat với Codex và Claude
- Hiển thị giống agy: chữ stream (markdown), dòng hoạt động "đã chạy lệnh / đã sửa file", nút Dừng, lỗi có gợi ý lệnh.
- Gợi ý lệnh khi lỗi: thiếu CLI → `which codex` / `which claude`; chưa đăng nhập → `codex login` / `claude auth login`.
- Dừng: gửi lệnh dừng chính chủ (`turn/interrupt`, `interrupt`), chờ tối đa 5 giây, quá thì tắt tiến trình (như agy).

## 6. Kiến trúc (quyết định của người viết spec)

- Giữ `AgentBackend` (đợt 1). Thêm hai cài đặt: `CodexBackend`, `ClaudeBackend`, dùng chung một lớp **JSON-lines qua stdio** (spawn có pdeathsig, đọc từng dòng, ghi từng dòng, tắt cả nhóm tiến trình khi bỏ).
- `SessionManager` khởi tạo backend theo `AgentKind` qua một factory (test thay lệnh bằng fixture giả).
- Lượt gửi mang `Prompt { text, images: Vec<PathBuf>, skills: Vec<SkillRef>, model, effort }`.
- Danh mục (`catalog`) là module riêng, mỗi agent một hàm lấy danh mục bằng tiến trình ngắn, có timeout 20 giây.
- Kiểm thử: fixture giả `fake-codex.mjs`, `fake-claude.mjs` nói đúng giao thức ở mục 4 (dựng theo bản ghi thật của một lượt ngắn trên máy dev), bộ test tích hợp như `acp_fake.rs`.

## 7. Mục tiêu / thất bại

- Thành công: chủ dự án mở dock, chọn Claude hoặc Codex, đổi model và mức, dán ảnh, gõ `/` thấy lệnh của mình, gõ `@` chọn được file, và nhận trả lời stream — tất cả qua CLI chính chủ.
- Thất bại dù chạy được: có token/credential đi qua code Edgemate; popover model có mô tả dài hoặc rối; ảnh lệch số với token; Dừng không dừng được Codex/Claude; tiến trình CLI còn sống sau khi Thoát.

## 8. Để người làm tự quyết
Cấu trúc file Rust/Svelte, tên hàm nội bộ, thuật toán khớp mờ, cách cache trên đĩa, giao diện chi tiết miễn khớp mockup v7.

## 9. Khác với spec tổng (đã quyết)
- `@` dùng tìm file của Edgemate cho cả Codex (spec tổng ghi Codex dùng `fuzzyFileSearch`): một đường cho cả ba agent, không phải giữ tiến trình Codex chỉ để tìm file.
- Danh sách model Claude lấy từ `initialize` của CLI (spec tổng ghi "danh sách alias cố định"): CLI đã báo đúng model và mức của tài khoản.
- Model agy lấy từ `configOptions` của ACP (model gốc + thought_level tách riêng) thay cho `agy models` (gộp model và mức trong một id).
