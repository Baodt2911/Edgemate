// Injected into the same Xvfb view and simulated Tauri session as webkit-smoke.js.
const AGY_URL = "https://antigravity.google/product/antigravity-cli";
const CODEX_CMD = "npm install -g @openai/codex";
const CLAUDE_CMD = "npm install -g @anthropic-ai/claude-code";
// The size the text would take on one line, in the box's own font.
function oneLine(code) {
  const probe = document.createElement("span");
  probe.style.cssText = "position:absolute;visibility:hidden;white-space:nowrap;font:" + getComputedStyle(code).font;
  probe.textContent = code.textContent;
  document.body.appendChild(probe);
  const { width, height } = probe.getBoundingClientRect();
  probe.remove();
  return { width, height };
}
// Install boxes (issue #4). Every text in `expected` must be shown in a measurable box inside root;
// every box stays inside root, and root (and `outer`, the scroll panel around it) inside the dock.
// A text that does not fit on one line wraps; one that fits stays on one line.
function assertInstallBoxes(root, expected, where, outer = root) {
  for (const el of [root, outer]) {
    const r = el.getBoundingClientRect();
    if (r.left < -1 || r.right > innerWidth + 1) throw Error(where + " lies outside the dock");
  }
  const area = root.getBoundingClientRect();
  const codes = [...root.querySelectorAll(".hintcmd code")];
  for (const text of expected) {
    const code = codes.find((c) => c.textContent === text);
    const r = code?.getBoundingClientRect();
    if (!r || !r.width || !r.height) throw Error("no measurable install box for " + text + " in " + where);
  }
  for (const code of codes) {
    const box = code.getBoundingClientRect(), text = code.textContent, style = getComputedStyle(code);
    if (code.scrollWidth > code.clientWidth + 1 || box.left < area.left - 1 || box.right > area.right + 1) throw Error("an install command overflows in " + where + ": " + text);
    const room = code.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
    const one = oneLine(code), textHeight = box.height - parseFloat(style.paddingTop) - parseFloat(style.paddingBottom);
    const wraps = textHeight > one.height * 1.5;
    if (one.width > room + 1 && !wraps) throw Error("a long install command did not wrap in " + where + ": " + text);
    if (one.width <= room + 1 && wraps) throw Error("a command that fits wraps in " + where + ": " + text);
  }
}
window.auditFocus = async ({ q, all, until, click, dblclickAt, emit, calls, deferReply, finishFolder }) => {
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
        return withOldChat ? [current, { ...current, id: "old", title: "Earlier question", updated_at: current.updated_at - 60000 }] : [current];
      }
      if (cmd === "load_conversation" && withOldChat) {
        const old = args.id === "old";
        return {
          id: args.id, folder: "/mock", running: false, choice: {agent: "codex", model: null, effort: null},
          messages: [
            {seq: 1, role: "user", text: old ? "Earlier question" : current.title, agent: null, status: "done", images: [], tools: []},
            {seq: 2, role: "assistant", text: old ? "**Earlier answer**\n\n- One\n- Two" : "Hello there!", agent: "codex", status: "done", images: [], tools: []},
          ],
        };
      }
      return invoke(cmd, args);
    };
  }
  if (target === "list" || target === "overlays") {
    const ipc = window.__TAURI_INTERNALS__;
    const invoke = ipc.invoke.bind(ipc);
    const day = 86400000, agents = ["claude", "codex", "agy"];
    // Anchored to local midnight, not to now: "0.1 day ago" is yesterday when the test runs just after midnight.
    const midnight = new Date().setHours(0, 0, 0, 0);
    const ago = [Date.now() - 1000, Date.now() - 2000, Date.now() - 3000, midnight - 0.3 * day, midnight - 0.6 * day, midnight - 3 * day, midnight - 20 * day];
    const rows = ["Fix crash when closing history", "Write plan 6A focus", "Compare Tauri and Electron", "Responsive toolbar under the chat box",
      "Dragging dock width is not smooth", "Model popover is clipped", "A very long title to check text truncation at the end of the line"].map((title, i) =>
      ({ id: "c" + i, title, agent: agents[i % 3], updated_at: ago[i], running: i === 1, unread: i === 0 }));
    // Sorted by time, like Rust's list (the day groups need it).
    window.longList = () => {
      for (let i = 0; i < 23; i++) rows.push({ ...rows[3 + (i % 4)], id: "more" + i, title: "An older chat with quite a long title " + i });
      rows.sort((a, b) => b.updated_at - a.updated_at);
    };
    // One chat changes in Rust and its new entry reaches the dock (returns the entry before).
    window.changeRow = (id, change) => { const i = rows.findIndex(r => r.id === id), old = rows[i]; rows[i] = { ...old, ...change }; emit("conversation-updated", rows[i]); return old; };
    window.setRunning = (running) => { rows[1] = { ...rows[1], running }; emit("conversation-updated", rows[1]); };
    ipc.invoke = async (cmd, args) => cmd === "list_conversations" ? (args.offset ? [] : rows) : invoke(cmd, args);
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
    box.value = "Test";
    box.dispatchEvent(new Event("input", { bubbles: true }));
    const n = all(".ai").length;
    await wait(50);
    await press("send", q(".send"), () => all(".ai")[n]?.textContent.includes("Hello") && !q(".chipbtn").disabled);
  }
  const type = (el, value) => {
    el.value = value;
    el.dispatchEvent(new Event("input", {bubbles:true}));
  };
  if (target === "list") {
    // Every pill is one line: a wrapped label ("Tất / cả") stretches the pill into an oval.
    const oneLine = (el, name) => {
      if (el.getBoundingClientRect().height > 30) throw Error(name + " wraps: " + el.textContent);
    };
    // The list is read at mount, before this fixture exists: opening History reads it again.
    await press("load", q(".history-toggle"), () => all(".hist .row").length === 7);
    key("Escape");
    await until("closed", () => !q(".hist") && document.activeElement === box);
    await until("recent chips", () => all(".recent .chip").length === 7);
    all(".recent .chip").forEach(c => oneLine(c, "recent chip"));
    if (q(".recent").getBoundingClientRect().right > innerWidth + 1) throw Error("recent row outside the dock");
    await press("history", q(".history-toggle"), () => q(".hist input") === document.activeElement && all(".hist .row").length === 7);
    all(".hist .filters button").forEach(b => oneLine(b, "filter"));
    const panel = q(".hist").getBoundingClientRect();
    if (panel.left < 0 || panel.right > innerWidth) throw Error("history panel outside the dock");
    if (all(".hist .grp").length !== 4) throw Error("day groups");
    for (const row of all(".hist .row")) if (row.scrollWidth > row.clientWidth + 1) throw Error("row overflows");
    // A running chat shows a blinking dot, beside the time in History. The dot only fades: it keeps its size
    // and has nothing around it. Both lists use the same `pulse`.
    const plainDot = (dot) => ["::before", "::after"].every(p => getComputedStyle(dot, p).content === "none") && getComputedStyle(dot).boxShadow === "none" && dot.offsetWidth === 7 && dot.offsetHeight === 7;
    const blinks = (dot) => {
      const anims = dot.getAnimations();
      if (anims.length !== 1 || anims[0].animationName !== "pulse" || !plainDot(dot)) return false;
      const look = (ms) => { anims[0].currentTime = ms; const c = getComputedStyle(dot); return [+c.opacity, c.transform]; };
      const [dim, bright] = [look(0), look(600)];
      return bright[0] === 1 && dim[0] < 0.5 && bright[1] === "none" && dim[1] === "none";
    };
    const running = all(".hist .open")[1], mark = running.querySelector(".dot.run");
    if (all(".hist .dot.run").length !== 1 || !mark || !blinks(mark) || !running.querySelector(".time")) throw Error("no plain blinking dot beside the time in History");
    if (q(".hist .dot.unread").getAnimations().length) throw Error("the unread dot moves");
    document.title = "SNAP history";
    await wait(250);
    await press("filter", all(".hist .filters button")[2], () => all(".hist .row").length === 2 && document.activeElement === q(".hist input"));
    await press("all", all(".hist .filters button")[0], () => all(".hist .row").length === 7);
    key("Escape");
    await until("closed", () => !q(".hist") && document.activeElement === box);
    // The recent row: the running mark, and a plain wheel that reaches the last chat.
    const row = q(".recent"), chips = all(".recent .chip"), last = chips[chips.length - 1];
    const dots = [...all(".recent .agdot")];
    if (!blinks(dots[1])) throw Error("the running chat's dot is not a plain blinking dot");
    if (dots.some((d, i) => i !== 1 && (d.getAnimations().length || !plainDot(d)))) throw Error("a chat that is not running has a blinking or decorated dot");
    // Running or not, the chip is as wide and its title stands at the same place.
    const place = () => { const c = all(".recent .chip")[1], r = c.getBoundingClientRect(), t = c.querySelector(".chiplabel").getBoundingClientRect(); return [r.left, r.width, r.height, t.left, t.width].join(" "); };
    const asRunning = place();
    window.setRunning(false);
    await until("the chat ended", () => !q(".recent .agdot.run"));
    if (all(".recent .agdot")[1].getAnimations().length) throw Error("the dot of an ended chat still blinks");
    if (place() !== asRunning) throw Error("the running dot moves its chip: " + asRunning + " / " + place());
    window.setRunning(true);
    await until("the chat runs again", () => q(".recent .agdot.run"));
    const end = row.scrollWidth - row.clientWidth;
    if (end < 100) throw Error("the recent row has nothing to scroll");
    document.title = "SNAP ov-recent";
    await wait(250);
    const clear = (what) => {
      // The row fades over its last 22 px, and cuts what sticks out above it (the focus ring: 2 px).
      const c = last.getBoundingClientRect(), r = row.getBoundingClientRect();
      if (c.right > r.right - 22 || c.top < r.top + 3) throw Error(what + ": the last chip is faded or cut");
    };
    const at = row.getBoundingClientRect();
    for (let i = 0; i < 6 && row.scrollLeft < end - 1; i++) {
      document.title = ["WHEEL", Math.round(at.x + 60), Math.round(at.y + at.height / 2), i].join(" ");
      await wait(350);
    }
    if (row.scrollLeft < end - 1) throw Error("a wheel does not scroll the recent row: " + row.scrollLeft + " of " + end);
    clear("after the wheel");
    row.scrollLeft = 0;
    last.focus();
    await wait(300);
    clear("with the keyboard focus");
    document.title = "SNAP ov-recent-end";
    await wait(250);
    box.focus();
    row.scrollLeft = 0;
    await wait(100);
    await press("recent", all(".recent .chip")[1], () => q(".ai") && document.activeElement === box);
    // However long the list, the filters keep their height.
    window.longList();
    await press("long list", q(".history-toggle"), () => all(".hist .row").length === 30);
    document.title = "SNAP ov-filters-long";
    await wait(250);
    const filters = q(".hist .filters").getBoundingClientRect();
    for (const b of all(".hist .filters button")) {
      const r = b.getBoundingClientRect();
      // Sideways the row scrolls: with a wide font the last one may start past the edge.
      if (r.height < 24 || r.top < filters.top || r.bottom > filters.bottom) throw Error("a long list cuts the filter " + b.textContent + ": " + r.height + " px");
    }
    key("Escape");
    await until("closed after the long list", () => !q(".hist") && document.activeElement === box);
    // The keyboard through eight chats with long titles: each chip it stops at is wholly visible.
    const nav = q(".recent"), eight = () => [...all(".recent .chip")], now = () => document.activeElement;
    const whole = (what) => {
      const c = now().getBoundingClientRect(), r = nav.getBoundingClientRect();
      if (c.left < r.left + 2 || c.right > r.right - 22) throw Error(what + ": the focused chip is cut: " + [c.left, c.right, r.right].map(Math.round));
    };
    if (eight().length !== 8 || nav.scrollWidth < 2 * innerWidth) throw Error("eight long chips expected");
    nav.scrollLeft = 0;
    eight()[0].focus();
    await wait(100);
    for (const [name, stops] of [["Tab", [1, 2, 3, 4, 5, 6, 7]], ["shift+Tab", [6, 5, 4, 3, 2, 1, 0]]]) {
      for (const i of stops) {
        key(name);
        await until(name + " to chip " + i, () => now() === eight()[i]);
        await wait(60);
        whole(name + " to chip " + i);
      }
    }
    // A chat before the focused one gets a longer title in place: its chip grows, the focused one stays in view.
    const [firstChat, focusedChat] = [eight()[0].dataset.chat, eight()[2].dataset.chat];
    const { title } = window.changeRow(firstChat, { title: "A" });
    await until("the short title", () => eight()[0].textContent.trim() === "A");
    nav.scrollLeft = 0;
    eight()[2].focus();
    await wait(100);
    whole("before the rename");
    let left = 0;
    eight()[2].addEventListener("blur", () => left++);
    window.changeRow(firstChat, { title });
    await until("the long title", () => eight()[0].textContent.trim() === title);
    await wait(60);
    whole("after a rename before it");
    if (left || now() !== eight()[2] || now().dataset.chat !== focusedChat) throw Error("a rename moved the focus");
    // Chats that start while a chip has the focus: it is never dropped, not even for a moment.
    let dropped = 0;
    const onDrop = (e) => { if (!e.relatedTarget) dropped++; };
    document.addEventListener("focusout", onDrop);
    const chatOf = (el) => el.closest("[data-chat]")?.dataset.chat;
    const ids = () => eight().map(chatOf);
    const lastId = ids()[7];
    eight()[7].focus();
    window.changeRow(lastId, { running: true, updated_at: Date.now() });
    await until("the focused chip moved to the start", () => ids()[0] === lastId && now() === eight()[0]);
    await wait(60);
    whole("moved to the start");
    eight()[1].focus();
    const second = ids()[1], third = ids()[7];
    window.changeRow(third, { running: true, updated_at: Date.now() + 1 });
    await until("another chat came first", () => ids()[0] === third && chatOf(now()) === second);
    await wait(60);
    whole("pushed on by another chat");
    eight()[7].focus();
    const pushedOut = ids()[7];
    window.changeRow("more22", { running: true, updated_at: Date.now() + 2 });
    await until("the focused chip left the row", () => !ids().includes(pushedOut) && now() === box);
    // The same in History: a row that goes to another day, and one the agent filter drops.
    await press("history for the focus", q(".history-toggle"), () => q(".hist input") === now() && all(".hist .row").length === 30);
    const open = (id) => q('.hist [data-chat="' + id + '"] .open');
    open("c5").focus();
    window.changeRow("c5", { running: true, updated_at: Date.now() + 3 });
    await until("the row moved to today", () => all(".hist .row")[0].dataset.chat === "c5" && now() === open("c5"));
    await press("filter for the focus", all(".hist .filters button")[1], () => all(".hist .row").length < 30);
    const kept = all(".hist .row")[0].dataset.chat;
    open(kept).focus();
    window.changeRow(kept, { agent: "codex" });
    await until("the filtered row left", () => !open(kept) && now() === q(".hist input"));
    document.removeEventListener("focusout", onDrop);
    if (dropped) throw Error("the focus was dropped " + dropped + " times while the lists changed");
    await wait(140);
    key("Escape");
    await until("closed after the focus checks", () => !q(".hist") && now() === box);
    // Settings covers the whole dock: nothing of the chat chrome may show through its tab bar.
    emit("open-settings");
    await until("settings", () => q(".settings"));
    for (const sel of [".recent", ".head", ".chat", ".dock-bottom"]) {
      if (getComputedStyle(q(sel)).visibility !== "hidden") throw Error(sel + " shows through Settings");
    }
    await press("back", q(".sback"), () => !q(".settings") && document.activeElement === box);
    // /resume is the keyboard route into the same panel.
    box.focus();
    type(box, "/res");
    await until("resume suggestion", () => [...all(".ac .aci")].some(e => e.textContent.includes("/resume")));
    await press("resume", [...all(".ac .aci")].find(e => e.textContent.includes("/resume")), () => q(".hist input") === document.activeElement && box.value === "");
    key("Escape");
    await until("closed again", () => !q(".hist") && document.activeElement === box);
    document.title = "WEBKIT PASS history list";
    return;
  }
  if (target === "rename") {
    // One saved chat whose name Rust keeps; a rename answers with the list entry, like the command.
    const ipc = window.__TAURI_INTERNALS__;
    const invoke = ipc.invoke.bind(ipc);
    const renames = [];
    const row = { id: "c0", title: "Fix the history crash", agent: "codex", updated_at: Date.now() - 1000, running: false, unread: false };
    ipc.invoke = async (cmd, args) => {
      if (cmd === "list_conversations") return args.offset ? [] : [{ ...row }];
      if (cmd === "load_conversation") return { ...(await invoke(cmd, args)), title: row.title };
      if (cmd === "rename_conversation") {
        renames.push(args.id + ":" + args.title);
        row.title = args.title || "A";
        emit("conversation-updated", { ...row });
        return null;
      }
      return invoke(cmd, args);
    };
    await press("load", q(".history-toggle"), () => all(".hist .row").length === 1);
    key("Escape");
    await until("closed", () => !q(".hist") && document.activeElement === box);
    await press("open", q(".recent .chip"), () => q(".ctname")?.textContent === row.title && document.activeElement === box);
    type(box, "kept draft");
    const dbl = async name => {
      document.title = "AUDIT start " + name;
      await wait(500); // not the third click of an earlier double-click
      const r = q(".ctname").getBoundingClientRect();
      dblclickAt(r.x + 30, r.y + r.height / 2);
      await until(name, () => q(".ctedit") && document.activeElement === q(".ctedit"));
      await wait(250);
    };
    const inHead = () => {
      const head = q(".head");
      if (head.scrollWidth > head.clientWidth) throw Error("the header overflows");
      if (q(".head .ctitle").getBoundingClientRect().width < 60) throw Error("no room for the title");
    };
    inHead();
    const height = q(".head").getBoundingClientRect().height;
    await dbl("double-click title");
    inHead();
    if (q(".head").getBoundingClientRect().height !== height) throw Error("the header moved");
    const field = q(".ctedit");
    if (field.selectionStart !== 0 || field.selectionEnd !== row.title.length) throw Error("the old name is not selected");
    document.title = "SNAP ov-rename";
    await wait(300);
    document.title = "TYPE plan " + (++serial);
    await until("typed over", () => q(".ctedit").value === "plan");
    key("Return");
    await until("saved", () => !q(".ctedit") && q(".ctname").textContent === "plan" && document.activeElement === box);
    await wait(140);
    if (renames.join() !== "c0:plan") throw Error("renames: " + renames);
    if (!q(".recent .chip").textContent.includes("plan")) throw Error("the recent chats keep the old name");
    await dbl("edit again");
    document.title = "TYPE zzz " + (++serial);
    await until("typed again", () => q(".ctedit").value === "zzz");
    key("Escape");
    await until("cancelled", () => !q(".ctedit") && q(".ctname").textContent === "plan" && document.activeElement === box);
    await wait(140);
    if (q(".dock.away") || calls("hide_dock")) throw Error("Esc hid the dock");
    // A press elsewhere saves: on a button (the keyboard goes into History) and on the transcript.
    await dbl("edit for blur");
    document.title = "TYPE blur " + (++serial);
    await until("typed for blur", () => q(".ctedit").value === "blur");
    await press("history while editing", q(".history-toggle"), () => !q(".ctedit") && q(".hist input") === document.activeElement);
    key("Escape");
    await until("history closed", () => !q(".hist") && document.activeElement === box);
    if (renames.join() !== "c0:plan,c0:blur") throw Error("renames: " + renames);
    // Keyboard: the title holds the focus, goes away for the field, and typing still works after.
    q(".collapse-toggle").focus();
    key("Tab");
    await until("tab to the title", () => document.activeElement === q(".ctname"));
    key("Return");
    await until("keyboard edit", () => q(".ctedit") && document.activeElement === q(".ctedit"));
    await wait(140);
    document.title = "TYPE last " + (++serial);
    await until("typed for new chat", () => q(".ctedit").value === "last");
    await press("new chat while editing", all(".head > button.ib")[1], () => !q(".ctedit") && !q(".ctname") && document.activeElement === box);
    if (renames.at(-1) !== "c0:last") throw Error("renames: " + renames);
    document.title = "TYPE ok " + (++serial);
    await until("typing after", () => box.value.endsWith("ok"));
    // Hidden while editing: saved at once, not at the next show.
    await press("open again", q(".recent .chip"), () => q(".ctname")?.textContent === "last" && document.activeElement === box);
    await dbl("edit for hide");
    document.title = "TYPE gone " + (++serial);
    await until("typed for hide", () => q(".ctedit").value === "gone");
    emit("dock-hidden");
    await until("saved while hidden", () => q(".dock.away") && !q(".ctedit") && renames.at(-1) === "c0:gone");
    emit("dock-shown");
    await until("shown again", () => !q(".dock.away") && document.activeElement === box);
    document.title = "WEBKIT PASS rename";
    return;
  }
  if (target === "rail") {
    const order = [...all(".head button")].map(b => b.getAttribute("aria-label"));
    if (order.length !== 4 || order[0] !== "Thu gọn dock") throw Error("header order: " + order);
    type(box, "kept draft");
    const base = innerWidth;
    // Watch every frame of the collapse: the content must fade (not jump), and never show in a 52px window.
    await wait(700); // the dock's own entrance fade must be over, or it would count as the collapse
    const frames = [];
    let watching = true;
    const watch = () => {
      const head = q(".head");
      const rail = q(".rail");
      frames.push({ w: innerWidth, o: +getComputedStyle(head).opacity, v: getComputedStyle(head).visibility, r: rail ? +getComputedStyle(rail).opacity : 0 });
      if (watching) requestAnimationFrame(watch);
    };
    requestAnimationFrame(watch);
    await press("collapse", q(".collapse-toggle"), () => innerWidth === 52 && q(".dock.collapsed") && q(".rail"));
    await wait(300);
    watching = false;
    // Like hide/show: the rail is not drawn while the window is still wide, and it fades in once narrow.
    if (frames.some(f => f.w > 60 && f.r > 0.01)) throw Error("the rail showed in the still-wide window");
    if (!frames.some(f => f.w <= 60 && f.r > 0.9)) throw Error("the rail never appeared in the narrow window");
    if (frames.some(f => f.w <= 60 && f.v !== "hidden" && f.o > 0.01)) throw Error("content flashed in the narrow window");
    // Only the rail shows, and its buttons fit the 52px strip with room to hit.
    for (const sel of [".head", ".chat", ".dock-bottom", ".recent"]) {
      const el = q(sel);
      if (el && getComputedStyle(el).visibility !== "hidden") throw Error(sel + " shows in the rail");
    }
    for (const b of all(".rail button")) {
      const r = b.getBoundingClientRect();
      if (r.left < 0 || r.right > innerWidth || r.width < 32 || r.height < 32) throw Error("rail button does not fit: " + b.getAttribute("aria-label"));
    }
    if (document.activeElement !== q(".rail")) throw Error("rail lost the keyboard");
    if ([...all(".rail button")].some(b => b.matches(":focus-visible"))) throw Error("a rail button shows a focus ring after a mouse click");
    document.title = "SNAP ov-rail";
    await wait(300);
    await press("rail history", q('.rail button[aria-label="Lịch sử hội thoại"]'), () => innerWidth === base && q(".hist input") === document.activeElement);
    key("Escape");
    await until("history closed", () => !q(".hist") && document.activeElement === box);
    await press("collapse again", q(".collapse-toggle"), () => innerWidth === 52 && q(".rail"));
    // Tray Settings while collapsed: the dock widens first, so the panel is seen and Esc closes it.
    emit("open-settings");
    await until("settings over the rail", () => innerWidth === base && q(".settings") && !q(".rail"));
    if (getComputedStyle(q(".settings")).visibility === "hidden") throw Error("settings opened invisible");
    key("Escape");
    await until("settings closed", () => !q(".settings"));
    await press("collapse for expand", q(".collapse-toggle"), () => innerWidth === 52 && q(".rail"));
    await wait(500);
    const grow = [];
    let watchingGrow = true;
    const sample = () => { grow.push({ w: innerWidth, o: +getComputedStyle(q(".head")).opacity, v: getComputedStyle(q(".head")).visibility }); if (watchingGrow) requestAnimationFrame(sample); };
    requestAnimationFrame(sample);
    await press("expand", q(".rail button"), () => innerWidth === base && !q(".rail") && document.activeElement === box);
    await wait(300);
    watchingGrow = false;
    const shown = new Set(grow.map(f => f.o.toFixed(2)));
    if (shown.size < 4) throw Error("the content did not slide in, it jumped: " + [...shown]);
    if (box.value !== "kept draft") throw Error("draft lost: " + box.value);
    // A real double-click on the rail's empty space opens it, and so does the agent icon at its foot.
    await press("collapse for double-click", q(".collapse-toggle"), () => innerWidth === 52 && q(".rail.ready"));
    await wait(300);
    const icon = q(".rail .railagent").getBoundingClientRect();
    document.title = "AUDIT start double-click rail";
    await wait(220);
    dblclickAt(26, (q(".rail button:nth-child(3)").getBoundingClientRect().bottom + icon.top) / 2);
    await until("double-click rail", () => innerWidth === base && !q(".rail") && document.activeElement === box);
    await press("collapse for icon", q(".collapse-toggle"), () => innerWidth === 52 && q(".rail.ready"));
    await wait(300);
    await press("agent icon", q(".rail .railagent"), () => innerWidth === base && !q(".rail") && document.activeElement === box);
    // A double-click on the icon opens the dock once; its second click presses nothing in the dock.
    await press("collapse for icon double-click", q(".collapse-toggle"), () => innerWidth === 52 && q(".rail.ready"));
    await wait(300);
    const sent = calls("send_prompt");
    const presses = [];
    const seePress = e => presses.push({ w: innerWidth, send: !!e.target.closest?.(".send") });
    addEventListener("pointerdown", seePress, true);
    const r = q(".rail .railagent").getBoundingClientRect();
    dblclickAt(r.x + r.width / 2, r.y + r.height / 2);
    await until("icon double-click", () => innerWidth === base && !q(".rail") && document.activeElement === box);
    await wait(400);
    removeEventListener("pointerdown", seePress, true);
    // Without this the check proves nothing: the second press must reach the send button of the open dock.
    if (presses.length !== 2 || presses[1].w !== base || !presses[1].send) throw Error("the second press missed the send button: " + JSON.stringify(presses));
    if (q(".picker, .rpop, .hist, .settings")) throw Error("the second click opened a panel");
    if (calls("send_prompt") !== sent) throw Error("the second click sent the draft");
    if (box.value !== "kept draft") throw Error("draft lost after the icon double-click: " + box.value);
    // Shown again (hotkey) while collapsed: Rust gives the window its full width and the page follows.
    await press("collapse for show", q(".collapse-toggle"), () => innerWidth === 52 && q(".rail.ready"));
    emit("dock-hidden");
    await until("hidden while collapsed", () => q(".dock.away"));
    // Already whole while nobody sees it: the next show must not start from the rail.
    await until("whole while hidden", () => !q(".rail") && !q(".dock.collapsed"));
    document.title = "RESIZE " + base; // what show_now does natively
    await until("full width", () => innerWidth === base);
    emit("dock-shown");
    await until("shown whole", () => !q(".dock.away") && !q(".rail") && !q(".dock.collapsed") && document.activeElement === box);
    await wait(400);
    // The glide leaves nothing behind: a hidden dock is still fully transparent, a shown one fully opaque.
    emit("dock-hidden");
    await until("hidden", () => q(".dock.away"));
    if (+getComputedStyle(q(".head")).opacity !== 0) throw Error("the glide's held end state overrides the hidden look");
    emit("dock-shown");
    await until("shown", () => !q(".dock.away") && document.activeElement === box);
    await wait(400);
    if (+getComputedStyle(q(".head")).opacity !== 1 || getComputedStyle(q(".head")).transform !== "none") throw Error("the content did not settle at its normal look");
    document.title = "WEBKIT PASS rail";
    return;
  }
  if (target === "overlays") {
    const snap = async name => { document.title = "SNAP ov-" + name; await wait(400); };
    const onTop = (el, what) => {
      const r = el.getBoundingClientRect();
      const top = document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2);
      if (!el.contains(top)) throw Error(what + " is covered by " + (top?.className || top?.tagName));
    };
    await press("load", q(".history-toggle"), () => all(".hist .row").length === 7);
    // A warning must not sit on the search box, and the quit prompt must stay reachable.
    emit("hotkey-error", { message: "Ctrl+Alt+A is in use by another application" });
    await until("warning", () => q(".toast"));
    const search = q(".hist input").getBoundingClientRect(), warn = q(".toast").getBoundingClientRect();
    await snap("history-warning");
    onTop(q(".hist input"), "history search box");
    const chips = q(".recent .chip").getBoundingClientRect();
    const alpha = getComputedStyle(q(".toast")).backgroundColor.match(/[\d.]+/g)[3]; // absent: opaque
    if (alpha !== undefined && alpha < 0.99) throw Error("warning is see-through: the chips below show in it");
    emit("quit-blocked", 2);
    await until("quit prompt", () => q(".quitask"));
    await snap("history-quit");
    onTop(q(".quitask .qa"), "quit retry over history");
    const boxes = all(".toast.persist:not(.unsaved)");
    if (boxes.length !== 2) throw Error("expected the warning and the quit prompt, got " + boxes.length);
    const [a, b] = [...boxes].map(e => e.getBoundingClientRect());
    if (a.bottom > b.top + 1 && b.bottom > a.top + 1) throw Error("two notices lie on top of each other");
    key("Escape");
    await until("quit closed", () => !q(".quitask"));
    key("Escape");
    await until("history closed", () => !q(".hist") && document.activeElement === box);
    emit("open-settings");
    await until("settings", () => q(".settings"));
    emit("quit-blocked", 2);
    await until("quit prompt 2", () => q(".quitask"));
    await snap("settings-quit");
    onTop(q(".quitask .qa"), "quit retry over settings");
    key("Escape");
    await until("quit closed 2", () => !q(".quitask"));
    await press("back", q(".sback"), () => !q(".settings"));
    emit("drag-state", true);
    await until("drag", () => q(".comp.dragging"));
    await snap("drag");
    emit("drag-state", false);
    document.title = "WEBKIT PASS overlays";
    return;
  }
  if (target === "install") {
    // Antigravity is missing (the long install URL), Claude needs a manual sign-in, Codex works. Settings ->
    // Provider, the chat's error box and the sign-in prompt keep their command inside the box.
    // A new chat starts on an installed agent (Codex here; #3), and the picker cannot choose a missing one,
    // so the empty-chat card and the picker note for Antigravity are covered by the `welcome` case.
    emit("open-settings");
    await until("settings", () => q(".settings"));
    await press("provider", all(".stabs button")[1], () => [...all(".pcard .hintcmd code")].some((c) => c.textContent === AGY_URL));
    for (const card of all(".pcard")) assertInstallBoxes(card, [], "settings", q(".settings"));
    const texts = [...all(".pcard .hintcmd code")].map((c) => c.textContent);
    for (const want of [AGY_URL, "claude auth login"]) if (!texts.includes(want)) throw Error("Settings shows no box for " + want);
    await press("back", q(".sback"), () => !q(".settings") && document.activeElement === box);
    // The error box after a send to an agent that is gone.
    type(box, "prompt");
    await press("send", q(".send"), () => q(".ai") && box.value === "");
    await until("turn end", () => !q(".model-chip").disabled);
    emit("agent-event", { conv_id: window.__lastConv, type: "error", code: "not_found", hint: "command -v agy" });
    await until("error box", () => q(".err .hintcmd code"));
    assertInstallBoxes(q(".err"), [], "error box");
    // Picking Claude (needs a manual sign-in) switches the chat's agent, so this comes last.
    await press("picker again", q(".chipbtn"), () => q(".picker .ag"));
    await press("claude", [...all(".picker .ag")].find((b) => /Claude/.test(b.textContent)), () => q(".picker .pnote .signin .hintcmd code"));
    assertInstallBoxes(q(".picker .pnote"), ["claude auth login"], "sign-in prompt", q(".picker"));
    key("Escape");
    await until("picker closed again", () => !q(".picker") && document.activeElement === box);
    document.title = "WEBKIT PASS install";
    return;
  }
  if (target === "welcome") {
    // First launch with no agent CLI: nothing shows while the statuses load, then the start-up
    // reads say "not found" and the empty chat shows how to install each, inside the dock.
    await wait(300);
    if (q(".welcome")) throw Error("the welcome showed before the CLIs were read");
    if (q(".toast")) throw Error("a stray notice at start-up: " + q(".toast").textContent);
    for (const agent of ["agy", "codex", "claude"]) emit("provider-updated", { agent, auth_status: "not_found", version: null, plan: null, login: "idle" });
    await until("welcome", () => q(".welcome") && all(".welcome .wl-agent").length === 3 && all(".welcome .hintcmd").length === 3);
    const w = q(".welcome").getBoundingClientRect();
    if (w.right > innerWidth + 1 || w.left < 0) throw Error("the welcome overflows the dock");
    for (const c of all(".welcome code")) if (c.getBoundingClientRect().right > w.right + 1) throw Error("a command overflows: " + c.textContent);
    // Every install command wraps inside its box and the card (issue #4).
    assertInstallBoxes(q(".welcome"), [AGY_URL, CODEX_CMD, CLAUDE_CMD], "welcome");
    if (q(".welcome .wl-check").getBoundingClientRect().height > 30) throw Error("Check again wraps");
    // The same boxes in the picker's note (the chosen agent is "not found").
    await press("picker", q(".chipbtn"), () => q(".picker .pnote .hintcmd"));
    assertInstallBoxes(q(".picker .pnote"), [CODEX_CMD], "picker", q(".picker"));
    key("Escape");
    await until("picker closed", () => !q(".picker") && document.activeElement === box);
    // Keyboard "Check again": Codex is found, the welcome goes, the focus is back on the editor.
    const check = q(".welcome .wl-check");
    const before = calls("refresh_provider"), catalogsBefore = calls("refresh_catalog");
    check.focus();
    key("Return");
    await until("rechecked", () => calls("refresh_provider") === before + 3);
    await until("welcome gone", () => !q(".welcome"));
    await until("catalogs read again", () => calls("refresh_catalog") === catalogsBefore + 3);
    if (document.activeElement !== box) throw Error("focus was lost when the welcome went away");
    const anchor = getSelection().anchorNode;
    if (anchor && !anchor.isConnected) throw Error("a caret was left in the removed welcome");
    // Settings -> Provider: opening it re-reads every CLI, so Codex is found now; the other two still show their install box.
    emit("open-settings");
    await until("settings", () => q(".settings"));
    await press("provider", all(".stabs button")[1], () => [...all(".pcard .hintcmd code")].some((c) => c.textContent === AGY_URL) && [...all(".pcard .hintcmd code")].some((c) => c.textContent === CLAUDE_CMD));
    for (const card of all(".pcard")) assertInstallBoxes(card, [], "settings", q(".settings"));
    await press("back", q(".sback"), () => !q(".settings") && document.activeElement === box);
    document.title = "WEBKIT PASS welcome";
    return;
  }
  if (target === "startfallback") {
    // The default agent (Codex) turns out missing and Claude is installed, but the reads arrive late.
    // With the picker open on a model, the automatic switch must wait: the focused control stays,
    // no install card flashes, and closing the picker moves the chat to Claude.
    await wait(300);
    if (q(".welcome")) throw Error("the welcome showed before the CLIs were read");
    click(q(".chipbtn"));
    await until("picker", () => q(".picker .mo"));
    const model = q(".picker .mo");
    model.focus();
    if (document.activeElement !== model) throw Error("the model option did not take the focus");
    emit("provider-updated", { agent: "codex", auth_status: "not_found", version: null, plan: null, login: "idle" });
    await wait(150);
    if (q(".welcome")) throw Error("an install card flashed while the start choice was open");
    emit("provider-updated", { agent: "agy", auth_status: "not_found", version: null, plan: null, login: "idle" });
    emit("provider-updated", { agent: "claude", auth_status: "signed_in", version: "2.1", plan: null, login: "idle" });
    await wait(400);
    if (!q(".picker .ag.on")?.textContent.includes("Codex")) throw Error("the agent changed under the open picker");
    if (!model.isConnected || document.activeElement !== model) throw Error("the focused model option was replaced by the late fallback");
    if (q(".welcome")) throw Error("an install card showed under the open picker");
    // Escape, not a click: the middle of the backdrop is under the picker and would pick a model.
    key("Escape");
    await until("picker closed", () => !q(".picker"));
    await until("moved to Claude", () => q(".empty")?.textContent.includes("Claude"));
    if (q(".welcome")) throw Error("an install card showed after the switch");
    if (!document.activeElement || !document.activeElement.isConnected) throw Error("the focus was lost with the switch");
    const anchor = getSelection().anchorNode;
    if (anchor && !anchor.isConnected) throw Error("a caret was left in a removed node");
    document.title = "WEBKIT PASS startfallback";
    return;
  }
  if (target === "update") {
    // A newer release: a bar above the editor; the download hides its buttons and closing it
    // removes it, and in both cases the focus goes back to the editor with no caret left behind.
    emit("update-state", { state: "available", version: "9.9.9", kind: "in_app" });
    await until("update bar", () => q(".uband .ugo"));
    if (document.activeElement !== box) throw Error("the update bar took the focus");
    const r = q(".uband").getBoundingClientRect();
    if (r.right > innerWidth + 1 || r.left < 0) throw Error("the update bar overflows the dock");
    if (q(".uband .ugo").getBoundingClientRect().height > 30) throw Error("Update wraps");
    const shot = async name => { document.title = "SNAP ov-" + name; await wait(400); };
    await shot("update-bar");
    const go = q(".uband .ugo");
    go.focus();
    key("Return");
    await until("install asked", () => calls("install_update") === 1);
    emit("update-state", { state: "downloading", version: "9.9.9", percent: 42 });
    await until("downloading", () => q(".uband") && !q(".uband .ugo") && q(".uband").textContent.includes("42%"));
    await shot("update-downloading");
    if (document.activeElement !== box) throw Error("focus was lost when the download hid the buttons");
    emit("update-state", { state: "ready", version: "9.9.9" });
    await until("ready", () => q(".uband .ux"));
    q(".uband .ux").focus();
    key("Return");
    await until("bar closed", () => !q(".uband"));
    if (document.activeElement !== box) throw Error("focus was lost when the bar closed");
    const anchor = getSelection().anchorNode;
    if (anchor && !anchor.isConnected) throw Error("a caret was left in the removed bar");
    emit("open-settings");
    await until("settings", () => q(".checknow"));
    q(".settings").scrollTop = 1e6;
    if (!q(".autoupdate").checked) throw Error("the update switch is off with auto_update_check on");
    q(".checknow").click();
    await until("check now answered", () => calls("check_update") === 1 && q(".updnote").textContent.trim() !== "");
    await shot("update-settings");
    document.title = "WEBKIT PASS update";
    return;
  }
  if (target === "approval") {
    // A permission request inside a held reply: a card in the transcript, the editor keeps focus.
    const release = deferReply();
    type(box, "prompt");
    await press("send", q(".send"), () => q(".ai") && box.value === "");
    emit("agent-event", { conv_id: window.__lastConv, type: "approval", id: "a1", kind: "command", title: "rm -rf build", always: true });
    await until("approval card", () => q(".ap-card"));
    if (document.activeElement !== box) throw Error("the card took the focus");
    await new Promise(r => setTimeout(r, 100));
    { const log = q(".chat"); if (log.scrollHeight - log.scrollTop - log.clientHeight > 4) throw Error("the card is not in view"); }
    const r = q(".ap-card").getBoundingClientRect();
    if (r.right > innerWidth + 1 || r.left < 0) throw Error("the card overflows the dock");
    for (const b of all(".ap-card .qa")) if (b.getBoundingClientRect().height > 30) throw Error("a card button wraps: " + b.textContent);
    // Keyboard-focus Deny and press it: Rust is asked; the card goes with approval_done, focus on the editor.
    const deny = q(".ap-card .ap-deny");
    deny.focus();
    key("Return");
    await until("answered", () => calls("answer_approval") === 1);
    emit("agent-event", { conv_id: window.__lastConv, type: "approval_done", id: "a1" });
    await until("card gone", () => !q(".ap-card"));
    if (document.activeElement !== box) throw Error("focus was lost when the card went away");
    const anchor = getSelection().anchorNode;
    if (anchor && (anchor.nodeType === 1 ? anchor : anchor.parentElement)?.closest(".ap-card")) throw Error("a caret was left on the card");
    release();
    document.title = "WEBKIT PASS approval";
    return;
  }
  if (target === "stream") {
    const release = deferReply();
    type(box,"prompt");
    await press("stream", q(".send"), () => q(".ai")?.textContent.includes("help"));
    click(q(".model-chip"));
    box.dispatchEvent(new KeyboardEvent("keydown",{key:"M",code:"KeyM",ctrlKey:true,shiftKey:true,bubbles:true}));
    await wait(150);
    await assertStreaming(q,calls);
    // While it runs: the time counts up and an animated dot shows it is working (never both folded away).
    const t0 = q(".msg.ai .turn")?.textContent || "";
    if (!/Đang làm \d+s/.test(t0)) throw Error("no running time: " + t0);
    await until("time moves", () => (q(".msg.ai .turn")?.textContent || "") !== t0);
    const dot = q(".msg.ai .pulse");
    if (!dot || getComputedStyle(dot).animationName !== "pulse") throw Error("no animated working dot");
    // The Stop square is big enough to read and sits in the middle of its round button.
    const stop = q(".send").getBoundingClientRect(), sq = q(".send svg rect").getBoundingClientRect();
    if (sq.width < 11 || Math.abs(sq.width - sq.height) > 0.5) throw Error("stop square too small or not square: " + sq.width + "x" + sq.height);
    if (Math.abs((sq.left + sq.width / 2) - (stop.left + stop.width / 2)) > 0.5 || Math.abs((sq.top + sq.height / 2) - (stop.top + stop.height / 2)) > 0.5) throw Error("stop square is off centre");
    await press("context", q(".ring"), () => q(".rpop"));
    await press("close", q(".ring"), () => !q(".rpop"));
    release();
    await until("turn end", () => !q(".model-chip").disabled);
    await press("model",q(".model-chip"),() => q(".mo"));
    await press("effort",q(".eff button"),() => q(".eff button.on")?.textContent === "low");
    await press("choose",all(".mo")[1],() => !q(".picker") && q(".model-chip").title.includes("Very long"));
    await press("fresh",all(".head > button.ib")[1],() => !q(".ai"));
    await press("folder",q(".folder-chip"),() => q(".fname").textContent === "picked");
    await press("cancel",q(".folder-chip"),() => calls("pick_folder") === 2 && q(".fname").textContent === "picked");
    await press("pending",q(".folder-chip"),() => calls("pick_folder") === 3);
    await press("history",q(".history-toggle"),() => q(".hist .open"));
    await press("switch",q(".hist .open"),() => q(".ai"));
    finishFolder("/mock/stale");
    await wait(100);
    if (q(".folder-chip").title.includes("stale")) throw Error("stale folder");
    document.title = "WEBKIT PASS stream and folder";
    return;
  }
  await reply();
  if (target === "queue") {
    const release = deferReply();
    type(box, "prompt");
    await press("send", q(".send"), () => q(".ai") && box.value === "");
    await until("running", () => box.placeholder.includes("Ctrl+Enter"));
    // Enter while the answer runs: the message waits in the queue above the composer.
    box.focus();
    type(box, "queued one");
    key("Return");
    await until("queued", () => all(".queue .qrow").length === 1 && box.value === "");
    type(box, "queued two");
    key("Return");
    await until("two queued", () => all(".queue .qrow").length === 2);
    const qb = q(".queue").getBoundingClientRect();
    if (qb.left < 0 || qb.right > innerWidth + 1) throw Error("the queue overflows the dock");
    for (const r of all(".queue .qrow")) if (r.scrollWidth > r.clientWidth + 1) throw Error("a queued row overflows");
    // Ctrl+Enter with nothing typed: the first queued message joins the running answer.
    emit("agent-event", { conv_id: window.__lastConv, type: "text_delta", text: "Done so far." });
    await until("the answer has begun", () => [...all(".chat .ai")].at(-1).textContent.includes("Done so far."));
    key("ctrl+Return");
    await until("sent now", () => calls("steer_prompt") === 1 && all(".queue .qrow").length === 1);
    await until("shown after the running answer's first part", () => {
      const m = [...all(".chat .msg")].slice(-3);
      return m[0].matches(".ai") && m[1].matches(".me") && m[1].textContent.includes("queued one") && m[2].matches(".ai");
    });
    // A notice under the sent message leaves the part below it, and the focus in it, alone.
    emit("agent-event", { conv_id: window.__lastConv, type: "tool", call_id: "below", kind: "command", title: "ls" });
    await until("a call below the message", () => [...all(".chat .ai")].at(-1).querySelector(".act"));
    const details = [...all(".chat .ai")].at(-1).querySelector(".act");
    details.focus();
    emit("agent-event", { conv_id: window.__lastConv, type: "notice", code: "steer_refused" });
    await until("the notice shows", () => all(".chat .notice").length === 1);
    if (document.activeElement !== details) throw Error("a notice took the focus away");
    box.focus();
    // Removing the focused row moves the focus to the list first (never to a removed button).
    const x = q('.queue .qrow button[aria-label="' + "Bỏ khỏi hàng chờ" + '"]');
    x.focus();
    await press("remove", x, () => !q(".queue") || all(".queue .qrow").length === 0);
    if (document.activeElement === document.body || !document.activeElement?.isConnected) throw Error("focus was lost when the row went away");
    // The next queued message goes when the turn ends.
    type(box, "after");
    key("Return");
    await until("queued again", () => all(".queue .qrow").length === 1);
    const sends = calls("send_prompt");
    release();
    await until("sent after the turn", () => calls("send_prompt") === sends + 1 && !q(".queue"));
    document.title = "WEBKIT PASS queue";
    return;
  }
  if (target === "slash") {
    // Edgemate's own command: a local card, the editor keeps the focus, nothing is sent.
    const sends = calls("send_prompt");
    box.focus();
    type(box, "/usage");
    await wait(80);
    key("Escape"); // the suggestions
    await until("suggestions closed", () => !q(".ac"));
    key("Return");
    await until("card", () => q(".cmdcard"));
    { const log = q(".chat"); if (log.scrollHeight - log.scrollTop - log.clientHeight > 4) throw Error("the card is not in view"); }
    if (document.activeElement !== box) throw Error("the card took the focus");
    if (calls("send_prompt") !== sends) throw Error("/usage was sent");
    // Closing the card from its focused close button: the focus goes to the editor first.
    const x = q(".cmdcard .cx");
    x.focus();
    key("Return");
    await until("card closed", () => !q(".cmdcard"));
    if (document.activeElement !== box) throw Error("focus was lost when the card went away");
    // A TUI-only command opens the agent's CLI in a terminal and sends nothing.
    type(box, "/config");
    await wait(80);
    key("Escape");
    await until("suggestions closed again", () => !q(".ac"));
    key("Return");
    await until("terminal opened", () => calls("open_cli_terminal") === 1);
    if (calls("send_prompt") !== sends) throw Error("/config was sent");
    // An unknown token: a bar, the draft kept; its buttons leave no caret behind.
    type(box, "/nope");
    await wait(80);
    key("Escape");
    await until("suggestions closed a third time", () => !q(".ac"));
    key("Return");
    await until("unknown bar", () => q(".unknowncmd"));
    if (box.value !== "/nope") throw Error("the draft changed");
    for (const b of all(".unknowncmd .qa")) if (b.getBoundingClientRect().height > 30) throw Error("a bar button wraps: " + b.textContent);
    if (q(".cmdcard")) throw Error("a card is left");
    await press("send as message", q(".unknowncmd .uc-send"), () => !q(".unknowncmd") && calls("send_prompt") === sends + 1);
    const anchor = getSelection().anchorNode;
    if (anchor && (anchor.nodeType === 1 ? anchor : anchor.parentElement)?.closest(".unknowncmd")) throw Error("a caret was left in the bar");
    document.title = "WEBKIT PASS slash";
    return;
  }
  if (target === "details") {
    // A finished answer shows how long it ran; its tool calls stay folded until pressed.
    await until("time label", () => /Đã làm trong \d+s/.test(q(".msg.ai .turn")?.textContent || ""));
    if (q(".calls")) throw Error("details open by themselves");
    const btn = q("button.act");
    if (!btn || btn.getAttribute("aria-expanded") !== "false") throw Error("no folded summary");
    await press("open details", btn, () => q(".calls .call") && btn.getAttribute("aria-expanded") === "true");
    // One line per call: what it did, then the command or the tool's argument.
    const titles = [...all(".calls .call:not(.task) .ch")].map(e => [...e.querySelectorAll(".cv, .cn")].map(x => x.textContent).join(" "));
    if (titles.join("|") !== "Chạy npm test|Skill brainstorming") throw Error("calls: " + titles);
    for (const ch of all(".calls .call:not(.task) .ch")) if (ch.getBoundingClientRect().height > 30) throw Error("a call takes more than one line");
    await press("open output", q(".calls .call button.ch:not(:disabled)"), () => q(".calls pre")?.textContent === "3 passed");
    const row = q(".calls .call").getBoundingClientRect();
    if (row.right > innerWidth || row.left < 0) throw Error("a call overflows the dock");
    type(box, "still typing");
    // The focus sits on a call that the fold removes: it must land on the summary, not vanish.
    q(".calls .call button.ch").focus();
    await press("close details", btn, () => !q(".calls") && btn.getAttribute("aria-expanded") === "false");
    if (document.activeElement !== btn) throw Error("focus was lost when the list folded");
    if (box.value !== "still typing") throw Error("the draft changed");
    // The subagent and the plan are in the details; the background command shows above the composer.
    await press("open again", btn, () => q(".calls"));
    const sects = [...all(".msg.ai .sect")].map(e => e.textContent).join("|");
    if (!sects.includes("Kế hoạch") || !sects.includes("Subagent") || !sects.includes("Tác vụ nền")) throw Error("sections: " + sects);
    if (!q(".bgtasks") || !q(".bgtasks").textContent.includes("Sleep 25")) throw Error("no background task shown");
    for (const el of all(".msg.ai .call, .bgtasks")) { const r = el.getBoundingClientRect(); if (r.right > innerWidth + 1 || r.left < 0) throw Error("overflow: " + el.className); }
    // The command ends after the answer and the agent continues by itself: a new answer, marked.
    const conv = calls("send_prompt") && window.__lastConv;
    emit("agent-event", { conv_id: window.__lastConv, type: "task", id: "b1", kind: "shell", title: "Sleep 25 then echo", background: true, state: "done", detail: "BG_DONE" });
    emit("agent-event", { conv_id: window.__lastConv, type: "auto_turn" });
    emit("agent-event", { conv_id: window.__lastConv, type: "notice", code: "background_turn" });
    emit("agent-event", { conv_id: window.__lastConv, type: "text_delta", text: "Background finished." });
    emit("agent-event", { conv_id: window.__lastConv, type: "turn_end", stop_reason: "end_turn" });
    await until("agent-started answer", () => !q(".bgtasks") && all(".msg.ai").length >= 2 && [...all(".msg.ai")].at(-1).textContent.includes("Background finished.") && [...all(".notice")].some(n => n.textContent.includes("tác vụ nền")));
    await press("close again", btn, () => !q(".msg.ai .calls"));
    // A folder dropped on the dock is mentioned in the draft, not attached as an image.
    emit("files-dropping", { id: 99, count: 1 });
    await until("folder mention", () => box.value === 'still typing @"my dir/" ');
    if (all(".atts .att").length) throw Error("a folder became an attachment");
    document.title = "WEBKIT PASS details";
    return;
  }
  if (target === "actions") {
    type(box,"draft B");
    await press("history", q(".history-toggle"), () => q(".hist input"));
    type(q(".hist input"),"A");
    await until("filter", () => q(".hist .title")?.textContent === "A" && !q(".hist .foot"));
    await press("ask",q(".hist .del"),() => q(".hist .confirm"));
    key("Escape");
    await until("cancel", () => !q(".hist"));
    await press("reopen",q(".history-toggle"),() => q(".hist .del:not(.confirm)"));
    await press("ask again",q(".hist .del"),() => q(".hist .confirm"));
    await press("delete",q(".hist .confirm"),() => !q(".hist .row"));
    assertFiltered(q,calls);
    key("Escape");
    await until("chat", () => !q(".hist"));
    const original = Object.getOwnPropertyDescriptor(navigator,"clipboard");
    let copied;
    try {
      Object.defineProperty(navigator,"clipboard",{configurable:true,value:{writeText:async text => copied=text}});
      getSelection().selectAllChildren(q(".md code"));
      await press("copy",q(".md .copy"),() => copied?.includes("example"));
      getSelection().removeAllRanges();
      box.focus();
      const paste = new Event("paste",{bubbles:true,cancelable:true});
      Object.defineProperty(paste,"clipboardData",{value:{getData:() => copied,files:[],items:[]}});
      if (!box.dispatchEvent(paste)) throw Error("text paste blocked");
      type(box,box.value+copied);
      if (!box.value.includes("example")) throw Error("paste");
      emit("files-dropping",{id:1,count:1});
      await until("drop",() => q(".att img")?.naturalWidth && box.value.split("[Image #").length === 2);
      await press("remove", q(".att .rm"), () => !q(".att") && !box.value.includes("[Image #"));
    } finally {
      if (original) Object.defineProperty(navigator,"clipboard",original);
      else delete navigator.clipboard;
    }
    document.title = "WEBKIT PASS actions";
    return;
  }
  if (target === "preview") {
    await press("history", q(".history-toggle"), () => all(".hist .open").length === 2);
    await press("saved chat", all(".hist .open")[1], () => q(".ai")?.textContent.includes("Earlier answer") && document.activeElement === box);
    box.value = "Draft ";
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
    box.value = "Draft";
    box.dispatchEvent(new Event("input", { bubbles: true }));
    for (let i = 0; i < 10; i++) {
      const old = i % 2 === 0;
      await press("history", q(".history-toggle"), () => q(".hist input") === document.activeElement && all(".hist .open").length === 2);
      await press("switch chat " + i, all(".hist .open")[old ? 1 : 0], () =>
        !q(".hist") && q(".ai")?.textContent.includes(old ? "Earlier answer" : "Hello") &&
        document.activeElement === box && box.value === (old ? "" : "Draft"));
    }
    // A clicked notification: Settings goes with the focus inside it, and the chat is there.
    emit("open-settings");
    await until("settings", () => q(".settings"));
    q(".sw.notifications").focus();
    emit("open-chat", "old");
    await until("the notification's chat", () => !q(".settings") && q(".ai")?.textContent.includes("Earlier answer") && document.activeElement === box);
    await press("history over the chat", q(".history-toggle"), () => q(".hist input") === document.activeElement);
    emit("open-chat", "old");
    await until("history gone, same chat", () => !q(".hist") && document.activeElement === box);
    // Over the collapsed rail, which holds the focus: the dock is shown whole, then the chat.
    const whole = innerWidth;
    await press("collapse", q(".collapse-toggle"), () => innerWidth === 52 && q(".rail"));
    q(".rail").focus();
    let lost = false;
    const watch = () => { if (document.activeElement === document.body) lost = true; };
    const seenFocus = setInterval(watch, 1);
    await window.__TAURI_INTERNALS__.invoke("set_dock_collapsed", { collapsed: false });
    emit("dock-shown");
    emit("open-chat", "old");
    await until("the chat over the rail", () => innerWidth === whole && !q(".rail") && document.activeElement === box);
    clearInterval(seenFocus);
    if (lost) throw Error("the focus was dropped when the rail went away");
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
      await press("history", q(".history-toggle"), () => q(".hist input") === document.activeElement);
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
      await press("settings", all(".menu button")[1], () => q(".settings") && document.activeElement === q(".settings"));
      if (q(".sback").matches(":focus-visible")) throw Error("the back button shows a focus ring after a mouse click");
      await press("provider", all(".stabs button")[1], () => q(".pcard"));
      await press("refresh", q(".prefresh"), () => q(".plogout"));
      await press("shortcuts", all(".stabs button")[2], () => q(".hkfield"));
      await press("record", q(".hkfield"), () => q(".hkfield.rec"));
      if (i === 0) {
        // A refused shortcut shows its reason: it must sit clear of the field and the row's rule.
        window.dispatchEvent(new KeyboardEvent("keydown", { key: "a", code: "KeyA", bubbles: true, cancelable: true }));
        await until("shortcut error", () => q(".hkerr"));
        const row = q(".hkfield").closest(".srow").getBoundingClientRect(), err = q(".hkerr").getBoundingClientRect(), fld = q(".hkfield").getBoundingClientRect();
        if (err.top < fld.bottom + 4) throw Error("error text touches the shortcut field");
        if (row.bottom - err.bottom < 8) throw Error("error text lies on the row's rule: " + Math.round(row.bottom - err.bottom) + "px");
        document.title = "SNAP ov-hotkey-error";
        await wait(300);
        await press("record again", q(".hkfield"), () => q(".hkfield.rec"));
      }
      key("Escape");
      await until("stop recording", () => !q(".hkfield.rec"));
      await press("back", q(".sback"), () => !q(".settings"));
    }
    if (!target || target === "quota") {
      box.focus();
      await press("quota picker", q(".qswitch"), () => all(".picker .ag").length === 3);
      if (q(".qmenu")) throw Error("old agent menu is back");
      await wait(350);
      // Same place and gap as the picker opened from the model button.
      const pk = q(".picker").getBoundingClientRect(), band = q(".qband").getBoundingClientRect(), comp = q(".comp").getBoundingClientRect();
      if (Math.abs(pk.left - comp.left) > 1 || Math.abs(pk.width - comp.width) > 1 || Math.abs(band.top - pk.bottom - 8) > 1)
        throw Error("picker not aligned with the composer above the quota band");
      document.title = "SNAP picker-banner";
      await wait(250);
      key("Escape");
      await until("close quota picker", () => !q(".picker") && document.activeElement === box);
    }
  }
  if (!target || target === "dismiss") {
    box.focus();
    await press("dismiss quota", q(".qx"), () => !q(".qband"));
  }
  if (!target || target === "new") {
    box.focus();
    await press("new chat", all(".head > button.ib")[1], () => !q(".ai"));
    await reply();
    await press("context", q(".ring"), () => q(".rnew"));
    await press("context new chat", q(".rnew"), () => !q(".ai"));
  }
  document.title = "WEBKIT PASS post-reply mouse focus";
};
async function assertStreaming(q, calls) {
  if (!q(".model-chip").disabled) throw Error("picker enabled mid-turn")
  if (q(".picker") || calls("switch_agent") !== 0 || calls("send_prompt") !== 1) throw Error("extra switch or send")
}
function assertFiltered(q, calls) {
  if (calls("delete_conversation") !== 1 || calls("delete_all_conversations")) throw Error("wrong deletion")
  if (q(".hist .row") || q("textarea").value !== "draft B") throw Error("filter or draft changed")
}
