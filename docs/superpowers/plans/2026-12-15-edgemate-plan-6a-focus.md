# Edgemate 6A — Focus và popup Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Giữ an toàn con trỏ và bản nháp khi dùng mọi control của dock sau phản hồi.

**Architecture:** Chính sách thuần quyết định khi giữ focus, dựa vào loại control và dấu hiệu ngữ nghĩa. Dock sở hữu listener và vòng đời chuyển lớp, các component giữ nghiệp vụ hiện có. Tách việc kiểm kê control khỏi xử lý sự kiện.

**Tech Stack:** Svelte 5, TypeScript, Vitest, jsdom, WebKitGTK, Xvfb, AT-SPI.

**Spec:** [`docs/superpowers/specs/2026-12-15-edgemate-plan-6-design.md`](../specs/2026-12-15-edgemate-plan-6-design.md) · Đọc §1–2 và §6 trước khi bắt đầu.

## Global Constraints

- Giữ Tauri 2, Svelte 5, Rust stable ≥ 1.88, giao diện hiện tại, agent và giao thức CLI. Không thêm runtime dependency.
- Giữ MAX_LIVE = 4, MAX_IMAGES = 10, MAX_BYTES = 5 * 1024 * 1024, dock 320 px đến 50% màn hình chính, mặc định 420 px.
- Không tắt trợ năng, đổi driver hay biến môi trường toàn máy. Không ghi nội dung chat, ảnh, thư mục, token hoặc ID hội thoại vào log.
- Chỉ dùng fixture, tài khoản giả, SQLite tạm và clipboard Xvfb. Không dùng live_cli, CLI thật, login/logout hoặc dữ liệu cá nhân.
- Trước mỗi lượt test kiểm tra free -m (available ≥ 6144 MiB), uptime (load 1 phút < nproc) và không có Jest/Vitest khác. Nếu thiếu tài nguyên thì chờ. Chạy tuần tự qua npm scripts, Vitest --maxWorkers=50%, Rust một luồng cho bài mới.
- Chỉ chạy nhóm liên quan. Không push, merge, tag hay phát hành. Không kết luận QA máy thật từ kết quả CI hoặc Xvfb.

## Review Focus

1. Nhấn chuột phải hoặc kéo vùng chọn trên code vẫn cho phép thao tác native (T1).
2. SVG con trong nút mới và nút Copy sinh sau render vẫn được nhận diện (T2).
3. Đang gõ Telex, Esc phục vụ IME và giữ lớp đang mở (T3).
4. Chuyển History sang Settings hoặc ẩn cửa sổ không kéo focus về editor ẩn (T3).
5. Đóng rồi mở lại cùng ảnh khi dữ liệu cũ về muộn không đổi ảnh hoặc caption (T4).

---

## File map

- `src/lib/focus.ts` chứa chính sách chuột. `src/lib/focusReturn.ts` xử lý chuyển lớp. Các test cùng tên kiểm tra chính sách.
- `src/components/Dock.svelte` là đầu nối với DOM, history, settings và native dialog. `escChain.ts` vẫn quyết định thứ tự đóng.
- Message, Composer, Picker, Suggest, History, Settings, HotkeyField, SwitchAgent, ContextRing, QuotaRing, QuotaBanner, SignIn, ResizeHandle và Lightbox là phạm vi kiểm kê control. Dùng fixture của bốn bộ Dock và audit WebKit hiện có.
- `docs/test-plans.vi.md` lưu bảng control, thao tác, chủ focus, Tab và Esc. `scripts/webkit-focus.js` kiểm bằng chuột thật trong Xvfb.

Mỗi bước chạy lại bao gồm kiểm tra tài nguyên theo §2. Mốc commit dùng đúng file và hunk của task sau khi kiểm tra `git diff --cached`.

### Task 1: A1 · Quyết định giữ con trỏ

**Files:**
- Create: `src/lib/focus.ts`
- Test: `src/lib/focus.test.ts`

**Interfaces:**
- Consumes: `MouseEvent`, `HTMLElement`, `window.getSelection()` trong dock.
- Produces: `shouldKeepFocus(event: MouseEvent, root: HTMLElement): boolean` và `clearCollapsedCaret(root: HTMLElement): void` trong `src/lib/focus.ts`.

- [ ] **Step 1:** Viết test hồi quy sau trong file Test. Dùng fixture hiện có khi được nêu.

```ts
it("respects selection and native actions", () => {
  const root = document.createElement("div")
  root.innerHTML = '<button><svg></svg></button><input><a href="/">link</a><pre>code</pre><div contenteditable></div>'
  document.body.append(root)
  const press = (sel: string, button = 0) => {
    let keep = false
    root.addEventListener("mousedown", e => { keep = shouldKeepFocus(e, root) }, {once:true})
    root.querySelector(sel)!.dispatchEvent(new MouseEvent("mousedown", {bubbles:true, button}))
    return keep
  }
  expect(press("svg")).toBe(true)
  expect(press("button", 2)).toBe(false)
  for (const sel of ["input","a","pre","[contenteditable]"]) expect(press(sel)).toBe(false)
  const selection = window.getSelection()!
  selection.selectAllChildren(root.querySelector("pre")!)
  clearCollapsedCaret(root)
  expect(selection.toString()).toBe("code")
  selection.removeAllRanges()
  root.remove()
})
```

- [ ] **Step 2:** Chạy `npm run test -- --maxWorkers=50% src/lib/focus.test.ts`. Dự kiến FAIL vì chưa có module focus.

- [ ] **Step 3:** Trong `src/lib/focus.ts`, xét mousedown trái có target trong root. Dùng closest trên phần tử hành động gần nhất. Mặc định giữ caret cho button, role button/menuitem/option và `[data-focus="keep"]`. Ưu tiên `[data-focus="native"]`, input, textarea, select, label, liên kết, contenteditable, vùng chọn văn bản và resize. Không suy diễn từ user-agent.

- [ ] **Step 4:** Chuyển phép kiểm tra selection đang co và thuộc root từ `clearDocumentCaret` sang `clearCollapsedCaret`. Giữ nguyên selection ngoài dock và vùng đang bôi đen.

- [ ] **Step 5:** Chạy lại `npm run test -- --maxWorkers=50% src/lib/focus.test.ts`. Dự kiến PASS, mọi ngoại lệ đều trả false và vùng chọn còn nguyên.

- [ ] **Step 6:** Chạy `npm run check`. Dự kiến 0 errors, 0 warnings.

- [ ] **Step 7:** Stage theo §2 và tạo commit bằng `git commit -m "focus: define dock mouse and selection policy"`.

### Task 2: A1, A3 · Thay danh sách selector và kiểm kê control

**Files:**
- Modify: `src/lib/focus.ts`, `src/components/Dock.svelte`, `src/components/Lightbox.svelte`, `src/components/HotkeyField.svelte`, `src/components/Picker.svelte`, `src/components/Suggest.svelte`, `src/components/History.svelte`, `src/components/Settings.svelte`, `docs/test-plans.vi.md`, `scripts/test-plans.sh`
- Test: `src/components/Dock.history.test.ts`, `src/components/Dock.settings.test.ts`

**Interfaces:**
- Consumes: T1 và fixture `launch()`, `openRow()`, `box()`, `settle()` trong Dock.history.
- Produces: `installFocusPolicy(root: HTMLElement): () => void` trong `src/lib/focus.ts` (sửa file T1). Quy ước `data-focus="keep" | "native"`.

- [ ] **Step 1:** Viết test hồi quy sau trong file Test. Dùng fixture hiện có khi được nêu.

```ts
it("handles late controls without a selector list", async () => {
  await launch()
  await openRow()
  const root = document.querySelector(".dock")!
  const btn = document.createElement("button")
  btn.innerHTML = "<svg></svg>"
  root.append(btn)
  for (const target of [btn.querySelector("svg")!, btn]) {
    expect(target.dispatchEvent(new MouseEvent("mousedown",{bubbles:true,cancelable:true}))).toBe(false)
  }
  btn.className = "copy"
  expect(btn.dispatchEvent(new MouseEvent("mousedown",{bubbles:true,cancelable:true}))).toBe(false)
  btn.dataset.focus = "native"
  expect(btn.dispatchEvent(new MouseEvent("mousedown",{bubbles:true,cancelable:true}))).toBe(true)
})
```

- [ ] **Step 2:** Chạy `npm run test -- --maxWorkers=50% src/components/Dock.history.test.ts src/components/Dock.settings.test.ts src/components/Dock.picker.test.ts src/components/Dock.quota.test.ts`. Dự kiến FAIL vì nút mới và Copy chưa được bảo vệ.

- [ ] **Step 3:** Điền bảng kiểm kê trong `docs/test-plans.vi.md` cho toàn bộ phạm vi File map, gồm cả nút Copy sinh động, chọn folder, đăng nhập, xác nhận xóa, slider, switch, ảnh và menu. Ghi rõ mỗi nhóm dùng mặc định, keep hay native, và đường kích hoạt bàn phím.

- [ ] **Step 4:** Trong `src/lib/focus.ts`, cài listener capture duy nhất trên root gọi T1 và chỉ preventDefault khi cần. Trả hàm gỡ đúng listener. Trong Dock thay keepEditorFocus, giữ grabFocus cấp cửa sổ, dùng T1 tại các chỗ xóa caret cũ.

- [ ] **Step 5:** Đánh dấu ngoại lệ theo bảng tại component sở hữu. Dùng keep cho vùng backdrop, `.lb`, `.att`, lựa chọn model và gợi ý không phải button. Giữ native cho trường chỉnh sửa, phím tắt cần nhận focus và các điều khiển hệ thống. Không chặn click, Tab hoặc keydown trong chính sách chuột.

- [ ] **Step 6:** Đưa `focus` vào danh sách module frontend của `scripts/test-plans.sh`.

- [ ] **Step 7:** Chạy lại `npm run test -- --maxWorkers=50% src/components/Dock.history.test.ts src/components/Dock.settings.test.ts src/components/Dock.picker.test.ts src/components/Dock.quota.test.ts`. Dự kiến PASS, các test cũ về model, quota, lịch sử và ảnh vẫn đạt.

- [ ] **Step 8:** Chạy `npm run check`. Dự kiến 0 errors, 0 warnings.

- [ ] **Step 9:** Stage theo §2 và tạo commit bằng `git commit -m "focus: delegate dock actions and document native exceptions"`.

### Task 3: A2 · Đóng lớp và chuyển focus

**Files:**
- Create: `src/lib/focusReturn.ts`
- Modify: `src/components/Dock.svelte`, `src/components/Lightbox.svelte`, `src/components/Composer.svelte`, `src/components/Settings.svelte`, `src/components/HotkeyField.svelte`, `scripts/test-plans.sh`
- Test: `src/lib/focusReturn.test.ts`, `src/components/Dock.history.test.ts`

**Interfaces:**
- Consumes: `handleEscape(layers: Layer[]): boolean`, `composer.focus()`, `dockEl`, `openSeq` và các lớp đang có.
- Produces: `canDismiss(e: KeyboardEvent): boolean`, `returnFocus(layer: HTMLElement, target: HTMLElement | null, reason: "dismiss" | "replace" | "hide"): void` trong focusReturn.ts.

- [ ] **Step 1:** Viết test hồi quy sau trong file Test. Dùng fixture hiện có khi được nêu.

```ts
it("does not dismiss during IME or steal focus on replace", () => {
  expect(canDismiss(new KeyboardEvent("keydown",{key:"Escape",isComposing:true}))).toBe(false)
  expect(canDismiss(new KeyboardEvent("keydown",{key:"Escape"}))).toBe(true)
  const layer = document.createElement("div"), field = document.createElement("input"), box = document.createElement("textarea")
  layer.append(field)
  document.body.append(layer,box)
  field.focus()
  for (const reason of ["replace","hide"] as const) {
    returnFocus(layer,box,reason)
    expect(document.activeElement).toBe(field)
  }
  returnFocus(layer,box,"dismiss")
  expect(document.activeElement).toBe(box)
  field.focus()
  returnFocus(layer,box,"hide")
  expect(document.activeElement).toBe(field)
  layer.remove()
  box.remove()
})
```

- [ ] **Step 2:** Chạy `npm run test -- --maxWorkers=50% src/lib/focusReturn.test.ts src/lib/escChain.test.ts src/components/Dock.history.test.ts src/components/Dock.settings.test.ts src/components/HotkeyField.test.ts`. Dự kiến FAIL vì thiếu hai hàm chuyển lớp.

- [ ] **Step 3:** Trong Dock.history.test.ts thêm `ime_escape_keeps_search` với `await launch()`, `await openHistory()`, `document.querySelector(".hist input")!.dispatchEvent(new KeyboardEvent("keydown",{key:"Escape",isComposing:true,bubbles:true}))`, `await settle()` và `expect(document.activeElement).toBe(document.querySelector(".hist input"))`.

- [ ] **Step 4:** Trong focusReturn.ts chỉ nhận Escape chưa xử lý, không isComposing và keyCode khác 229. Trước tháo DOM, chỉ chuyển nếu focus thuộc layer, target kết nối, hiển thị, khả dụng và reason là dismiss. Với replace chuyển thẳng sang đích mới sau mount nếu nó vẫn là lớp hiện tại.

- [ ] **Step 5:** Áp dụng guard ở Dock và các handler cục bộ trước khi tiêu thụ Esc. Giữ chuỗi hiện tại gồm lightbox, ghi phím, logout, quit, ring, menu quota, picker, history, menu, settings. Autocomplete chỉ xử lý khi editor sở hữu focus. Một lần Esc không được đóng thêm lớp hay ẩn dock.

- [ ] **Step 6:** Dùng `returnFocus` trên các đường thoát chung trong Dock. Lưu trigger bàn phím khi mở, dùng editor khi trigger đã mất. Với Settings, chuyển đến nút mở còn hiện trước khi tháo panel hoặc chờ editor hiện sau render. Kiểm tra mã thế hệ khi chuyển lớp bất đồng bộ và khi `chooseFolder` trả về sau đổi chat.

- [ ] **Step 7:** Đăng ký `focusReturn` trong nhóm UI.

- [ ] **Step 8:** Chạy lại `npm run test -- --maxWorkers=50% src/lib/focusReturn.test.ts src/lib/escChain.test.ts src/components/Dock.history.test.ts src/components/Dock.settings.test.ts src/components/HotkeyField.test.ts`. Dự kiến PASS, đúng một lớp đóng và không mất focus khi đổi lớp.

- [ ] **Step 9:** Chạy `npm run check`. Dự kiến 0 errors, 0 warnings.

- [ ] **Step 10:** Stage theo §2 và tạo commit bằng `git commit -m "focus: restore focus safely across overlay transitions"`.

### Task 4: A3 · Preview và phản hồi bất đồng bộ

**Files:**
- Modify: `src/components/Dock.svelte`, `src/components/Lightbox.svelte`, `scripts/webkit-focus.js`
- Test: `src/components/Dock.history.test.ts`

**Interfaces:**
- Consumes: `openLightbox(url: string, label: string, path?: string)`, `api.imageData(path)`, `fake.imageGate`, `deferred` và `openRow` của Dock.history.
- Produces: `closeLightbox(): void` và số thứ tự `previewSeq` trong Dock. Một lần mở ứng với một số thứ tự.

- [ ] **Step 1:** Viết test hồi quy sau trong file Test. Dùng fixture hiện có khi được nêu.

```ts
it("ignores an old original after reopening the same thumbnail", async () => {
  fake.userImages = ["/d/attachments/one.png"]
  await launch()
  await openRow()
  const gates: ReturnType<typeof deferred<string>>[] = []
  fake.imageGate = gates
  const preview = () => document.querySelector<HTMLButtonElement>(".imgbtn")!.click()
  preview()
  await settle()
  document.querySelector<HTMLButtonElement>(".lb .x")!.click()
  await settle()
  preview()
  await settle()
  expect(gates).toHaveLength(2)
  gates[0].resolve("data:stale")
  await settle()
  expect(document.querySelector(".lb img")?.getAttribute("src")).not.toBe("data:stale")
  gates[1].resolve("data:latest")
  await settle()
  expect(document.querySelector(".lb img")?.getAttribute("src")).toBe("data:latest")
})
```

- [ ] **Step 2:** Chạy `npm run test -- --maxWorkers=50% src/components/Dock.history.test.ts`. Dự kiến FAIL vì đối chiếu URL cho phép lần đọc cũ thay ảnh mới.

- [ ] **Step 3:** Tăng previewSeq khi mở, đóng, đổi chat và ẩn dock. Kiểm tra số thứ tự cùng ID chat trước khi áp ảnh gốc. Chuyển mọi đường đóng qua closeLightbox và T3. Không đổi giới hạn cache hay đường đọc ảnh.

- [ ] **Step 4:** Trong `scripts/webkit-focus.js` mở lại ảnh sau khi đóng, xác nhận caption, selectionStart/End và draft không đổi. Giữ chặn Enter gửi tin phía sau lightbox, bảo toàn Tab và Esc.

- [ ] **Step 5:** Chạy `npm run test:plans -- ui` sau build tự động của runner. Dự kiến PASS cho WebKit, history-preview, history-switch-chat và renderer.

- [ ] **Step 6:** Chạy lại `npm run test -- --maxWorkers=50% src/components/Dock.history.test.ts`. Dự kiến PASS, ảnh cuối đến đúng lượt và các ca gửi/stream đang có vẫn đạt.

- [ ] **Step 7:** Chạy `npm run check`. Dự kiến 0 errors, 0 warnings.

- [ ] **Step 8:** Stage theo §2 và tạo commit bằng `git commit -m "focus: reject stale preview completions and preserve the draft"`.
