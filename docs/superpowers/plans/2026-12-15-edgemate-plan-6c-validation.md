# Edgemate 6C — Tự động hóa và kiểm thử đa nền tảng Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Đưa các ca thoái lui và tải lặp vào bộ kiểm tra có bằng chứng cho từng runtime.

**Architecture:** Mở rộng harness WebKitGTK hiện có với fixture dùng một lần. Mỗi thao tác chỉ được đếm sau khi kiểm tra hậu điều kiện. Tách lượt smoke, stress, phục hồi kết hợp và xác minh cửa sổ native.

**Tech Stack:** JavaScript, Python 3, GTK 3, WebKit2 4.1, Xvfb, AT-SPI, GitHub Actions.

**Spec:** [`docs/superpowers/specs/2026-12-15-edgemate-plan-6-design.md`](../specs/2026-12-15-edgemate-plan-6-design.md) · Đọc §1–2 và §6 trước khi bắt đầu.

## Global Constraints

- Giữ Tauri 2, Svelte 5, Rust stable ≥ 1.88, giao diện hiện tại, agent và giao thức CLI. Không thêm runtime dependency.
- Giữ MAX_LIVE = 4, MAX_IMAGES = 10, MAX_BYTES = 5 * 1024 * 1024, dock 320 px đến 50% màn hình chính, mặc định 420 px.
- Không tắt trợ năng, đổi driver hay biến môi trường toàn máy. Không ghi nội dung chat, ảnh, thư mục, token hoặc ID hội thoại vào log.
- Chỉ dùng fixture, tài khoản giả, SQLite tạm và clipboard Xvfb. Không dùng live_cli, CLI thật, login/logout hoặc dữ liệu cá nhân.
- Trước mỗi lượt test kiểm tra free -m (available ≥ 6144 MiB), uptime (load 1 phút < nproc) và không có Jest/Vitest khác. Nếu thiếu tài nguyên thì chờ. Chạy tuần tự qua npm scripts, Vitest --maxWorkers=50%, Rust một luồng cho bài mới.
- Chỉ chạy nhóm liên quan. Không push, merge, tag hay phát hành. Không kết luận QA máy thật từ kết quả CI hoặc Xvfb.

## Review Focus

1. Đang streaming mà chọn model hoặc dữ liệu folder cũ trả về trễ thì không đổi chat hoặc gửi thêm (T1).
2. Xóa kết quả đang lọc và hủy hộp thoại không làm mất bản nháp khác (T1).
3. Bộ đếm đạt chỉ tiêu nhưng thiếu lần render cuối hoặc renderer chết giữa lượt phải FAIL (T2).
4. Renderer mới nhận snapshot khi còn lượt đang chạy và ảnh tải chậm không được nhân đôi tin nhắn (T3).
5. Bài thử IPC giả hoặc thiếu thiết bị hỗ trợ không được ghi PASS cho hotkey, GPU hoặc QA native (T4).

---

## File map

- `scripts/webkit-smoke.js` sở hữu mock và helper dùng chung. `scripts/webkit-focus.js` chạy ca đơn. `scripts/webkit-smoke.py` giữ giới hạn thời gian, cảm biến AT-SPI và đối chứng frame.
- `scripts/webkit-stress.js` kiểm đếm. `scripts/webkit-recovery.js` kiểm tra sau khi tiến trình web được tạo lại. `scripts/test-plans.sh` giữ khóa, preflight và báo cáo.
- `scripts/check-workflows.py`, `.github/workflows/ci.yml`, `docs/test-plans.vi.md`, `docs/hardware-test-checklist.md` quản lý kiểm thử theo OS.
- T1–2, T4 dùng được với workspace §1. T3 là cổng tích hợp với 6B T1–4. Khi chưa có 6B, báo NOT RUN cho riêng cổng này, giữ bài renderer hiện tại. Các lệnh WebKit dùng `npm run build` mới nhất, trừ khi ghi rõ EDGE_VITE=1.

Mỗi bước chạy lại bao gồm kiểm tra tài nguyên theo §2. Mốc commit dùng đúng file và hunk của task sau khi kiểm tra `git diff --cached`.

### Task 1: C1 · Audit sau câu trả lời và khi đang streaming

**Files:**
- Modify: `scripts/webkit-smoke.js`, `scripts/webkit-smoke.py`, `scripts/webkit-focus.js`, `scripts/test-plans.sh`, `docs/test-plans.vi.md`
- Test: `scripts/webkit-focus.js`

**Interfaces:**
- Consumes: `window.auditFocus({ q, all, until, click, emit })`, `press(name, control, check)`, `key(name)` và các command giả hiện có.
- Produces: `EDGE_CASE=actions` và `EDGE_CASE=stream`. Mock đếm `calls(cmd: string): number`, chỉ lưu số lần. Helper `deferReply(): () => void` giữ turn_end đến khi gọi hàm trả về.

- [ ] **Step 1:** Viết test hồi quy sau trong file Test. Dùng fixture hiện có khi được nêu.

```js
async function assertStreaming(q, calls) {
  if (!q(".model-chip").disabled) throw Error("picker enabled mid-turn")
  if (q(".picker") || calls("switch_agent") !== 0 || calls("send_prompt") !== 1) throw Error("extra switch or send")
}
function assertFiltered(q, calls) {
  if (calls("delete_conversation") !== 1 || calls("delete_all_conversations")) throw Error("wrong deletion")
  if (q(".hist .row") || q("textarea").value !== "nháp B") throw Error("filter or draft changed")
}
```

- [ ] **Step 2:** Chạy `EDGE_CASE=stream npm run test:focus`. Dự kiến FAIL vì case chưa có trong allowlist. Sau khi mở case phải thấy assertStreaming chạy trước khi release turn_end.

- [ ] **Step 3:** Trong webkit-smoke.py cho phép actions và stream. Trong webkit-smoke.js đếm invoke, trả calls và deferReply vào auditFocus. Dùng IPC giả cho search, delete, pick_folder, import_drop, save_attachment, refresh và hotkey. Mọi lệnh chưa mock trong scenario mới phải báo tên command và FAIL, không chạm tài khoản thật.

- [ ] **Step 4:** Trong webkit-focus.js giữ turn_end, nhận ít nhất hai text_delta. Bấm chip bị khóa và phím đổi model, kiểm tra assertStreaming, đóng/mở Context, thả turn_end rồi chọn model và effort. Với folder tạo chat trống, thử chọn rồi hủy, giữ promise lần ba, đổi chat trước khi resolve và kiểm tra `if (q(".folder-chip").title.includes("/stale")) throw Error("stale folder")`.

- [ ] **Step 5:** Tạo actions sau phản hồi giả. Gõ nháp B, mở lịch sử tìm A, hủy xác nhận xóa rồi xóa A. Kiểm tra assertFiltered trước khi chuyển tab. Tạo fixture có code block, chọn văn bản, bấm Copy, paste chữ và mô phỏng files-dropping. Kiểm tra text sau paste và số token ảnh. Dùng navigator.clipboard giả với bộ nhớ nội bộ, phục hồi sau test.

- [ ] **Step 6:** Chạy `EDGE_CASE=actions npm run test:focus` sau build, đòi AUDIT pass cho từng thao tác và WEBKIT PASS. Thêm actions, stream, menu, quota, dismiss, tab và new vào nhóm tuần tự trong test-plans.sh. Giữ các ca preview, menu, quota, history, Settings 3 tab, resize, context và test pixel. Ghi phạm vi trong docs/test-plans.vi.md.

- [ ] **Step 7:** Chạy lại `EDGE_CASE=stream npm run test:focus`. Dự kiến PASS, không có send hoặc switch ngoài dự kiến.

- [ ] **Step 8:** Stage theo §2 và tạo commit bằng `git commit -m "test: exercise streaming and post-reply dock interactions"`.

### Task 2: C2 · Stress có kiểm tra từng thao tác

**Files:**
- Create: `scripts/webkit-stress.js`
- Modify: `package.json`, `scripts/test-plans.sh`, `scripts/webkit-smoke.py`, `scripts/webkit-smoke.js`, `scripts/webkit-focus.js`, `docs/test-plans.vi.md`
- Test: `scripts/webkit-stress.test.mjs`

**Interfaces:**
- Consumes: T1 helper click, until, emit, calls. Dùng lại lựa chọn model trong smoke, preview ba đường đóng trong focus và checkGlass trên build/dev.
- Produces: `verifyCounts(actual: Record<string,number>): void`, `auditStress(ctx): Promise<void>` trong webkit-stress.js. Báo `STRESS` với `{switches,popups,previews,visibility}`. Script test:stress dùng EDGE_STRESS=1, test:counts dùng node --test scripts/webkit-stress.test.mjs.

- [ ] **Step 1:** Viết test hồi quy sau trong file Test. Dùng fixture hiện có khi được nêu.

```js
import test from "node:test"
import assert from "node:assert/strict"
import { verifyCounts } from "./webkit-stress.js"
test("all expected visible completions are required", () => {
  const expected = {switches:100,popups:100,previews:50,visibility:100}
  assert.doesNotThrow(() => verifyCounts(expected))
  for (const k of Object.keys(expected)) {
    assert.throws(() => verifyCounts({...expected,[k]:expected[k]-1}))
  }
  assert.throws(() => verifyCounts({...expected,visibility:NaN}))
})
```

- [ ] **Step 2:** Chạy `npm run test:counts`. Dự kiến FAIL vì chưa có module. Khai báo hai package script trước lượt đỏ.

- [ ] **Step 3:** Viết verifyCounts với số nguyên đúng bằng từng đích. Dùng ES module cho Node, inject vào webkit-smoke.py dưới dạng classic script bằng cách loại đúng tiền tố export của hai hàm khi đọc file nội bộ. Không nhúng dữ liệu người dùng vào script. Đăng ký auditStress trong nhánh EDGE_STRESS.

- [ ] **Step 4:** Tách helper một chu kỳ khỏi smoke và focus để dùng lại. `switchOnce(i): Promise<void>` đợi agent, model và effort thực sự đổi. `popupOnce(i)` luân phiên Context, Quota, History và picker, xác nhận đã đóng. `previewOnce(i)` kiểm tra naturalWidth, Esc/✕/ngoài, draft. `visibilityOnce(i)` kiểm tra away rồi hiện, focus, frame và nhập thử. Mỗi nhóm có fixture riêng reset để tránh đếm lẫn. Chỉ tăng sau khi hậu điều kiện đạt. Trong `visibilityOnce` đợi hai frame rồi kiểm tra `if (q(".dock.away") || document.activeElement !== q("textarea")) throw Error("hidden or unfocused")`. Python bắt web-process-terminated phải luôn fail stress, kể cả sau lượt 100 trước khi chốt kết quả.

- [ ] **Step 5:** Đặt timeout tổng stress 900 giây, giữ 45 giây cho smoke. Renderer chết, lỗi JS hoặc timeout phải trả mã lỗi kèm bước và chỉ số. Đo RSS cây tiến trình mỗi 10 lượt, sau khởi động và lúc kết thúc, chỉ ghi số liệu. Ghi nhận bất thường để điều tra. Không coi màu một pixel là bằng chứng cửa sổ native không đen.

- [ ] **Step 6:** Thêm chế độ stress riêng vào test-plans.sh, chạy build, test:counts và test:stress qua step. Chạy `npm run test:plans -- stress`, đòi STRESS 100/100/50/100 và WEBKIT PASS. Ghi riêng số chu kỳ IPC giả. Khi có 6B T5 chạy `npm run test:long` và ghi báo cáo riêng.

- [ ] **Step 7:** Chạy lại `npm run test:counts`. Dự kiến PASS, thiếu một lần hoàn tất bị từ chối.

- [ ] **Step 8:** Stage theo §2 và tạo commit bằng `git commit -m "test: verify completed interaction cycles and renderer health"`.

### Task 3: C1, C2 · Khôi phục xuyên tiến trình

**Files:**
- Create: `scripts/webkit-recovery.js`
- Modify: `scripts/webkit-smoke.py`, `scripts/webkit-smoke.js`, `scripts/test-plans.sh`, `package.json`, `docs/test-plans.vi.md`
- Test: `scripts/webkit-recovery.js`

**Interfaces:**
- Consumes: 6B `beginRecovery`, `saveRecovery`, thông báo recovery_ready, `npm run test:renderer`, mock `load_conversation` và ảnh PNG thử.
- Produces: `window.auditRecovery(ctx): Promise<void>` và `npm run test:restore` chạy EDGE_RESTORE=1 npm run test:webkit. Python giữ snapshot fixture qua hai renderer. Không dùng localStorage.

- [ ] **Step 1:** Viết test hồi quy sau trong file Test. Dùng fixture hiện có khi được nêu.

```js
function verifyRestored(q, counts) {
  if (q(".ctitle").textContent !== "Hội thoại A" || !q("textarea").value.includes("nháp A")) throw Error("wrong draft")
  if (q(".att img")?.naturalWidth !== 128 || q(".lb,.hist,.picker")) throw Error("image or overlay")
  if (counts.send !== 0 || counts.cancel !== 0 || counts.ready !== 1) throw Error("replayed request")
  if (document.querySelectorAll(".ai").length !== 1) throw Error("duplicate reply")
}
```

- [ ] **Step 2:** Chạy `npm run test:restore`. Dự kiến FAIL vì chưa có bridge giữ snapshot qua hai renderer. Khai báo package script và nhánh EDGE_RESTORE trước, yêu cầu tín hiệu RESTORE PASS riêng.

- [ ] **Step 3:** Trong webkit-smoke.py chỉ cho phép luồng test với Xvfb. Giữ snapshot giả và số lần send/cancel/ready trong Python qua message handler giới hạn fixture. Dùng test scripts ở document start cho cả lần reload. Không gửi text qua title, log hoặc network.

- [ ] **Step 4:** Trong webkit-recovery.js mở A có 1 lượt đang chạy, nhập nháp, thêm ảnh, đợi save_recovery được xác nhận. Python chỉ terminate WebView thử một lần khi nhận ready-to-crash. Kiểm tra đúng một lần chấm dứt chủ động rồi reload, giữ FAIL cho mọi crash khác. Đợi ảnh về trễ, phát turn_end, gọi verifyRestored và báo RESTORE PASS.

- [ ] **Step 5:** Thêm bước restore vào runner ui sau test:renderer khi tích hợp 6B. Chạy `npm run test:renderer` để kiểm chứng watch_renderer thực và đối chiếu với test:restore dùng Rust giả. Thêm ca end-to-end trên bản QA với recorder tạm vào docs/test-plans.vi.md, tách kết quả ba tầng.

- [ ] **Step 6:** Chạy lại `npm run test:restore`. Dự kiến PASS, chỉ một lần phục hồi và không phát lại request.

- [ ] **Step 7:** Stage theo §2 và tạo commit bằng `git commit -m "test: verify draft recovery after WebKit process loss"`.

### Task 4: C3 · CI và ma trận thiết bị

**Files:**
- Modify: `.github/workflows/ci.yml`, `scripts/check-workflows.py`, `package.json`, `docs/hardware-test-checklist.md`, `docs/test-plans.vi.md`
- Test: `scripts/check-workflows.py`

**Interfaces:**
- Consumes: Matrix hiện có `ubuntu-22.04`, `windows-latest`, `macos-latest`, check_ci và test:resize, test:focus.
- Produces: `npm run test:workflows` gọi python3 scripts/check-workflows.py. Ma trận bằng chứng gồm OS, runtime, phiên bản, trợ năng, build, thao tác, kết quả, log đã lọc.

- [ ] **Step 1:** Viết test hồi quy sau trong file Test. Dùng fixture hiện có khi được nêu.

```python
# Trong check_ci sau khi tạo joined
assert "npm run test -- --maxWorkers=50%" in joined
assert "npx vitest run" not in joined
assert "npm run test:webkit" in joined
assert "EDGE_CASE=preview" in joined
assert "live_cli" in joined and "--test live_cli" not in joined
qa = (ROOT / "docs/hardware-test-checklist.md").read_text(encoding="utf-8")
for runtime in ["WebKitGTK", "WebView2", "WKWebView"]:
    assert any(runtime in line and "NOT RUN" in line for line in qa.splitlines())
assert "SIMULATED PASS" in qa
```

- [ ] **Step 2:** Chạy `npm run test:workflows`. Dự kiến FAIL vì workflow cũ gọi Vitest trực tiếp. Khai báo script và thay yêu cầu chuỗi cũ trong validator trước.

- [ ] **Step 3:** Trong ci.yml chuyển test frontend sang package script có giới hạn. Giữ matrix và pin SHA, không đổi quyền hay phát hành. Trên Linux cài các dependency Xvfb/Python theo docs/test-plans.vi.md, build frontend rồi gọi test:webkit và EDGE_CASE=preview npm run test:focus tuần tự. Không dùng fixture Linux cho hai OS kia.

- [ ] **Step 4:** Trong docs/hardware-test-checklist.md tạo hàng cho Linux X11 + AT-SPI, Windows WebView2 + Narrator, macOS WKWebView + VoiceOver. Đòi cả nhập Telex, Tab ngược, preview, modal, hộp folder hủy, xóa giả, streaming và 100 chu kỳ phím tắt native. Mỗi chu kỳ phải thấy nội dung, nhập được, đúng draft. Kèm quy trình test:resize trên Xvfb và phép đo thật trên từng OS.

- [ ] **Step 5:** Bổ sung quy tắc trong docs/test-plans.vi.md. Thiếu thiết bị, phiên bản, hotkey thật hoặc kết quả thật là NOT RUN. Mô phỏng chỉ ghi SIMULATED PASS. Kiểm tra ba dòng runtime có trạng thái mặc định NOT RUN trong checklist mẫu. Ghi kết quả từng lượt trong bản sao, không đổi trạng thái mẫu.

- [ ] **Step 6:** Chạy `npm run test:resize` theo tiền điều kiện trong docs/test-plans.vi.md và `npm run test:plans -- ui` tuần tự. Đòi PASS các bước có sẵn, ghi riêng phần chưa tích hợp. Không kích hoạt remote CI ở bước này.

- [ ] **Step 7:** Chạy lại `npm run test:workflows`. Dự kiến PASS, workflow, giới hạn worker và yêu cầu bằng chứng đồng nhất.

- [ ] **Step 8:** Stage theo §2 và tạo commit bằng `git commit -m "ci: distinguish native webview QA from simulated coverage"`.
