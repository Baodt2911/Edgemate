# Edgemate 6B — Phục hồi renderer và chẩn đoán Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Khôi phục phiên làm việc sau lỗi renderer, tách riêng sự cố đồ họa và đo chi phí của hội thoại dài.

**Architecture:** Rust giữ bản chụp mới nhất trong RAM với mã thế hệ và thứ tự ghi. Trang nạp lịch sử từ recorder, chỉ gắn lại dữ liệu soạn thảo. Linux dùng watch_renderer hiện có, benchmark và chẩn đoán chạy riêng.

**Tech Stack:** Tauri 2, Rust 1.88+, serde, Svelte 5, Vitest, WebKitGTK, Xvfb.

**Spec:** [`docs/superpowers/specs/2026-12-15-edgemate-plan-6-design.md`](../specs/2026-12-15-edgemate-plan-6-design.md) · Đọc §1–2 và §6 trước khi bắt đầu.

## Global Constraints

- Giữ Tauri 2, Svelte 5, Rust stable ≥ 1.88, giao diện hiện tại, agent và giao thức CLI. Không thêm runtime dependency.
- Giữ MAX_LIVE = 4, MAX_IMAGES = 10, MAX_BYTES = 5 * 1024 * 1024, dock 320 px đến 50% màn hình chính, mặc định 420 px.
- Không tắt trợ năng, đổi driver hay biến môi trường toàn máy. Không ghi nội dung chat, ảnh, thư mục, token hoặc ID hội thoại vào log.
- Chỉ dùng fixture, tài khoản giả, SQLite tạm và clipboard Xvfb. Không dùng live_cli, CLI thật, login/logout hoặc dữ liệu cá nhân.
- Trước mỗi lượt test kiểm tra free -m (available ≥ 6144 MiB), uptime (load 1 phút < nproc) và không có Jest/Vitest khác. Nếu thiếu tài nguyên thì chờ. Chạy tuần tự qua npm scripts, Vitest --maxWorkers=50%, Rust một luồng cho bài mới.
- Chỉ chạy nhóm liên quan. Không push, merge, tag hay phát hành. Không kết luận QA máy thật từ kết quả CI hoặc Xvfb.

## Review Focus

1. Gói tin từ trang cũ hoặc bản chụp trước khi xóa đến muộn phải bị từ chối (T1).
2. Ảnh thứ nhất thiếu và ảnh thứ hai đang đọc không được đổi số của ảnh còn lại sai nội dung (T2).
3. Renderer chết khi send chưa xác nhận không gửi lại prompt và không dừng lượt mới (T3).
4. Crash khi dock ẩn hoặc lặp ở 9,999 giây không được tạo vòng lặp reload (T4).
5. Chat dài có code, liên kết và ảnh đang tải phải giữ vùng đọc, không nhân đôi Copy hoặc chèn HTML nguy hiểm (T5).

---

## File map

- `src-tauri/src/recovery.rs` bảo vệ vòng đời snapshot. `lib.rs` đăng ký IPC và state. `commands.rs` ràng buộc xóa và gửi. `src/lib/recovery.ts` đóng gói Draft, `src/lib/api.ts` vận chuyển.
- Dock và Composer xuất trạng thái trang, nạp lại theo thứ tự. Giữ nguyên `createDrafts`, `mergeDraft`, `whenSubscribed`, `openConv`, `follow` và `createTurnTracker` nếu không cần mở rộng.
- `src-tauri/src/dock/linux.rs` sở hữu reload. `scripts/renderer-report.py` tóm tắt dấu vết. `scripts/webkit-long.js` đo hành vi chat dài. Runner được mô tả trong từng task.
- T1 thêm vào package.json trước lần chạy đỏ để gọi đúng bộ test. `test:recovery` chạy `cargo test --locked --manifest-path src-tauri/Cargo.toml -j 1 --lib recovery:: -- --test-threads=1`. `build:recovery` chạy `cargo build --locked --manifest-path src-tauri/Cargo.toml -j 1`.

Mỗi bước chạy lại bao gồm kiểm tra tài nguyên theo §2. Mốc commit dùng đúng file và hunk của task sau khi kiểm tra `git diff --cached`.

### Task 1: B2 · Snapshot có phiên bản trong Rust

**Files:**
- Create: `src-tauri/src/recovery.rs`
- Modify: `src-tauri/src/lib.rs`, `src-tauri/src/commands.rs`, `package.json`, `scripts/test-plans.sh`
- Test: `src-tauri/src/recovery.rs`

**Interfaces:**
- Consumes: `commands::valid_id(&str) -> bool`, `attachments::owned_file(&Path, &Path) -> Option<PathBuf>`, vòng đời AppHandle và xóa hội thoại.
- Produces: `Recovery::default()`, `begin(&mut self) -> Lease`, `put(&mut self, epoch: u32, seq: u32, snapshot: Snapshot) -> bool`, `forget(&mut self, id: &str)`. `Lease { epoch: u32, snapshot: Option<Snapshot> }`. Lệnh `begin_recovery()` trả Lease, `save_recovery(epoch, seq, snapshot)` trả bool.
- Contract dữ liệu dùng cùng tên khóa Rust/TS. `Snapshot = { active: string, saved: boolean, drafts: [string, StoredDraft][], unsent: string[], selection: [number,number], pending: boolean }`. `StoredDraft = { text: string, atts: {id:string,path:string}[], ctx?: Draft["ctx"], incomplete: boolean }`. Rust dùng String, bool, Vec, Option và u32 cho offsets, enum agent sẵn có. active rỗng chỉ dành cho trạng thái đã xóa, trả null nếu không còn draft.

- [ ] **Step 1:** Viết test hồi quy sau trong file Test. Dùng fixture hiện có khi được nêu.

```rust
#[test]
fn rejects_stale_writers_and_deleted_chats() {
    let mut state = Recovery::default();
    let first = state.begin().epoch;
    let snap = Snapshot { active: "c-old".into(), ..Snapshot::default() };
    assert!(state.put(first, 2, snap.clone()));
    assert!(!state.put(first, 1, snap.clone()));
    let next = state.begin();
    assert_eq!(next.snapshot.unwrap().active, "c-old");
    assert!(!state.put(first, 3, snap.clone()));
    state.forget("c-old");
    assert!(!state.put(next.epoch, 4, snap));
    assert!(state.begin().snapshot.is_none());
}
```

- [ ] **Step 2:** Chạy `npm run test:recovery`. Dự kiến FAIL vì chưa có Recovery. Khai báo module, script và đặt test trong module trước khi chạy để tránh 0 test.

- [ ] **Step 3:** Tạo kiểu serde Snapshot theo hợp đồng dữ liệu trong Interfaces T1. Dùng `Mutex<Recovery>` do app quản lý. begin tăng epoch, reset seq, trả bản sao và giữ nguyên snapshot đến khi ghi mới. Chỉ nhận đúng epoch và seq tăng. Dữ liệu sai bị từ chối nguyên khối, không panic.

- [ ] **Step 4:** Đăng ký hai command chỉ cho cửa sổ dock. Kiểm tra ID và giới hạn ảnh từng draft, không nhận url hay base64. Kiểm tra quyền sở hữu đường dẫn tại thời điểm đọc lại, không dùng snapshot làm cấp quyền đọc file, chọn folder hay chạy agent.

- [ ] **Step 5:** Trong commands.rs khi xóa thành công gọi forget trước phát sự kiện. Loại id khỏi mọi slot, vô hiệu epoch, giữ draft khác. Với "*" xóa hết. Trang xin lại lease sau sự kiện xóa. State tự hủy khi thoát. Thêm module recovery:: vào runner Rust.

- [ ] **Step 6:** Chạy lại `npm run test:recovery`. Dự kiến PASS, test đã thực sự chạy và từ chối bản ghi sai thứ tự và epoch hết hiệu lực.

- [ ] **Step 7:** Chạy `npm run build:recovery`. Dự kiến build --locked thành công.

- [ ] **Step 8:** Stage theo §2 và tạo commit bằng `git commit -m "recovery: keep revisioned dock snapshots in process memory"`.

### Task 2: B2 · Đóng gói và nạp lại ảnh

**Files:**
- Create: `src/lib/recovery.ts`
- Modify: `src/lib/api.ts`, `src/lib/i18n.ts`, `scripts/test-plans.sh`
- Test: `src/lib/recovery.test.ts`

**Interfaces:**
- Consumes: Contract T1, `Draft`, `Att`, `reserve`, `fill`, `syncTokens`, `token`, `api.imageData(path, max?)`.
- Produces: `packDraft(d: Draft): StoredDraft`, `restoreDraft(d: StoredDraft, read: (path: string) => Promise<string>): Promise<{draft: Draft, incomplete: boolean}>`. `beginRecovery(): Promise<Lease>`, `saveRecovery(epoch: number, seq: number, snapshot: Snapshot): Promise<boolean>`.

- [ ] **Step 1:** Viết test hồi quy sau trong file Test. Dùng fixture hiện có khi được nêu.

```ts
it("restores only complete owned attachments in token order", async () => {
  const text = token(1) + " " + token(2)
  const held = reserve(text, text.length, 19)
  const packed = packDraft({text: held.text, held:[[19,1]], atts:[
    {id:"a",path:"gone",url:"data:private"}, {id:"b",path:"ok",url:"data:ok"}]})
  expect(JSON.stringify(packed)).not.toContain("data:")
  const r = await restoreDraft(packed, async p => {
    if (p === "gone") throw Error("missing")
    return "data:ok"
  })
  expect(r.incomplete).toBe(true)
  expect(r.draft.atts.map(a => a.id)).toEqual(["b"])
  expect(hasPlaces(r.draft.text)).toBe(false)
  expect(r.draft.text).toContain(token(1))
  expect(r.draft.text).not.toContain(token(2))
})
```

- [ ] **Step 2:** Chạy `npm run test -- --maxWorkers=50% src/lib/recovery.test.ts src/lib/attachments.test.ts src/lib/conversations.test.ts`. Dự kiến FAIL vì thiếu packDraft và restoreDraft.

- [ ] **Step 3:** Trong recovery.ts bỏ từng place tạm bằng fill với mảng rỗng, chỉ giữ id và path. Khi nạp dùng imageData đã kiểm tra file, xóa ảnh thiếu từ chỉ số lớn xuống nhỏ bằng `removeImage(text, atts, id)`, đồng bộ token. Không tải ảnh của chat ẩn cho đến khi chọn chat đó.

- [ ] **Step 4:** Thêm type T1 và wrapper IPC trong api.ts. Thêm `recoveryIncomplete` trong i18n.ts với “Một số ảnh chưa được khôi phục. Hãy đính kèm lại.” và “Some images could not be restored. Attach them again.”. Đăng ký recovery trong nhóm UI.

- [ ] **Step 5:** Chạy lại `npm run test -- --maxWorkers=50% src/lib/recovery.test.ts src/lib/attachments.test.ts src/lib/conversations.test.ts`. Dự kiến PASS, không có URL trong snapshot và token trỏ đúng ảnh.

- [ ] **Step 6:** Chạy `npm run check`. Dự kiến 0 errors, 0 warnings.

- [ ] **Step 7:** Stage theo §2 và tạo commit bằng `git commit -m "recovery: rebuild attachment drafts without persisting image data"`.

### Task 3: B1, B2 · Khôi phục khi mount và xử lý lượt đang gửi

**Files:**
- Modify: `src/components/Dock.svelte`, `src/components/Composer.svelte`, `src/lib/recovery.ts`, `src/lib/i18n.ts`, `src/components/Dock.picker.test.ts`, `src/components/Dock.settings.test.ts`, `src/components/Dock.quota.test.ts`
- Test: `src/components/Dock.history.test.ts`

**Interfaces:**
- Consumes: T1–2, `whenSubscribed`, `openConv`, `keepDraft`, `composer.draft()`, `api.loadConversation`, `api.openConversation`, `api.cancelPrompt`.
- Produces: `createCheckpointer(write: (seq: number, s: Snapshot) => Promise<boolean>): {push(s: Snapshot): void, flush(): Promise<void>, dispose(): void}`. Dock nội bộ `restoreSession(lease: Lease): Promise<void>`. Composer `selection(): [number,number]`, `restoreSelection(pair: [number,number]): void`.

- [ ] **Step 1:** Viết test hồi quy sau trong file Test. Dùng fixture hiện có khi được nêu.

```ts
it("reopens a running turn without replaying an unacknowledged send", async () => {
  fake.oldRunning = true
  fake.lease = {epoch:2,snapshot:{active:"c-old",saved:true,pending:true,unsent:[],
    selection:[1,3],drafts:[["c-old",{text:"draft",atts:[],incomplete:false}]]}}
  await launch()
  await settle()
  expect(fake.sendPrompt).not.toHaveBeenCalled()
  expect(fake.cancelPrompt).not.toHaveBeenCalled()
  expect(fake.openConversation).toHaveBeenLastCalledWith("c-old")
  expect(box().value).toBe("draft")
  expect([box().selectionStart,box().selectionEnd]).toEqual([1,3])
  expect(document.querySelector(".lb,.picker,.hist")).toBeNull()
  document.querySelector<HTMLButtonElement>(".send")!.click()
  expect(fake.cancelPrompt).toHaveBeenLastCalledWith("c-old",41)
})
```

- [ ] **Step 2:** Chạy `npm run test -- --maxWorkers=50% src/components/Dock.history.test.ts src/components/Dock.settings.test.ts src/components/Dock.picker.test.ts src/components/Dock.quota.test.ts`. Dự kiến FAIL vì hiện tại mount chỉ mở chat mới. Trong fake thêm lease kiểu Lease, mặc định `{epoch:1,snapshot:null}` mỗi test, mock beginRecovery, saveRecovery và spy cancelPrompt.

- [ ] **Step 3:** Trong Composer thêm hai phương thức selection và callback `onDraftChange(): void` khi text, atts, held hay selection đổi. Dùng createCheckpointer trong recovery.ts, gom thay đổi cùng microtask, mỗi ghi mang seq tăng, bỏ callback của epoch đã dispose. Không gửi lại snapshot nhận từ IPC trong quá trình hydrate.

- [ ] **Step 4:** Trong Dock ghép draft đang sửa với `drafts.entries()` theo ID, giữ ngữ cảnh unsent, slot hiện tại và thứ tự hàng đợi. Đẩy khi đổi chat, đổi folder, xóa, thay ảnh, submit, nhận ACK hoặc từ chối và trước khi ẩn. Khi send pending không coi phần đã submit là nội dung mới để gửi. Dùng `mergeDraft` nếu Rust từ chối khi trang còn sống. Với send chưa rõ trạng thái, dùng khóa `recoveryPending` với “Hãy kiểm tra lịch sử trước khi gửi lại.” và “Check history before sending again.”

- [ ] **Step 5:** Thay lời gọi `api.openConversation(null)` vô điều kiện bằng restoreSession sau cấu hình và đăng ký listener, trước ready. Với saved hoặc pending tra recorder theo ID, dùng openConv và follow đúng turn. Nếu thiếu chat đã lưu, trở về chat mới. Với chat chưa gửi khôi phục ctx mà không cấp lại quyền folder. Không replay hoặc hủy request. Báo trạng thái send chưa rõ bằng vi/en và yêu cầu kiểm tra lịch sử trước khi tự gửi lại.

- [ ] **Step 6:** Kẹp selection theo độ dài text sau render. Nếu người dùng gõ hoặc điều hướng trước khi đọc xong, bỏ kết quả trễ theo openSeq, không ghi đè. Xóa snapshot cũ khi nhận sự kiện delete, xin lại epoch. Đăng ký mock rỗng ở ba bộ Dock còn lại.

- [ ] **Step 7:** Chạy lại `npm run test -- --maxWorkers=50% src/components/Dock.history.test.ts src/components/Dock.settings.test.ts src/components/Dock.picker.test.ts src/components/Dock.quota.test.ts`. Dự kiến PASS, config mặc định vẫn thắng khi không có snapshot, Stop vẫn nhắm đúng lượt.

- [ ] **Step 8:** Chạy `npm run check`. Dự kiến 0 errors, 0 warnings.

- [ ] **Step 9:** Stage theo §2 và tạo commit bằng `git commit -m "recovery: restore active chat and drafts before enabling send"`.

### Task 4: B1, B3 · Chặn vòng lặp và phân loại sự cố

**Files:**
- Modify: `src-tauri/src/dock/linux.rs`, `src-tauri/src/recovery.rs`, `src-tauri/src/lib.rs`, `src/lib/api.ts`, `src/components/Dock.svelte`, `src/components/Dock.history.test.ts`, `src/components/Dock.settings.test.ts`, `src/components/Dock.picker.test.ts`, `src/components/Dock.quota.test.ts`, `scripts/webkit-smoke.js`, `package.json`, `docs/test-plans.vi.md`
- Create: `scripts/renderer-report.py`
- Test: `src-tauri/src/recovery.rs`, `scripts/renderer-report.test.py`

**Interfaces:**
- Consumes: `watch_renderer(&WebView)`, GTK map, web-process-terminated, `Instant`, test:renderer.
- Produces: `ReloadGate::terminated(&mut self, now_ms: u64, visible: bool) -> Action`, `mapped(&mut self) -> Action`, enum `Action::{Reload,Wait,None}`. Python `classify(signal: str, frames: list[str]) -> str`.

- [ ] **Step 1:** Viết test hồi quy sau trong file Test. Dùng fixture hiện có khi được nêu.

```rust
#[test]
fn hidden_and_repeated_crashes_wait_for_one_map() {
    let mut g = ReloadGate::default();
    assert_eq!(g.terminated(0, true), Action::Reload);
    assert_eq!(g.terminated(9999, true), Action::Wait);
    assert_eq!(g.mapped(), Action::Reload);
    assert_eq!(g.mapped(), Action::None);
    assert_eq!(g.terminated(19999, true), Action::Reload);
    assert_eq!(g.terminated(31000, false), Action::Wait);
    assert_eq!(g.mapped(), Action::Reload);
}
```

- [ ] **Step 2:** Chạy `npm run test:recovery`. Dự kiến FAIL vì thiếu ReloadGate.

- [ ] **Step 3:** Viết `test_classify` trong scripts/renderer-report.test.py với `assert classify("SIGSEGV", ["libnvidia-eglcore.so"]) == "egl-frame"`, `assert classify("SIGABRT", ["libwebkit2gtk"]) == "webkit-abort"` và `assert classify("SIGSEGV", []) == "unknown"`. Thêm script `test:report` chạy python3 scripts/renderer-report.test.py, import bằng importlib theo đường dẫn. Chạy `npm run test:report`, dự kiến thiếu module.

- [ ] **Step 4:** Tách gate sang recovery.rs, dùng chênh lệch giữa hai lần chết, cửa sổ < 10000 ms, map tiêu thụ pending một lần. Gắn vào linux.rs, chỉ log reason, elapsed_ms, visible và action. Sau restoreSession thành công báo `recovery_ready` qua command `recovery_ready(epoch: u32)` trong lib.rs và wrapper `recoveryReady(epoch: number): Promise<void>` trong api.ts. Chỉ log một lần cho epoch có snapshot, không log giá trị epoch. Mock wrapper trong bốn bộ Dock và webkit-smoke.js.

- [ ] **Step 5:** Trong renderer-report.py chỉ nhận tín hiệu và tên module đã lọc từ stdin, không đọc core hoặc upload. Không gán nguyên nhân driver chỉ từ một frame. Chạy `npm run test:report` và `npm run test:renderer` tuần tự, mong đợi PASS và 1 test GTK đã chạy.

- [ ] **Step 6:** Ghi quy trình A/B vào docs/test-plans.vi.md. Dùng cùng build và fixture QA, cùng máy NVIDIA, một lượt mặc định và một lượt riêng có WEBKIT_DISABLE_COMPOSITING_MODE=1, ghi driver, phiên bản WebKit, lượt, tín hiệu, số lần remap. Xvfb không đủ kết luận. Ghi NOT RUN khi thiếu môi trường.

- [ ] **Step 7:** Chạy lại `npm run test:recovery`. Dự kiến PASS, các mốc 9999 và 10000 đúng, remap không lặp.

- [ ] **Step 8:** Chạy `npm run build:recovery`. Dự kiến build --locked thành công.

- [ ] **Step 9:** Chạy `npm run check`, dự kiến 0 errors, 0 warnings.

- [ ] **Step 10:** Stage theo §2 và tạo commit bằng `git commit -m "recovery: bound reload attempts and classify renderer exits"`.

### Task 5: B4 · Hội thoại dài và chi phí render

**Files:**
- Create: `scripts/webkit-long.js`
- Modify: `scripts/webkit-smoke.py`, `scripts/webkit-smoke.js`, `package.json`, `docs/test-plans.vi.md`
- Test: `scripts/webkit-long.js`

**Interfaces:**
- Consumes: IPC mock và `q`, `all`, `until`, `click`, `emit` từ webkit-smoke.js. `renderMarkdown`, Message, createFrameBatcher và cache ảnh hiện tại.
- Produces: `window.auditLong({q,all,until,click,emit}): Promise<void>` được chọn bởi `EDGE_LONG=1`. Báo `LONG` kèm JSON `{messages,copyButtons,inputP95Ms,scrollP95Ms,rssKiB}`.

- [ ] **Step 1:** Viết test hồi quy sau trong file Test. Dùng fixture hiện có khi được nêu.

```js
async function verifyLongChat(q, all, readingTop) {
  if (Math.abs(q(".chat").scrollTop - readingTop) > 1) throw Error("reader jumped")
  if (all(".chat .msg").length !== 500) throw Error("message count")
  if (all(".md pre").length !== 250 || all(".md .copy").length !== 250) throw Error("copy duplication")
  if (q(".md script,.md img,.md [onclick]")) throw Error("unsafe Markdown")
  if (!q(".md table") || !q(".me .imgbtn")) throw Error("missing fixture")
  if (q("textarea").value !== "đang nhập") throw Error("lost input")
}
```

- [ ] **Step 2:** Chạy `npm run test:long`. Dự kiến FAIL vì chưa có fixture 500 tin. Thêm script test:long chạy EDGE_LONG=1 npm run test:webkit và gọi verifyLongChat trên trang trống trước khi chạy đỏ.

- [ ] **Step 3:** Mở một chat lưu giả với 250 cặp user/assistant, mỗi câu trả lời có bảng GFM, code fence và HTML độc hại dạng chuỗi. Cứ 25 cặp có 1 PNG giả. Đợi ảnh xong, nhập bằng sự kiện input, sau 3 lần đổi chat cuộn về giữa, lưu readingTop, cho ảnh cuối tải trễ với kích thước chừa sẵn rồi gọi verifyLongChat. Kiểm tra scrollTop khi đang đọc và lúc ở cuối.

- [ ] **Step 4:** Đo 30 lần gõ đến frame tiếp theo và 30 lần cuộn qua requestAnimationFrame. Python lấy tổng VmRSS của cây tiến trình fixture trước và sau mỗi lượt, không tính app người dùng. Ghi median của 3 lượt cùng build, timeout riêng 180 giây, chỉ log số.

- [ ] **Step 5:** Ghi baseline và phiên bản vào docs/test-plans.vi.md. Nếu phát hiện điểm nghẽn, ghi lại ca tối thiểu cùng số đo để mở task sửa đúng component trong vòng tiếp theo. Không thêm virtualization khi chưa có số đo. Chạy `npm run build` trước khi đo bản thay đổi.

- [ ] **Step 6:** Chạy lại `npm run test:long`. Dự kiến PASS, đủ 500 tin, không mất chữ hoặc nhân nút Copy và có số đo trước/sau.

- [ ] **Step 7:** Stage theo §2 và tạo commit bằng `git commit -m "perf: benchmark 500-message conversations and rendered code"`.
