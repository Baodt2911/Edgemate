# Edgemate — Đợt 4: vòng context, vòng quota, Cài đặt (Chung · Provider · Phím tắt), kéo đổi độ rộng

Ngày: 2026-12-15 · Spec tổng: `docs/superpowers/specs/2026-12-14-edgemate-design.md` (mục 2, 7.5, 7.7) · Đợt trước: `2026-12-14-edgemate-plan-3-design.md` · Dữ liệu CLI: tra cứu ngày 2026-12-15 trên claude 2.1.346, codex-cli 0.177.4, agy 1.5.30 (không gửi prompt, không đăng nhập/đăng xuất; chi tiết ở mục 4 và Phụ lục A).

Đánh dấu: **[chủ dự án]** là điều chủ dự án đã chốt; **[assistant chốt]** là quyết định chủ dự án đã giao cho assistant (2026-12-15), chủ dự án sẽ phản hồi sau khi thử; mọi mục như vậy có trong mục 16. Spec này không còn câu hỏi mở. Spec đã sửa theo review (mục 17).

## 1. Mục đích

Sau đợt 3, chủ dự án hỏi nhiều agent trong cùng một chat nhưng không biết:
- chat đang dùng bao nhiêu context của model (sắp bị agent tự nén hay chưa);
- tài khoản của agent đang chọn còn bao nhiêu quota, khi nào đặt lại;
- và khi hết quota thì phải tự mở terminal để đổi tài khoản, đăng nhập, hoặc đổi sang agent khác.

Ngoài ra, nút Cài đặt hiện chỉ hiện một dòng "sẽ có ở bản tiếp theo": không đổi được phím tắt, ngôn ngữ, độ rộng, không xem được trạng thái đăng nhập.

Đợt 4 cho chủ dự án nhìn thấy context và quota ngay cạnh nút gửi, đổi agent ngay trong chat khi sắp hết quota, và một bảng Cài đặt thật.

## 2. Phạm vi

**Làm:**
1. Vòng **Context** cạnh nút gửi: token đã dùng / cửa sổ context của model trong phiên agent của chat đang mở; bấm vào xem chi tiết.
2. Vòng **Quota** cạnh nút gửi: khung giới hạn gần hết nhất của agent đang chọn; bấm vào xem từng khung và tóm tắt hai agent còn lại.
3. **Cảnh báo quota** (≥90% hoặc đã hết): dải đỏ trên ô nhập, có nút **Dùng agent khác** — đổi agent **ngay trong cuộc trò chuyện đó** **[chủ dự án]** (thay cho mục 7.7 của spec tổng, vốn mở hội thoại mới).
4. **Cài đặt chia tab**: Chung · Provider · Phím tắt.
5. Tab **Provider**: mỗi CLI hiện đã cài chưa, phiên bản, đã đăng nhập chưa, kiểu tài khoản; nút Đăng nhập / Đăng xuất gọi đúng luồng chính chủ của CLI.
6. Thẻ **"chưa đăng nhập"** trong khung chat khi agent báo cần đăng nhập, có nút Đăng nhập.
7. **Đổi phím tắt**: mở/ẩn dock, hội thoại mới, đổi model.
8. **Kéo mép trái dock để đổi độ rộng** (và thanh trượt trong tab Chung, cùng giới hạn).

**Không làm ở đợt này:**
- Đường dẫn tuỳ chỉnh tới CLI, thêm agent ACP tuỳ ý, bật/tắt từng agent (mục 7.5 spec tổng) **[đã chốt: để sau đợt 5 — mục 16]**.
- Ước lượng chia phần context (hệ thống / công cụ / hội thoại): spec tổng mục 7.7 đã bỏ.
- Nhịp tiêu thụ quota, dự báo khi nào hết.
- Windows/macOS (đợt 5). Đợt 4 chỉ cần chạy trên Linux X11, nhưng không thêm mã chỉ chạy được trên Linux ngoài phần dock đã có.
- Đổi tài khoản giữa nhiều tài khoản của cùng một CLI (CLI tự quản lý; Edgemate chỉ gọi đăng nhập/đăng xuất).

## 3. Điều kiện cứng (giữ từ spec tổng, đợt 2 và đợt 3)

- Chỉ gọi CLI chính chủ qua giao thức chính thức của nó. **Edgemate không đọc, lưu, chuyển token hay credential.** Đăng nhập/đăng xuất chỉ là gọi lệnh hoặc phương thức chính chủ; CLI tự mở trình duyệt và tự lưu credential.
- Không gửi prompt chỉ để lấy context hay quota. Chỉ dùng: sự kiện có sẵn trong lượt trả lời, yêu cầu điều khiển không gọi model (`get_context_usage` với `detail:"summary"`), và tiến trình thăm dò ngắn (như catalog đợt 2) không gửi prompt.
- Tiến trình thăm dò dùng chung giới hạn số tiến trình với các chat (cơ chế `probe_permit` của đợt 3); thăm dò không bao giờ đuổi một chat đang trả lời.
- Không có thông tin cá nhân của tài khoản trên webview ngoài kiểu tài khoản: **không hiện email, tên tổ chức, id** **[assistant chốt]**.
- Giao diện vẫn là hỏi–đáp, gọn: hai vòng nhỏ, không thêm panel thường trực.
- Giữ mọi quy tắc của đợt 3: `ui_event` không mang tên lệnh/kết quả lệnh; lịch sử chỉ trên máy; không gửi lại tự động; handoff khi đổi agent; giới hạn số tiến trình (`MAX_LIVE`, `probe_permit`).
- Không ghi (log, `ui_event`, `quota.json`, SQLite, webview) email, tên tổ chức/workspace, id tài khoản, `authUrl`, hay stdout/stderr của lệnh đăng nhập/trạng thái. Chỉ đọc mã thoát hoặc các trường đã nêu ở mục 4.

### 3.1 Quy tắc gốc (mỗi mục có một chủ và một đường ghi)
1. **Config: một đường ghi.** `set_config` chỉ nhận phần của trang (`ConfigPatch`: `language`, `default_agent`, `glass_opacity`, `show_quota`). Mọi trường khác chỉ đổi qua lệnh riêng đã kiểm đầu vào: `default_cwd` ← `choose_default_folder`; `hotkey_*` ← `set_hotkey`; `dock_width` ← `set_dock_width`; `autostart` ← `set_autostart`; `last_agent` ← lệnh hiện có. `from_page` giữ nguyên mọi trường ngoài `ConfigPatch`; Rust kẹp `glass_opacity` về 0..=100. Mọi lệnh đổi config trả `AppConfig` mới và phát `config-updated`; webview chỉ áp giá trị Rust trả về, không giữ bản sao để ghi đè. `config::save` ghi nguyên tử (file tạm + đổi tên, dưới một mutex đĩa).
2. **Cache của Rust nằm ngoài `AppConfig`.** `context_windows.json` và `quota.json` (trong thư mục cấu hình app), ghi nguyên tử, lỗi ghi thì bỏ qua và giữ số trong bộ nhớ; đọc hỏng thì bỏ qua.
3. **Số liệu ngoài lượt đi kênh riêng.** Mỗi phiên agent nhận thêm một kênh telemetry `TelemetryTx` (truyền vào `spawn_with`, sống suốt tiến trình, tách khỏi `EventTx` của từng lượt và không bao giờ đi qua `ui_event`) với ba loại tin: `Context`, `Compacted`, `RateLimit`. Số context/nén đi qua `Recorder` (cùng hàng đợi với `Op::Session`/`Op::Reset` nên giữ đúng thứ tự); số quota đi vào `QuotaStore`.
4. **Hai lớp tiến trình ngoài chat.**
   - *Thăm dò ngắn* (catalog, quota, trạng thái Provider qua app-server/ACP; quá 20 giây thì huỷ): dùng chung một cổng thăm dò nối với `SessionManager::with_on_free` (mở rộng cơ chế `kick` của `CatalogStore` cho mọi loại thăm dò); không lấy được `probe_permit` thì xếp hàng và được thử lại khi có chỗ trống, không bao giờ đuổi chat đang trả lời. Với Codex, catalog + `account/read` + `account/rateLimits/read` **bắt buộc** gộp trong một tiến trình app-server khi trùng lúc (kể cả lúc khởi động). Lúc khởi động mỗi agent tối đa một thăm dò.
   - *Lệnh một phát* (`--version`, `claude auth status`, `agy login --status`; quá 5 giây thì huỷ) và *thao tác đăng nhập/đăng xuất do người dùng bấm* (tối đa một cái mỗi agent): chạy ngoài `MAX_LIVE`, không giữ `probe_permit` (để một lần đăng nhập 10 phút không chiếm chỗ của chat và không làm hiện sai "đang giải phóng chỗ"). Tìm chương trình bằng `launch::find_program`, chạy qua `setpriv --pdeathsig KILL` trong nhóm tiến trình riêng như mọi tiến trình agent.
   - `ProviderManager` (đăng nhập/đăng xuất/lệnh một phát đang chạy) và `QuotaStore` đăng ký trong `commands::quit()`: Thoát app thì huỷ, giết và chờ chúng như `CatalogStore::shutdown`.
5. **Rust gửi mã, webview dịch.** Nhãn khung quota, trạng thái, lỗi gửi dưới dạng trường có cấu trúc; chuỗi tiếng Việt/Anh nằm trong `src/lib/i18n.ts`. Không lưu chuỗi đã dịch vào `quota.json`.
6. **Trạng thái hiệu lực tính ở một chỗ.** Quy tắc "giờ đặt lại đã qua" (mục 6.2) chỉ có một hàm trong Rust (`QuotaState::effective(now)`); webview chỉ hiển thị kết quả (`quota_state`/`quota_states` luôn trả bản đã tính theo giờ hiện tại).

## 4. Dữ liệu mỗi CLI báo (đã kiểm trên bản đang cài)

| | Claude (stream-json) | Codex (app-server) | agy (ACP) |
|---|---|---|---|
| Token đã dùng | `get_context_usage` (control request, `detail:"summary"`, không gọi model) → `totalTokens` | `thread/tokenUsage/updated` → `tokenUsage.last.totalTokens` (không dùng `total`, đó là cộng dồn cả thread) | `session/update` `usage_update` → `used` |
| Cửa sổ context | cùng câu trả lời → `maxTokens` (đã tính ngưỡng tự nén nếu có); `autoCompactThreshold`, `isAutoCompactEnabled` | `tokenUsage.modelContextWindow` (có thể null; chỉ có sau sự kiện usage đầu tiên) | `usage_update` → `size` (có ngay sau `session/new`) |
| Tự nén | `system` `compact_boundary` `{compact_metadata:{trigger, pre_tokens}}` | thread item `contextCompaction` (`item/completed`) | không thấy tín hiệu |
| Quota | `rate_limit_event.rate_limit_info` `{status: allowed/allowed_warning/rejected, utilization 0..1, resetsAt (epoch giây), rateLimitType?, …}` — **chỉ có trong lượt trả lời** | `account/rateLimits/read` (đọc được khi không có lượt nào; tham số `{excludeResetCreditDetails:true}` cho lần đọc nền) → `rateLimits` (một `RateLimitSnapshot`) và `rateLimitsByLimitId` (map `limitId` → snapshot; `rateLimits` thường lặp lại một bucket của map, thường là `codex`); mỗi snapshot có `primary`/`secondary` `{usedPercent, windowDurationMins, resetsAt}`, `limitId`, `limitName`, `planType`, `rateLimitReachedType`, `spendControlReached`; `ordinaryUsageAllowed` nằm ở cấp trên cùng của câu trả lời. Đẩy `account/rateLimits/updated` chỉ mang `{rateLimits: snapshot}`, không có `threadId`, không có `ordinaryUsageAllowed`, không có `rateLimitsByLimitId` | không có (`quota/status` trả `-32601`) |
| Trạng thái đăng nhập | `claude auth status` (JSON: `loggedIn`, `authMethod`, `subscriptionType`) | `account/read` → `account` (null = chưa đăng nhập, cũng là trường hợp `requiresOpenaiAuth == false`); `account.planType` chỉ có khi `account.type == "chatgpt"` (kiểu `apiKey`/`amazonBedrock`/`gcp` không có) | `agy login --status` (chỉ đọc mã thoát 0/1, stdout/stderr bỏ); kiểu tài khoản lấy từ `session/new` `_meta.antigravity.tier.name` trong lần thăm dò catalog agy gần nhất (lưu cùng catalog, Provider đọc từ đó; chưa có thì không hiện kiểu) |
| Đăng nhập | `claude auth login --claudeai` (mở trình duyệt) | `account/login/start {type:"chatgpt"}` → `authUrl`; xong khi có `account/login/completed {success}` | `agy login` (mở trình duyệt; có `--no-browser`, `--status`) |
| Đăng xuất | `claude auth logout` | `account/logout` (`params: null`) | `agy logout` |

agy: chỉ dùng lệnh con `agy login` / `agy logout` (một cơ chế duy nhất). Gợi ý đăng nhập hiện có `agy acp --login` (`agent/mod.rs` `hint_for`, `src/lib/agents.ts`) đổi thành `agy login`; không dùng ACP `authenticate`/`logout`.
| Phiên bản | `claude --version` (`2.1.346 (Claude Code)`) | `codex --version` (`codex-cli 0.177.4`) | `agy --version` (`1.5.30`) |

Phiên bản: lấy token đầu tiên dạng `số.số.số` trong dòng đầu; quá 5 giây hoặc lỗi → `version: None`, không chặn trạng thái Provider.

Chưa biết chắc (phải xác nhận trong lần chạy thật có phép của chủ dự án, mục 14): khoá chi tiết từng khung (5 giờ, 7 ngày, theo model) bên trong `rate_limit_event`; `thread/tokenUsage/updated` có tới trước lượt đầu không; agy có giảm `used` sau tự nén không; tín hiệu "đăng nhập xong" của `claude auth login` và `agy login` khi không có TTY.

## 5. Vòng Context

### 5.1 Hiển thị
- Một vòng tròn nhỏ (cùng hàng với nút gửi), số % ở giữa: `used / window`, làm tròn xuống. Màu thường dưới 70%, **vàng ≥70%, đỏ ≥85%** (spec tổng).
- Hàng điều khiển `.crow` ở 320 px: hai vòng (mỗi vòng ~32 px) và nút gửi `flex: none`; hai chip (model, thư mục) `flex: 0 1 auto; min-width: 0` và co lại trước; dưới ~360 px chip thư mục chỉ còn biểu tượng 📁.
- Chưa có số liệu (chat mới, agent chưa trả lời lần nào, CLI không báo cửa sổ, hoặc `window == 0`) → vòng xám, không có số. `used == 0` với `window > 0` hiện 0%. `used > window` hiện 100%, đỏ. "Còn lại" = `window.saturating_sub(used)`.
- Bấm vào → popover: "x / y token" (định dạng nghìn theo ngôn ngữ), "còn lại z", ghi chú tự nén ("Agent tự nén khi đạt N token" khi có `compact_threshold`; "Agent vừa tự nén cuộc trò chuyện" khi có tín hiệu nén trong lượt gần nhất), nút **Hội thoại mới**. Không có thanh chia phần.

### 5.2 Context thuộc về đâu
- Context là của **phiên agent** trong một chat, tức là cặp (chat, agent) — đúng khoá `sessions` của đợt 3. Vòng hiện số của agent đang chọn trong chat đang mở.
- Đổi agent trong chat → vòng chuyển sang phiên của agent mới: xám nếu agent đó chưa trả lời trong chat này; lượt đầu của agent mới mang handoff nên số sẽ nhảy lên sau lượt đó.
- Lưu giá trị cuối vào bảng `sessions` (cột mới `ctx_used`, `ctx_window`, `ctx_compact_threshold`, `ctx_compacted`, `ctx_at`) để mở lại chat cũ vẫn thấy vòng (kèm "cập nhật lúc …" trong popover). Chỉ `Recorder` ghi các cột này (mục 3.1 quy tắc 3). Phiên bị mất (đợt 3 `reset_session`) thì xoá luôn số liệu **và phát `context-updated` với số rỗng** để vòng của dock đang mở xám ngay.
- Cờ `compacted`: đặt khi có tín hiệu nén; đặt lại `false` ở đầu lượt kế tiếp của cùng (chat, agent) (và ghi `ctx_compacted = 0` khi số liệu của lượt đó đến mà không có tín hiệu nén).
- `ContextState {conv_id, agent, used, window, compact_threshold, compacted, at}` (kiểu trả về của `context_of` và nội dung `context-updated`). `window` là `maxTokens` của Claude (đã tính ngưỡng nén); `compact_threshold` = `autoCompactThreshold` của Claude, chỉ có khi `isAutoCompactEnabled != false`; Codex và agy không có (None).
- Chat đang chạy ngầm vẫn cập nhật số của nó; dock chỉ vẽ số của chat đang mở.

### 5.3 Lấy số liệu
- **Claude**: ngay sau một `result` **không bị huỷ và không phải lỗi đăng nhập**, `Conn::run` gửi control request `get_context_usage {detail:"summary"}` bất đồng bộ, theo dõi bằng `request_id` ngoài `Turn`, **hết hạn sau 5 giây**; không chặn `TurnEnd`, `Cmd::Prompt` hay `Cmd::Shutdown` (có lượt mới đến hoặc tiến trình tắt thì bỏ câu trả lời muộn). Câu trả lời `control_response` được xử lý cả khi không có lượt (hiện `handle` bỏ qua khi `turn` là None; sửa lại). Ghi `totalTokens`, `maxTokens`, `autoCompactThreshold`. `compact_boundary` trong lượt → ghi cờ "vừa tự nén".
- **Codex**: mỗi `thread/tokenUsage/updated` của `thread_id` của backend (nhận cả giữa các lượt và trong lúc `thread/resume`) → `last.totalTokens`, `modelContextWindow`. `CodexBackend::Conn` theo dõi `current_model` (từ `result.thread.model` của `thread/start`/`thread/resume`, cập nhật bởi `p.model` của `turn/start` và `model/rerouted`). Khi `modelContextWindow` null: dùng giá trị cuối đã biết của `current_model` trong `context_windows.json` (map model → số token); chưa biết model hoặc chưa có giá trị thì vòng xám. `contextCompaction` → cờ "vừa tự nén".
- **agy**: mọi `SessionUpdate::UsageUpdate` của phiên đều được nhận, kể cả lúc `session/new`, giữa các lượt (không phụ thuộc `s_notif.sink`). Trong lúc `session/load` phát lại lịch sử (quy tắc bỏ phát lại của đợt 3) chỉ giữ `usage_update` cuối và chỉ ghi khi `session/load` thành công.
- Mọi số liệu đi qua Rust (kênh telemetry, mục 3.1), gửi tới webview bằng sự kiện `context-updated` mang `ContextState` (không có gì khác). Không tính token phía webview.

## 6. Vòng Quota

### 6.1 Một khung giới hạn
Rust chuẩn hoá mọi CLI về cùng một dạng (không có chuỗi đã dịch):
```
QuotaWindow { id: String, kind: five_hour | seven_day | seven_day_opus | seven_day_sonnet | overage | duration,
              window_mins: Option<u64>, bucket_name: Option<String>, used_percent: Option<u32> (0..100, null = chưa biết),
              resets_at: epoch giây | null, status: ok | warning | rejected }
QuotaState  { agent, windows: [QuotaWindow], exhausted: bool, warning: bool, plan: Option<String>, fetched_at, source: live | cache | none }
```
- `id` ổn định (khoá của `{#each}` và của việc gộp khung). Webview dịch nhãn từ `kind`/`window_mins`/`bucket_name` ("5 giờ"/"5 hours", "Tuần"/"Weekly", "Tuần (Opus)", …; `duration` → "N giờ"/"N ngày" theo `window_mins`).
- **Codex**: nếu `rateLimitsByLimitId` không rỗng thì chỉ duyệt các mục của nó (mỗi snapshot: `primary`, `secondary` → một khung; `id` = `limitId` + vị trí); `rateLimits` chỉ dùng khi map rỗng/null. Nhãn thêm `limitName` khi có nhiều bucket. `exhausted` = `ordinaryUsageAllowed == false` **hoặc** có snapshot với `rateLimitReachedType` khác null **hoặc** `spendControlReached == true`; không suy ra từ % hay giờ đặt lại. `plan` = `planType` của snapshot/`account.planType`.
- **Gộp cập nhật thưa (Codex)**: `account/rateLimits/updated` chỉ có `{rateLimits}`: thay đúng bucket `limitId` tương ứng, giữ nguyên `ordinaryUsageAllowed`, `plan` và các bucket khác đã biết (trường null không xoá giá trị cũ). Nếu bucket lạ hoặc không chắc → đọc lại bằng `account/rateLimits/read`. `Conn::handle` của Codex xử lý notification này **trước** bước `ours(thread, tid)` (thông báo không có `threadId`).
- **Claude**: mỗi `rate_limit_event` mang một `rateLimitType`; **gộp vào khung có cùng `rateLimitType`** (cập nhật `status`, `resets_at`, `used_percent`), giữ các khung khác (`five_hour`, `seven_day`, `seven_day_opus`, `seven_day_sonnet`, `overage`; khoá lạ → `kind: duration` không có `window_mins`, nhãn "Khác"). `used_percent = utilization × 100`; `utilization` vắng → `used_percent: null` (không coi là 0%, popover chỉ ghi trạng thái). `rejected` → khung `rejected`; `allowed_warning` → khung `warning`. `exhausted` = có khung `rejected` còn hiệu lực; `warning` = có khung `warning` còn hiệu lực hoặc ≥90%. Bộ đọc chịu khoá lạ/thiếu (bỏ qua, không lỗi).
- **agy**: `source: none`; vòng quota **ẩn** khi đang chọn agy; popover của agent khác ghi "agy không báo quota".
- **Lỗi lượt vì hết quota**: thêm `ErrorCode::QuotaExceeded` (`"quota_exceeded"`; thêm vào `agent/mod.rs`, `chatStore.ts`, `i18n.ts`). Quy tắc nhận diện trong Rust, không bao giờ chuyển chuỗi lỗi thô của CLI ra ngoài:
  - Codex (`turn_error_code`): `codexErrorInfo` thuộc `usageLimitExceeded`, `rateLimitExceeded`, `sessionBudgetExceeded`, `apiKeySpendLimitExceeded`, `projectSpendLimitExceeded`, `organizationSpendLimitExceeded` → `QuotaExceeded`, kèm đọc lại quota nền.
  - Claude: `is_error == true` và (`assistant.error == "rate_limit"` hoặc `api_error_status == 429` hoặc trong lượt có `rate_limit_event` `status == "rejected"`) → `QuotaExceeded`.
  - agy: ACP không có mã lỗi quota riêng đã kiểm; giữ `RequestFailed`, không đoán theo chuỗi.

### 6.2 Hiển thị
- Vòng hiện % của khung **còn hiệu lực** có `used_percent` cao nhất; màu như vòng context (vàng ≥70, đỏ ≥85); `exhausted` (hiệu lực) → đỏ đầy kèm dấu "!".
- Bấm → popover: mỗi khung một dòng: nhãn, thanh %, "đặt lại sau 2 giờ 14 phút" (hoặc "đặt lại lúc 14:30 thứ Năm" khi quá 24 giờ). Dưới cùng: tóm tắt hai agent còn lại (một dòng mỗi agent: khung cao nhất, hoặc "không báo quota", hoặc "chưa đăng nhập"). Kiểu tài khoản (`plan`) ở đầu popover.
- Claude chưa có lượt nào từ khi cài app → vòng xám, popover "Claude báo quota trong lúc trả lời; chưa có số liệu". Có số cũ → hiện kèm "cập nhật lúc …".
- **Khung còn hiệu lực** = `resets_at` là null hoặc lớn hơn bây giờ. Khung có `resets_at` đã qua là *hết hạn*: popover ghi "đã đặt lại, chờ cập nhật", không tính vào màu vòng, vào `exhausted`/`warning` hiệu lực, vào dải cảnh báo, và không làm mờ agent trong menu "Dùng agent khác". `QuotaState::effective(now)` (mục 3.1 quy tắc 6) trả `exhausted`/`warning` đã tính lại, nên Claude (không thăm dò được) không bị đỏ mãi sau khi đã đặt lại; nếu mọi khung đều hết hạn, vòng xám với ghi chú "đã đặt lại, sẽ cập nhật ở lượt tới".
- Codex: khi dock hiện mà có khung hết hạn thì Rust tự đọc lại `account/rateLimits/read` (giới hạn tần suất 60 giây); không xoá `ordinaryUsageAllowed` ở phía webview. Offline thì giữ ghi chú "đã đặt lại" thay vì khẳng định còn hết quota.
- Thời gian tương đối ("đặt lại sau…", "cập nhật lúc…") dùng một đồng hồ giao diện 30 giây chỉ chạy khi dock đang hiện **và** có popover quota/context hoặc dải cảnh báo đang mở; ẩn dock thì dừng (giữ ~0% CPU khi rảnh).
- Tắt được trong Cài đặt (tab Chung, "Hiện quota"): tắt thì ẩn vòng quota **và** dải cảnh báo.

### 6.3 Khi nào đọc
- **Codex**: Rust giữ bộ hẹn giờ (webview không hẹn giờ): đọc `account/rateLimits/read` lúc mở app (gộp với catalog, mục 3.1), khi webview gọi `refresh_quota(agent, force)` lúc mở popover (Rust bỏ qua nếu lần đọc cuối chưa quá 60 giây, trừ `force`), và mỗi 10 phút khi dock đang hiện. Nếu có `CodexBackend` đang sống thì gửi `account/rateLimits/read` ngay trên nó, không dựng tiến trình thăm dò mới (tiết kiệm một chỗ trong 4 và không đuổi chat rảnh). Lần đọc nền dùng `excludeResetCreditDetails:true`. `account/rateLimits/updated` gộp theo mục 6.1.
- **Claude**: chỉ từ `rate_limit_event` (kênh telemetry, nhận cả ngoài lượt).
- `QuotaStore` lưu `QuotaState` cuối của mỗi agent trong `quota.json` (nguyên tử; chỉ %, giờ, mã khung, `plan`; không có gì khác về tài khoản). Đăng xuất agent nào thì xoá `QuotaState` của agent đó cả trong bộ nhớ lẫn `quota.json` và phát `quota-updated` rỗng (mục 8.3).
- Rust gửi `quota-updated {QuotaState}`; webview đọc bằng `quota_state(agent)` / `quota_states()` (cả ba agent một lần, cho popover và menu đổi agent) và không tự gọi CLI.

## 7. Cảnh báo và "Dùng agent khác"

- Dải đỏ trên ô nhập hiện khi (và "Hiện quota" đang bật) agent đang chọn có, theo trạng thái **hiệu lực** (mục 6.2): `exhausted`, **hoặc** `warning` (kể cả Claude `allowed_warning` dưới 90% **[assistant chốt]**, vì chính CLI đã cảnh báo), **hoặc** khung cao nhất ≥90%. Nội dung: "Codex đã dùng 94% khung 5 giờ (đặt lại sau 1 giờ 20 phút)", "Codex đã hết quota (đặt lại …)", hoặc khi không có % (Claude `allowed_warning` thiếu `utilization`): "Claude báo sắp hết quota khung 5 giờ".
- Đóng được (✕). Khoá đóng = (agent, mức: cảnh báo/hết, `id` khung, `resets_at` của khung). Dải hiện lại khi mức nặng hơn, khi agent đổi, hoặc khi khung sang kỳ mới (`resets_at` đổi, hoặc đã tụt dưới ngưỡng rồi lên lại).
- Nút **Dùng agent khác** → menu nhỏ liệt kê hai agent còn lại, mỗi dòng kèm trạng thái (khung cao nhất, "chưa đăng nhập", "chưa cài", "không báo quota"). Agent đã hết quota (hiệu lực), chưa đăng nhập hoặc chưa cài (`not_found`) bị làm mờ và không chọn được.
- Chọn một agent → **đổi agent ngay trong chat đang mở** **[chủ dự án]**, đúng như chọn agent trong bộ chọn của đợt 3 (`switch_agent`, dòng "Đã chuyển sang …", phần chat cũ đi kèm câu hỏi tiếp theo). **Không gửi gì**; câu đang gõ dở vẫn ở ô nhập. Chat chưa lưu (chưa gửi câu nào) thì chỉ đổi agent của chat mới. Đổi agent xoá `chat.error` đang hiện (kể cả thẻ lỗi quota).
- Đang có câu trả lời chạy → nút mờ, gợi ý "Dừng câu trả lời trước khi đổi agent" (đợt 3 không cho đổi khi đang chạy).
- Một lượt bị từ chối vì hết quota (`ErrorCode::QuotaExceeded`, mục 6.1) → giữ cách báo lỗi hiện có (chuỗi dịch của mã lỗi), kèm cùng nút Dùng agent khác trong thẻ lỗi.

## 8. Cài đặt

### 8.1 Mở ở đâu
- **[đã chốt — mục 16]** Cài đặt là một **panel trong dock** (phủ khung chat, có nút ← quay lại), không phải cửa sổ riêng. Lý do: dock là cửa sổ duy nhất, đã giải xong focus bàn phím trên Cinnamon; cửa sổ thứ hai phải giải lại focus, vị trí, kính, và đợt 5 phải làm lại cho Windows/macOS. Mục "Cài đặt…" trên tray: hiện dock rồi mở panel. Esc trong panel: đóng panel (không ẩn dock).
- **Chuỗi Esc** (một chỗ duy nhất trong `Dock.svelte`, từ trên xuống, Esc chỉ xử lý mục đầu tiên đang mở): autocomplete > ghi phím > lightbox / xác nhận đăng xuất / hỏi khi thoát > popover (context, quota, đổi agent, bộ chọn, lịch sử, menu bánh răng) > panel Cài đặt > ẩn dock. Mở popover hay panel nào thì đóng các cái còn lại (kể cả khi tray gửi `open-settings`).
- Ba tab: **Chung · Provider · Phím tắt**. Thay đổi lưu ngay (không có nút Lưu). Trường của trang (`ConfigPatch`) qua `set_config`; trường còn lại qua lệnh riêng của nó (mục 3.1 quy tắc 1); webview áp `AppConfig` do Rust trả về/`config-updated`.

### 8.2 Tab Chung
| Mục | Giá trị | Ghi chú |
|---|---|---|
| Ngôn ngữ | Theo hệ thống / Tiếng Việt / English | đã có trong `AppConfig.language` |
| Agent mặc định | agy / Codex / Claude | `default_agent` quyết định agent **lúc mở app** (thay `last_agent` ở khởi động); "Hội thoại mới" giữ agent đang chọn như hiện nay; `last_agent` vẫn ghi nhưng không dùng để khởi động **[assistant chốt]** |
| Thư mục làm việc mặc định | hiện đường dẫn + nút "Chọn…" (hộp chọn thư mục của hệ thống) | chỉ Rust đặt; `choose_default_folder` dùng hộp chọn không chặn (`pick_folder(callback)` + oneshot, không `blocking_pick_folder` trên luồng worker), lưu rồi trả `Option<AppConfig>` (None = huỷ); nếu chat chưa lưu thì làm mới catalog theo thư mục mới |
| Độ rộng dock | thanh trượt từ `min_width` đến `max_width` của `dock_bounds()`, hiện số px | gọi `set_dock_width(w,false)` khi `input`, `set_dock_width(w,true)` khi `change`; không qua `set_config` (mục 10) |
| Độ trong của kính | 0–100% (mặc định 100% = như hiện nay) | alpha lớp phủ `#101318` = `1 − 0,54 × (giá trị/100)`: 100% → 0,46 (hiện nay), 0% → đặc. Đặt qua biến CSS của `.dock::before`. Khi không có kính (`bg === null`) thanh trượt bị mờ kèm ghi chú "Kính không khả dụng trên máy này" |
| Hiện quota | bật/tắt (mặc định bật) | mục 6.2, 7 |
| Mở cùng máy | bật/tắt (mặc định tắt) | `tauri-plugin-autostart` (thêm vào `Cargo.toml` dưới `cfg(not(any(target_os="android",target_os="ios")))`), chỉ gọi từ Rust qua `set_autostart(enabled) -> Result<AppConfig,String>` (không cấp quyền autostart cho webview). Bật/tắt OS lỗi → trả lỗi, công tắc quay về trạng thái cũ. Lúc khởi động đọc trạng thái thật của OS (`~/.config/autostart/*.desktop` có thể bị sửa ngoài) và đồng bộ `autostart` theo đó |

- Đổi ngôn ngữ áp ngay cho cả menu tray (Rust dựng lại menu khi `language` đổi) và webview; chọn lại "Theo hệ thống" thì chạy lại `detectLanguage(navigator.language)`.

### 8.3 Tab Provider
- Một thẻ mỗi CLI (agy, Codex, Claude): icon, tên, phiên bản (hoặc "chưa cài"), trạng thái ("đã đăng nhập · Team", "chưa đăng nhập", "không đọc được trạng thái", "đang tải"), nút **Đăng nhập** / **Đăng xuất**, nút làm mới (↻). Đăng nhập bằng API key/Bedrock/GCP hoặc `subscriptionType` null: ghi kiểu tài khoản chung ("API key", "Bedrock", "GCP") hoặc bỏ phần "· …", không để "Đã đăng nhập · " cụt.
- Chưa cài → giữ đúng thẻ `not_found` hiện có: ghi chú "chưa cài" và `which <cli>` (bấm để copy). Đợt 4 **không thêm lệnh cài** (mã hiện chỉ có `which`, và chuỗi cài không kiểm chứng được) **[assistant chốt]**.
- Trạng thái đọc bằng mục 4 (`claude auth status`, `agy login --status` là lệnh một phát; Codex `account/read` qua thăm dò gộp), lúc mở tab và sau mỗi đăng nhập/đăng xuất, theo hai lớp tiến trình ở mục 3.1. Kiểu tài khoản: Claude `subscriptionType`, Codex `account.planType`, agy `tier.name` (từ catalog). **Không hiện email/tổ chức ở bất cứ đâu, kể cả trong Cài đặt** **[assistant chốt]**: kiểu tài khoản là đủ; ai dùng nhiều tài khoản thì đăng xuất rồi đăng nhập lại để chọn.
- **Đăng nhập** (chạy ngoài `MAX_LIVE`, mục 3.1; một lần mỗi agent; bấm lại khi đang chờ thì đưa về luồng đang chờ):
  - Codex: `account/login/start {type:"chatgpt"}` trên một app-server riêng cho việc đăng nhập. Rust phân tích `authUrl` và **chỉ chấp nhận scheme `https`** (không `file:`, `javascript:`, scheme khác) rồi mới mở bằng `tauri_plugin_opener::OpenerExt::open_url`; `authUrl` không bao giờ gửi tới webview hay ghi log. Chờ `account/login/completed`; Huỷ → `account/login/cancel`. Hết 10 phút → huỷ và báo.
  - Claude: chạy `claude auth login --claudeai`; agy: chạy `agy login`. Cả hai chạy không TTY với stdin null, stdout/stderr bỏ; CLI tự mở trình duyệt. Xong khi thoát mã 0, rồi đọc lại trạng thái. **Điều kiện chuyển sang terminal**: tiến trình thoát mã khác 0 trong 10 giây đầu. Khi đó mở terminal hệ thống (bên dưới) và thành chế độ "mở trong terminal": Edgemate **không dựa vào mã thoát của terminal**, mà đọc lại trạng thái mỗi 3 giây (lệnh một phát) đến khi đã đăng nhập hoặc hết 10 phút; Huỷ chỉ dừng việc chờ (người dùng tự đóng terminal).
  - Terminal hệ thống trên Linux, thử theo thứ tự, truyền bằng argv (không `sh -c`, không ghép chuỗi): `gnome-terminal --wait -- <bin> <args…>`, `xfce4-terminal --disable-server -x <bin> <args…>`, `konsole --nofork -e <bin> <args…>`, `xterm -e <bin> <args…>`. Không dùng `x-terminal-emulator` (có thể là wrapper tách ngay). Không có terminal nào → trạng thái `manual_required`: thẻ hiện lệnh để người dùng tự chạy (bấm để copy). Edgemate không nhận mã, không đọc đầu ra của terminal.
  - Trong lúc chờ: thẻ hiện "Đang chờ đăng nhập trong trình duyệt…" + Huỷ (dừng tiến trình đăng nhập do Edgemate chạy).
- **Đăng xuất**: hỏi xác nhận ("Đăng xuất Codex? Các chat Codex đang chạy sẽ dừng."). Rồi theo thứ tự: (1) `SessionManager::block_agent(agent)` (chặn gửi mới và dựng phiên mới của agent đó), (2) `discard_agent(agent)` dừng các tiến trình chat của agent và chờ chúng tắt; không tắt kịp thì bỏ đăng xuất, mở chặn, trả `busy`, (3) huỷ/chờ thăm dò catalog, quota, trạng thái của agent đó, (4) gọi `claude auth logout` / `account/logout` (`params: null`) / `agy logout`, (5) **xoá `QuotaState` (bộ nhớ và `quota.json`) và catalog cache của agent đó**, phát `quota-updated` rỗng, (6) mở chặn, đọc lại trạng thái. Nhờ (5), tài khoản cũ không để lại số quota hay dải đỏ.
- Sau đăng nhập: làm mới catalog và quota của agent đó (Claude chỉ có quota sau lượt kế tiếp).

### 8.4 Thẻ "chưa đăng nhập" trong khung chat
- Lỗi `auth_required` của một lượt (đã có từ đợt 2) hiện thêm nút **Đăng nhập** (cùng luồng 8.3) cạnh lệnh gợi ý hiện có. Đăng nhập xong: thẻ ghi "Đã đăng nhập, gửi lại câu hỏi"; **không tự gửi lại** (quy tắc không gửi lại tự động của đợt 3).
- `Picker.svelte` ở trạng thái `signed_out` cũng hiện nút **Đăng nhập** (cùng luồng) thay cho dòng lệnh tĩnh.
- Chọn một agent đang biết là chưa đăng nhập (từ catalog/Provider) → khung chat trống hiện thẻ "Codex chưa đăng nhập" + nút Đăng nhập, ô nhập vẫn gõ được.

## 9. Phím tắt

| Hành động | Mặc định | Phạm vi |
|---|---|---|
| Mở/ẩn dock | `Ctrl+Alt+A` (giữ như hiện nay; Super bị menu Cinnamon chiếm — mặc định theo từng OS là việc của đợt 5) | toàn cục |
| Hội thoại mới | `Ctrl+N` **[assistant chốt]** | chỉ khi dock có focus |
| Đổi model (mở bộ chọn) | `Ctrl+Shift+M` **[assistant chốt]** | chỉ khi dock có focus |

- Tab Phím tắt: mỗi hành động một ô; bấm vào ô → "Nhấn tổ hợp phím…", nhấn tổ hợp → lưu. Ghi bằng `e.code` (không bị Shift đổi ký hiệu hay bộ gõ Telex/IBus làm lệch) rồi đổi sang tên phím của plugin global-shortcut. Esc huỷ việc ghi (chỉ huỷ ghi, không đóng Cài đặt). Nút "Mặc định" mỗi dòng.
- **Luật phím (kiểm trong Rust, `set_hotkey`, không chỉ ở webview)**: phím không phải F1–F24 phải có ít nhất một trong Ctrl/Alt/Super; Shift một mình không đủ (nếu không `Shift+N` sẽ nuốt chữ hoa khi gõ). F1–F24 dùng được có hoặc không phím bổ trợ. `set_hotkey(action: "toggle"|"new_chat"|"model", spec) -> Result<AppConfig, HotkeyError>` với `HotkeyError` = `invalid` | `duplicate` | `taken`.
- Phím toàn cục: tách đăng ký lúc khởi động khỏi `replace_global_hotkey(app, old, new)`: `new == old` thì không làm gì; đăng ký phím mới **trước**, thành công mới gỡ phím cũ (thay vì `unregister_all()` trước như hiện nay), lưu, xoá `HotkeyStatus` cũ và phát `hotkey-error: null`; thất bại thì giữ phím cũ, **không** ghi đè `HotkeyStatus` và không bật cảnh báo `hotkeyWarn` trên cùng dock, chỉ báo `taken` ngay tại ô.
- Hai phím trùng nhau hoặc trùng phím toàn cục → `duplicate`, không lưu.
- Khi đang ghi phím: tạm ngưng phím trong dock; ghi phím `toggle` thì tạm bỏ qua chính phím toàn cục đang dùng (hoặc huỷ ghi khi nhận `dock-hidden`) để dock không bị ẩn giữa chừng.
- Phạm vi phím trong dock: `hotkey_new_chat` và `hotkey_model` bị chặn khi đang ghi phím, khi Cài đặt hoặc lightbox đang mở; `hotkey_model` còn bị chặn khi `chat.running` (như `openPicker()`).
- Lưu trong `AppConfig`: `hotkey_toggle` (đã có), `hotkey_new_chat`, `hotkey_model` (mới, cùng định dạng plugin global-shortcut); chỉ đổi qua `set_hotkey`.
- `edgemate --toggle` giữ nguyên.

## 10. Kéo mép trái để đổi độ rộng

- Dải 6 px ở mép trái dock: con trỏ mũi tên ngang (`ew-resize`), rê vào thì sáng lên; kéo thì hiện nhãn "460 px" cạnh con trỏ.
- Giới hạn: tối thiểu 320 px, **tối đa 50% chiều rộng màn hình chính**, tính cùng đơn vị (logical px). Sửa luôn lỗi hiện có: `dock::show` (`dock/mod.rs`) và `set_config` kẹp 320 theo physical px; từ nay kẹp theo logical px rồi mới nhân hệ số scale.
- `dock_bounds() -> {min_width, max_width}` (logical px của màn hình chính; `min = 320`, `max = max(320, floor(rộng_màn_hình / scale / 2))`). Thanh trượt tab Chung và việc kẹp phía webview dùng giá trị này, không dùng `window.screen.width` (trên X11 nhiều màn hình đó là chiều rộng cả màn hình ảo).
- **Cửa sổ**: `tauri.conf.json` đổi `resizable` thành `true` (dock không có khung hệ thống, `decorations:false`, người dùng không kéo mép bằng trình quản lý cửa sổ được) để X11 không giữ gợi ý kích thước cố định; kích thước tối thiểu/tối đa đặt theo `dock_bounds`. Rust đổi kích thước và vị trí trên luồng chính theo thứ tự không làm mép phải nhảy: khi rộng ra thì dời trước rồi mở rộng, khi hẹp lại thì thu hẹp trước rồi dời; tối đa một lần mỗi khung hình.
- **Kéo (webview)**: `pointerdown` trên dải, `setPointerCapture`, tính theo `e.screenX` (không dùng `clientX`, vì cửa sổ dời theo con trỏ sẽ gây dao động). `pointercancel`, `lostpointercapture` hoặc `dock-hidden` đều chốt như thả chuột (`commit: true`) để strut và kính không bao giờ để cũ. Phân biệt bấm với kéo (ngưỡng vài px) để bấm đúp không kích hoạt dựng lại kính thừa.
- Trong lúc kéo: phần giữ chỗ (strut) và ảnh nền kính chỉ tính lại **khi thả chuột**.
- Bấm đúp vào dải → về 420 px. Độ rộng được nhớ (`dock_width`), thanh trượt tab Chung cập nhật theo.
- Lệnh `set_dock_width(width: u32, commit: bool) -> Result<u32, String>` (tên `commit` vì `final` là từ khoá Rust): trả độ rộng logical đã kẹp; `commit == true` thì lưu `dock_width` (qua đường ghi config ở mục 3.1), cập nhật strut và `dock::CURRENT`, phát `dock-resized` để `Dock.svelte` gọi `glass.refresh()`.

## 11. Lưu trữ

- `config.json` (`AppConfig`) thêm: `hotkey_new_chat`, `hotkey_model`, `glass_opacity` (0–100), `show_quota` (bool), `autostart` (bool). Trường thiếu lấy mặc định (`serde(default)`). Ghi nguyên tử, một đường ghi (mục 3.1 quy tắc 1).
- `context_windows.json` (Rust-only): map model → số token (cache mục 5.3). Không nằm trong `AppConfig`.
- `quota.json` (Rust-only): `QuotaState` cuối của từng agent (mục 6.3). Đọc hỏng → bỏ qua; lỗi ghi → bỏ qua, giữ bộ nhớ.
- SQLite (`history.sqlite`): bảng `sessions` thêm `ctx_used`, `ctx_window`, `ctx_compact_threshold`, `ctx_compacted`, `ctx_at` (migration theo phiên bản như đợt 3, lên version 4).
- Không lưu email, tên tổ chức, id tài khoản, URL đăng nhập.

## 12. Lệnh và sự kiện mới (Rust ↔ webview)

| Lệnh | Trả về / lỗi |
|---|---|
| `quota_state(agent)`, `quota_states()` | `QuotaState` (đã `effective(now)`) / cả ba agent |
| `refresh_quota(agent, force)` | `QuotaState`; Rust giới hạn 60 giây trừ `force` |
| `provider_status()`, `refresh_provider(agent)` | `ProviderStatus` (như sự kiện bên dưới) |
| `login(agent)`, `cancel_login(agent)`, `logout(agent)` | `Result<(), String>`; lỗi: `busy`, `not_found`, `already_waiting` |
| `choose_default_folder()` | `Result<Option<AppConfig>, String>` |
| `set_dock_width(width, commit)`, `dock_bounds()` | `Result<u32, String>`, `{min_width, max_width}` |
| `set_hotkey(action, spec)` | `Result<AppConfig, HotkeyError>` (`invalid`/`duplicate`/`taken`) |
| `set_autostart(enabled)` | `Result<AppConfig, String>` |
| `context_of(conv_id, agent)` | `Option<ContextState>` |

- Sự kiện: `context-updated` (`ContextState`), `quota-updated` (`QuotaState`), `config-updated` (`AppConfig`), `dock-resized`, `provider-updated {agent, auth_status: loading | not_found | signed_in | signed_out | unknown, version: Option<String>, plan: Option<String>, login: idle | waiting | logging_out | failed | manual_required}`.
- Mọi lệnh kiểm tra đầu vào ở ranh giới (agent thuộc 3 loại, `conv_id` hợp lệ như đợt 3, độ rộng là số, phím đúng cú pháp và luật mục 9, `glass_opacity` 0..=100).
- Cấp quyền: webview không có quyền autostart và không có quyền mở URL tuỳ ý cho đăng nhập; mở `authUrl` chỉ từ Rust.

## 13. Lỗi và trường hợp biên

- CLI chưa cài / không chạy được / trả lời lạ → vòng xám, thẻ Provider "không đọc được trạng thái" + ↻; không crash, không chặn chat.
- Thăm dò quá 20 giây (lệnh một phát quá 5 giây) → huỷ, giữ số cũ (ghi "cập nhật lúc …").
- Đồng hồ máy lệch: "đặt lại sau" tính theo đồng hồ máy; giờ đặt lại đã qua xử lý như 6.2.
- Đăng xuất trong lúc chat của agent đó đang chạy → dừng như mục 8.3 trước khi gọi logout.
- Hai cửa sổ đăng nhập cùng lúc cho cùng một agent → chỉ một; bấm lại khi đang chờ thì đưa về luồng đang chờ.
- Thoát app khi đang đăng nhập/đăng xuất/thăm dò → bị huỷ và giết như mục 3.1 quy tắc 4.
- `rate_limit_event` thiếu `utilization` → `used_percent: null`, không tính 0%.
- `rate_limit_event` có `utilization > 1` → hiện 100%.
- Context: `used > window` (agent vượt rồi tự nén) → hiện 100%, đỏ.
- Đổi agent bằng dải cảnh báo khi chat đang được ghi (đợt 3 `switch_now` từ chối khi bận) → báo "busy" như đổi agent thường.

## 14. Kiểm thử

- Rust: bộ đọc cho từng nguồn (mục 4) với dữ liệu mẫu đúng hình dạng đã tra; chuẩn hoá `QuotaState` (khử trùng `rateLimits`/`rateLimitsByLimitId`, `rateLimitReachedType` trong snapshot, `spendControlReached`, gộp theo `rateLimitType` của Claude, `utilization` vắng, giờ đã qua, Claude hồi phục sau khi đặt lại); gộp `account/rateLimits/updated` thưa; `ErrorCode::QuotaExceeded` cho từng CLI; migration `sessions` v3→v4; `compacted` đặt/xoá đúng lúc; `reset_session` phát `context-updated` rỗng; clamp độ rộng theo scale; `dock_bounds`; `from_page` không đổi trường ngoài `ConfigPatch`; `config::save` nguyên tử; thứ tự đăng ký phím (phím mới hỏng → giữ phím cũ, `new == old` là no-op, không ghi đè `HotkeyStatus`, Shift một mình bị từ chối); chuẩn hoá phiên bản.
- Bảo mật/đồng thời (như chuẩn đợt 3): không có email/tên tổ chức/id/`authUrl` trong `QuotaState`, `ProviderStatus`, `quota.json`, `ui_event`; `authUrl` scheme khác `https` bị từ chối; đăng xuất chỉ chạm agent đó, chặn gửi mới, xoá quota Claude; thăm dò không giữ `probe_permit` khi đăng nhập; `quit()` huỷ đăng nhập/thăm dò đang chạy; `account/rateLimits/updated` không có `threadId` vẫn nhận khi không có lượt; `get_context_usage` không chặn `TurnEnd`/Stop và hết hạn 5 giây.
- Giả lập CLI: fake hiện có (`tests/fixtures`) thêm Codex `thread/tokenUsage/updated`, `account/rateLimits/read|updated`, `account/read`, `account/login/start|completed|cancel`, `account/logout`; Claude `rate_limit_event`, `compact_boundary`, `get_context_usage`; agy `usage_update` (kể cả ngay sau `session/new`). Lệnh đăng nhập/đăng xuất/phiên bản/trạng thái (`claude auth …`, `agy login|logout|--version`, `--version`) chạy qua một điểm tiêm lệnh để thay bằng script giả; không thêm `authenticate`/`logout` vào `fake-acp-agent.mjs`.
- Webview (vitest, tách thành thành phần và module `src/lib/` thuần như `picker.ts`/`draft.ts`/`glass.ts`: `Settings.svelte`, `ContextRing.svelte`, `QuotaRing.svelte`, `QuotaBanner.svelte`, `ResizeHandle.svelte`, `lib/quota.ts`): vòng (màu theo ngưỡng 70/85, xám khi thiếu số hoặc `window == 0`), popover, dải cảnh báo (≥90, hết, `warning`, đóng/hiện lại theo khoá đóng), "Dùng agent khác" gọi `switch_agent` cho chat đã lưu, không gửi gì và xoá `chat.error`, Cài đặt (lưu ngay, áp `AppConfig` trả về), chuỗi Esc, ghi phím (Esc huỷ, thiếu phím bổ trợ, trùng), kéo mép (giới hạn, bấm đúp về 420, `pointercancel` chốt), đồng hồ giao diện chỉ chạy khi cần.
- Chạy thật (chỉ khi chủ dự án đồng ý dùng quota, như `tests/live_cli.rs`): một lượt Claude để chụp một `rate_limit_event` thật làm dữ liệu mẫu; một lượt Codex xem `thread/tokenUsage/updated`; một lượt agy xem `usage_update` sau lượt. Bộ đọc Claude viết chịu khoá lạ nên không phải chờ bước này để bắt đầu **[assistant chốt]**. **Không** chạy đăng nhập/đăng xuất tự động; chủ dự án tự thử nút trên máy.

## 15. Các hướng đã cân nhắc

| Chủ đề | Hướng | Chọn |
|---|---|---|
| Cài đặt | Panel trong dock / cửa sổ popup riêng | Panel **[assistant chốt]** (mục 8.1) |
| Context Claude | `get_context_usage` sau mỗi lượt / cộng `usage` trong stream | `get_context_usage`: CLI đã tính sẵn cửa sổ và ngưỡng nén; cộng `usage` phải đoán cách CLI tính |
| Quota Codex | Thăm dò định kỳ / chỉ khi có chat Codex sống | Thăm dò ngắn (lúc mở app, mở popover, 10 phút khi dock hiện) + đẩy từ tiến trình sống |
| Đăng nhập Claude/agy | Chạy lệnh không TTY, thiếu TTY thì mở terminal / luôn mở terminal | Thử không TTY trước (đỡ một cửa sổ), thiếu thì terminal |
| "Dùng agent khác" | Đổi trong chat / mở chat mới chỉ mang câu đang gõ | Đổi trong chat **[chủ dự án]** |
| Đăng nhập Claude/agy | Lệnh con `agy login`/`logout` / ACP `authenticate`/`logout` | Lệnh con (có `--status`, một cơ chế duy nhất) |
| Tiến trình đăng nhập | Giữ `probe_permit` / chạy ngoài `MAX_LIVE` | Ngoài `MAX_LIVE` (không chiếm chỗ chat 10 phút) |

## 16. Các câu đã chốt

Chủ dự án giao assistant tự chốt (2026-12-15) và sẽ phản hồi sau khi thử. Không còn câu hỏi mở.
1. Cài đặt là **panel trong dock** (mục 8.1).
2. Đường dẫn CLI tuỳ chỉnh, agent ACP tuỳ thêm, bật/tắt agent: **để sau đợt 5**.
3. Phím trong dock: `Ctrl+N` (hội thoại mới), `Ctrl+Shift+M` (đổi model).
4. **[assistant chốt]** Không hiện email/tổ chức ở bất cứ đâu, kể cả tab Provider (mục 8.3). Lý do: đơn giản, ít rủi ro lộ; kiểu tài khoản đủ để biết đang dùng gì.
5. **[assistant chốt]** `default_agent` áp dụng lúc mở app; "Hội thoại mới" giữ agent đang chọn (mục 8.2). Lý do: đổi cách "Hội thoại mới" đang chạy sẽ gây bất ngờ; mở app là chỗ duy nhất chưa có lựa chọn của người dùng.
6. **[assistant chốt]** Thẻ "chưa cài" giữ `which <cli>`, không thêm lệnh cài (mục 8.3). Lý do: không có chuỗi cài chính chủ đã kiểm chứng.
7. **[assistant chốt]** Đăng nhập Claude/agy: thử không TTY trước, thoát lỗi trong 10 giây thì mở terminal ở chế độ đọc lại trạng thái; dùng `agy login`/`agy logout`, bỏ `agy acp --login` (mục 8.3). Lý do: đỡ mở một cửa sổ khi không cần, không dựa vào mã thoát của terminal tách tiến trình.
8. **[assistant chốt]** Chưa chạy lượt thật trước khi viết mã; bộ đọc Claude chịu khoá lạ, lượt chụp `rate_limit_event` thật làm khi chủ dự án cho phép dùng quota (mục 14). Lý do: không tiêu quota khi chưa được phép.
9. **[assistant chốt]** Dải cảnh báo hiện cả khi Claude báo `allowed_warning` dưới 90% (mục 7). Lý do: chính CLI đã cảnh báo; chờ tới 90% có thể quá muộn.
10. **[assistant chốt]** Dock `resizable: true` và đổi độ rộng bằng `set_dock_width` (mục 10); Rust-only cho `context_windows.json`, `quota.json` (mục 3.1).

## Phụ lục A. Nguồn tra cứu

- Claude: `get_context_usage` chạy thật trên 2.1.346 (trả `totalTokens`, `maxTokens`, `autoCompactThreshold`, `isAutoCompactEnabled`); `rate_limit_event`, `compact_boundary`, `ModelUsage` theo tài liệu Agent SDK (code.claude.com/docs/en/agent-sdk/typescript); `claude auth status` chạy thật.
- Codex: schema sinh bằng `codex app-server generate-json-schema` (0.177.4): `ThreadTokenUsageUpdatedNotification`, `GetAccountRateLimitsResponse`, `RateLimitSnapshot`, `RateLimitWindow`, `LoginAccountParams/Response`, `AccountLoginCompletedNotification`; `account/read` và `account/rateLimits/read` chạy thật không cần thread.
- agy: `usage_update {used:0, size:1048576}` thấy thật ngay sau `session/new`; `quota/status` trả `-32601`; `agy login --help`, `agy login --status`.
- Mã hiện có: `src-tauri/src/agent/{claude,codex,acp,catalog,launch}.rs` chưa đọc usage/quota/tài khoản; `rate_limit_event` đang bị bỏ qua.

## 17. Sửa sau review spec (2026-12-15)

Đã kiểm lời của reviewer với mã (`config.rs`, `claude.rs`, `codex.rs`, `shell.rs`, `dock/mod.rs`, `tauri.conf.json`, `agent/mod.rs`, `agents.ts`, `Picker.svelte`), `codex app-server generate-json-schema` (0.177.4) và `agy login --help`; các điểm đó đều đúng.

- C1 — mục 3.1 quy tắc 1–2, 8.1, 11, 12: `ConfigPatch` cho `set_config`, mỗi trường còn lại một lệnh riêng, lệnh trả `AppConfig` + `config-updated`, `save` nguyên tử; `context_windows` chuyển sang `context_windows.json` Rust-only; `glass_opacity` kẹp trong Rust.
- C2 — mục 3.1 quy tắc 3, 5.3: kênh telemetry theo phiên tách khỏi `EventTx`, qua `Recorder`/`QuotaStore`; Claude gửi `get_context_usage` bất đồng bộ, hết hạn 5 giây, không sau lượt bị huỷ/lỗi đăng nhập; Codex xử lý `account/rateLimits/updated` trước `ours()`; agy nhận `usage_update` ngoài `sink`.
- C3 — mục 3.1 quy tắc 4, 8.3, 13: hai lớp tiến trình (thăm dò ngắn dùng cổng chung nối `on_free`; lệnh một phát và đăng nhập/đăng xuất ngoài `MAX_LIVE`), Codex bắt buộc gộp một thăm dò, `ProviderManager`/`QuotaStore` đăng ký vào `quit()`.
- C4 — mục 4, 6.1, 6.2, 6.3: sửa schema Codex (`rateLimitReachedType` trong snapshot, khử trùng, `spendControlReached`, `params: null`, `planType`), gộp cập nhật thưa, Claude gộp theo `rateLimitType`, `utilization` vắng là null, khung hết hạn không còn tính `exhausted`.
- C5 — mục 6.1: thêm `ErrorCode::QuotaExceeded` và quy tắc nhận diện Codex/Claude; agy giữ `RequestFailed`.
- C6 — mục 5.2, 5.3, 11: thêm `compact_threshold` (cột `ctx_compact_threshold`), `compacted` đặt lại ở đầu lượt kế, `reset_session` phát `context-updated` rỗng.
- C7 — mục 4, 8.3, 14, 15, 16: `authUrl` chỉ `https` và không ra webview, không ghi stdout/stderr, một cơ chế agy (`agy login`/`logout`, đổi gợi ý `agy acp --login`), argv terminal cụ thể và chờ bằng đọc trạng thái, đăng xuất chặn theo agent, xoá quota và catalog cache.
- I1 — mục 6.1, 3.1 quy tắc 5: `QuotaWindow` có `id`/`kind`/`window_mins`, nhãn dịch ở `i18n.ts`.
- I2 — mục 10, 12: `resizable: true`, kéo bằng `screenX` + `setPointerCapture`, chốt khi `pointercancel`/`dock-hidden`, `dock_bounds`, `set_dock_width(width, commit)` trả độ rộng và phát `dock-resized`, sửa kẹp logical px.
- I3 — mục 9: luật phím trong Rust (không Shift một mình), `replace_global_hotkey`, `e.code`, không ghi đè `HotkeyStatus` khi thất bại, phạm vi phím trong dock.
- I4 — mục 8.2: `default_agent` lúc mở app, tray đổi ngôn ngữ ngay, công thức alpha kính và trường hợp không có kính, autostart chỉ từ Rust và đồng bộ OS, `choose_default_folder` không chặn.
- I5 — mục 4, 7, 8.3, 12: bỏ lệnh cài (giữ `which`), `provider-updated` đủ trạng thái, `tier.name` lấy từ catalog, menu đổi agent làm mờ `not_found`, xoá `chat.error` khi đổi agent, khoá đóng dải cảnh báo, `warning` kích hoạt dải, Rust hẹn giờ quota, `quota_states()`, bảng chữ ký lệnh.
- I6 — mục 5.1, 6.2, 8.1: flex cho `.crow` ở 320 px, chuỗi Esc, đồng hồ giao diện chỉ chạy khi cần.
- I7 — mục 5.3, 14: Codex theo dõi `current_model`; kiểm thử thêm bảo mật/đồng thời và điểm tiêm lệnh CLI giả.
- M1 — mục 4: chuẩn hoá phiên bản, 5 giây.
- M2 — mục 6.3: `excludeResetCreditDetails`, dùng backend Codex đang sống nếu có.
- M3 — mục 8.4: Picker `signed_out` có nút Đăng nhập.
- M4 — mục 8.3: nhãn kiểu tài khoản chung khi không có `planType`.
- M5 — mục 3.1 quy tắc 2, 11: ghi nguyên tử, bỏ qua lỗi ghi.
- M6 — mục 5.1: `window == 0` xám, `saturating_sub`, `used == 0` là 0%.
- M7 — mục 14: tách `Settings`, `ContextRing`, `QuotaRing`, `QuotaBanner`, `ResizeHandle` và `lib/quota.ts`.
- Câu hỏi chủ dự án 4–9 của reviewer — mục 16 mục 4–9, đã chốt.
