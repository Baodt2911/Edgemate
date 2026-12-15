// Injected into the same Xvfb view and simulated Tauri session as webkit-smoke.js.
window.auditFocus = async ({ q, all, until, click, emit }) => {
  const target = window.focusCase;
  const withOldChat = target === "switch-chat" || target === "preview";
  if (withOldChat || ["row", "saved", "saved-outside"].includes(target)) {
    let current;
    const ipc = window.__TAURI_INTERNALS__;
    const invoke = ipc.invoke.bind(ipc);
    ipc.invoke = async (cmd, args) => {
      if (cmd === "paste_image") return {path: "/mock/test.png", url: window.previewImage, error: null};
      if (cmd === "save_attachment") return "/mock/test.png";
      if (cmd === "send_prompt") current = { id: args.convId, agent: args.agent, title: args.text, updated_at: Date.now(), running: false, unread: false };
      if (cmd === "list_conversations" && current && !args.offset) {
        return withOldChat ? [current, { ...current, id: "old", title: "Câu hỏi trước" }] : [current];
      }
      if (cmd === "load_conversation" && withOldChat) {
        const old = args.id === "old";
        return {
          id: args.id, folder: "/mock", running: false, choice: {agent: "codex", model: null, effort: null},
          messages: [
            {seq: 1, role: "user", text: old ? "Câu hỏi trước" : current.title, agent: null, status: "done", images: [], tools: []},
            {seq: 2, role: "assistant", text: old ? "**Trả lời trước**\n\n- Một\n- Hai" : "Xin chào bạn!", agent: "codex", status: "done", images: [], tools: []},
          ],
        };
      }
      return invoke(cmd, args);
    };
  }
  const box = q("textarea");
  const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
  let serial = 0;
  const key = name => { document.title = "KEY " + name + " " + (++serial); };
  async function press(name, control, check) {
    document.title = "AUDIT start " + name;
    await wait(220);
    click(control);
    await until(name, check);
    await wait(140); // Let WebKit send the AT-SPI selection notification.
    document.title = "AUDIT pass " + name;
    await wait(50);
  }
  async function reply() {
    box.focus();
    box.value = "Kiểm tra";
    box.dispatchEvent(new Event("input", { bubbles: true }));
    const n = all(".ai").length;
    await wait(50);
    await press("send", q(".send"), () => all(".ai")[n]?.textContent.includes("Xin chào") && !q(".chipbtn").disabled);
  }
  await reply();
  if (target === "preview") {
    await press("history", q(".head > button"), () => all(".hist .open").length === 2);
    await press("saved chat", all(".hist .open")[1], () => q(".ai")?.textContent.includes("Trả lời trước") && document.activeElement === box);
    box.value = "Bản nháp ";
    box.dispatchEvent(new Event("input", { bubbles: true }));
    document.title = "PASTE IMAGE";
    await until("pasted image", () => q(".att .peek img")?.naturalWidth > 0);
    const draft = box.value;
    const start = box.selectionStart, end = box.selectionEnd;
    for (const close of ["escape", "button", "outside"]) {
      await press("preview " + close, q(".att .peek img"), () => q(".lb img")?.naturalWidth > 0);
      if (document.activeElement !== box) throw Error("thumbnail took focus");
      if (q(".lb .cap")?.textContent !== "[Image #1]") throw Error("wrong caption");
      box.dispatchEvent(new KeyboardEvent("keydown", {key:"Enter", bubbles:true, cancelable:true}));
      await wait(250);
      if (close === "escape") key("Escape");
      else if (close === "button") click(q(".lb .x"));
      else document.title = "CLICK 20 120 " + (++serial);
      await until("close preview", () => !q(".lb") && document.activeElement === box);
      await wait(250);
      if (box.value !== draft || !q(".att")) throw Error("lost image draft");
      if (box.selectionStart !== start || box.selectionEnd !== end) throw Error("lost draft selection");
    }
    await press("remove attachment", q(".att .rm"), () => !q(".att") && document.activeElement === box);
  }
  if (target === "switch-chat") {
    box.value = "Bản nháp";
    box.dispatchEvent(new Event("input", { bubbles: true }));
    for (let i = 0; i < 10; i++) {
      const old = i % 2 === 0;
      await press("history", q(".head > button"), () => q(".hist input") === document.activeElement && all(".hist .open").length === 2);
      await press("switch chat " + i, all(".hist .open")[old ? 1 : 0], () =>
        !q(".hist") && q(".ai")?.textContent.includes(old ? "Trả lời trước" : "Xin chào") &&
        document.activeElement === box && box.value === (old ? "" : "Bản nháp"));
    }
  }
  if (!target || target === "tab") {
    for (let i = 0; i < 6; i++) {
      const prev = document.activeElement;
      key("Tab");
      await until("tab " + i, () => document.activeElement !== prev);
      await wait(250);
      document.title = "AUDIT tab " + i + " " + document.activeElement.className;
      await wait(100);
    }
  }
  for (let i = 0; i < 3; i++) {
    if (!target || ["history", "outside", "row", "saved", "saved-outside"].includes(target)) {
      box.focus();
      await press("history", q(".head > button"), () => q(".hist input") === document.activeElement);
      document.title = "AUDIT start close history";
      await wait(400);
      if (target === "outside" || target === "saved-outside") click(q(".pickback"));
      else if (target === "row") click(q(".hist .row .open"));
      else key("Escape");
      await until("close history", () => !q(".hist") && document.activeElement === box);
      await wait(400);
      document.title = "AUDIT pass close history";
      await wait(60);
    }
    if (!target || target === "menu") {
      box.focus();
      await press("menu", q(".menuwrap > button"), () => q(".menu"));
      await press("settings", all(".menu button")[1], () => q(".settings"));
      await press("provider", all(".stabs button")[1], () => q(".pcard"));
      await press("refresh", q(".prefresh"), () => q(".plogout"));
      await press("shortcuts", all(".stabs button")[2], () => q(".hkfield"));
      await press("record", q(".hkfield"), () => q(".hkfield.rec"));
      key("Escape");
      await until("stop recording", () => !q(".hkfield.rec"));
      await press("back", q(".sback"), () => !q(".settings"));
    }
    if (!target || target === "quota") {
      box.focus();
      await press("quota menu", q(".qswitch"), () => q(".qmenu"));
      key("Escape");
      await until("close quota menu", () => !q(".qmenu"));
    }
  }
  if (!target || target === "dismiss") {
    box.focus();
    await press("dismiss quota", q(".qx"), () => !q(".qband"));
  }
  if (!target || target === "new") {
    box.focus();
    await press("new chat", all(".head > button")[1], () => !q(".ai"));
    await reply();
    await press("context", q(".ring"), () => q(".rnew"));
    await press("context new chat", q(".rnew"), () => !q(".ai"));
  }
  document.title = "WEBKIT PASS post-reply mouse focus";
};
