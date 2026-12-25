// Injected only in the isolated GTK test view. No IPC reaches the user's app.
(() => {
  const callbacks = [], events = {}, widths = [], switches = [];
  const keys = { toggle: "Ctrl+Alt+A", new_chat: "Ctrl+N", model: "Ctrl+Shift+M" };
  const config = {
    language: window.testLang ?? "vi", default_agent: window.focusCase === "install" ? "agy" : "codex", last_agent: window.focusCase === "install" ? "agy" : "codex", default_cwd: "/mock",
    dock_width: 420, choices: {}, show_quota: true, glass_opacity: 100, autostart: false, auto_update_check: true, notifications: true, mac_push_windows: true, permissions: { claude: "full", codex: "full", agy: "full" },
    hotkey_toggle: keys.toggle, hotkey_new_chat: keys.new_chat, hotkey_model: keys.model,
  };
  // `install`: Antigravity is not installed (its install page is a long URL), Claude needs a manual sign-in, Codex works.
  const installProvider = agent => ({ agent, auth_status: agent === "agy" ? "not_found" : agent === "claude" ? "signed_out" : "signed_in",
    version: agent === "agy" ? null : "1.0.0", plan: null, login: agent === "claude" ? "manual_required" : "idle" });
  const efforts = ["low", "medium", "high", "xhigh", "max", "ultra"];
  const models = [
    { id: "mock", name: "Sonnet 4.6", default_effort: "medium", efforts },
    { id: "other", name: "Very long model name with an extended context window", default_effort: "medium", efforts },
    ...Array.from({ length: 6 }, (_, i) => ({ id: "extra" + i, name: "Model " + (i + 3), efforts })),
  ];
  const now = Math.floor(Date.now() / 1000);
  const quotas = ["codex", "claude"].map(agent => ({
    agent, plan: "pro", fetched_at: now, source: "live", exhausted: false, warning: false,
    windows: ["five_hour", "seven_day"].map((kind, i) => ({
      id: kind, kind, used_percent: (agent === "codex" ? [93, 34] : [42, 18])[i],
      window_mins: i ? 10080 : 300, bucket_name: null, status: "ok", expired: false,
      resets_at: now + (i ? 259200 : 6000),
    })),
  }));
  // agy reports a group per model family (`agy usage`).
  quotas.push({ agent: "agy", plan: null, fetched_at: now, source: "live", exhausted: false, warning: false,
    windows: [["gemini-5h", "Gemini Models", 300, 16], ["gemini-weekly", "Gemini Models", 10080, 6], ["3p-5h", "Claude and GPT models", 300, 0]].map(([id, group, mins, used]) => ({
      id, kind: mins === 300 ? "five_hour" : "seven_day", used_percent: used, window_mins: mins, bucket_name: group, status: "ok", expired: false, resets_at: now + 6000,
    })) });
  function emit(event, payload) {
    for (const id of events[event] || []) callbacks[id]?.({ event, id, payload });
  }
  const counts = new Map(), calls = cmd => counts.get(cmd) ?? 0;
  const strict = ["actions","stream"].includes(window.focusCase);
  let held, finishFolder, deleted = false;
  const deferReply = () => {
    let release;
    held = new Promise(resolve => release = resolve);
    return release;
  };
  window.__TAURI_INTERNALS__ = {
    transformCallback(fn) { return callbacks.push(fn) - 1; },
    unregisterCallback(id) { delete callbacks[id]; },
    async invoke(cmd, args) {
      counts.set(cmd,calls(cmd)+1);
      switch (cmd) {
        case "plugin:event|listen":
          (events[args.event] ??= []).push(args.handler);
          return args.handler;
        case "begin_recovery": return {epoch:1,snapshot:null};
        case "save_recovery": return true;
        case "recovery_ready": return;
        case "get_config": return { ...config };
        case "set_config": return { ...Object.assign(config, args.cfg) };
        case "set_agent_choice": case "set_last_agent": return { ...config, last_agent: args.agent };
        case "set_dock_width": widths.push([args.width, args.commit]); return args.width;
        case "default_hotkeys": return keys;
        case "dock_visible": return true;
        case "dock_bounds": return { min_width: 320, max_width: 960 };
        // `welcome`: a first launch with no agent CLI. Like Rust, the snapshot is "loading" and the
        // start-up reads arrive as events (sent by the case); "Check again" then finds Codex. `startfallback` uses the same loading snapshot.
        case "provider_status": return window.focusCase === "install" ? ["agy", "codex", "claude"].map(installProvider) : ["welcome", "startfallback"].includes(window.focusCase)
          ? ["agy", "codex", "claude"].map(agent => ({ agent, auth_status: "loading", version: null, plan: null, login: "idle" })) : ["agy", "codex", "claude"].map(agent => ({ agent, auth_status: "signed_in", version: "1.0", plan: null, login: "idle" }));
        case "list_conversations": return strict && !deleted && !args.offset && "A".includes(args.query)
          ? [{id:"a",title:"A",agent:"codex",updated_at:Date.now()}] : [];
        case "delete_conversation": deleted = true; emit("conversation-deleted",{id:args.id,rev:1}); return;
        case "load_conversation": return {id:args.id,folder:"/mock",choice:{agent:"codex"},running:false,
          messages:[{seq:1,role:"user",text:"A",images:[],tools:[]},{seq:2,role:"assistant",agent:"codex",text:"answer",images:[],tools:[]}]};
        case "pick_folder": return calls(cmd) === 1 ? "/mock/picked" : calls(cmd) === 2 ? null : new Promise(r => finishFolder = r);
        case "import_drop": return args.id === 99 ? {files:[{path:null,url:null,error:null,reference:{path:"/mock/my dir",dir:true}}],overflow:0} : {files:[{path:"/mock/file.png",url:window.previewImage}],overflow:0};
        case "save_attachment": return "/mock/file.png";
        case "install_hint": return args.agent === "agy" ? { command: null, url: "https://antigravity.google/product/antigravity-cli" }
          : { command: args.agent === "codex" ? "npm install -g @openai/codex" : "npm install -g @anthropic-ai/claude-code", url: null };
        case "open_conversation": case "hotkey_error": case "glass_mode": case "glass_background":
        case "set_choice": case "focus_dock": case "plugin:event|unlisten": return null;
        case "set_dock_collapsed": {
          // Like the native command: it answers once the window really has its new width.
          window.dockBase ??= innerWidth;
          const target = args.collapsed ? 52 : window.dockBase;
          document.title = "RESIZE " + target;
          const deadline = performance.now() + 3000;
          while (innerWidth !== target && performance.now() < deadline) await new Promise(resolve => setTimeout(resolve, 10));
          return target;
        }
        case "dock_collapsed": return false;
        case "quota_states": return quotas;
        case "update_state": return { state: "idle" };
        case "check_update": return { state: "up_to_date" };
        case "mac_push_status": return "unsupported";
        case "open_accessibility_settings": return null;
        case "install_update": return;
        case "refresh_quota": return quotas.find(q => q.agent === args.agent);
        case "refresh_provider": return window.focusCase === "install" ? installProvider(args.agent) : window.focusCase === "welcome"
          ? { agent: args.agent, auth_status: args.agent === "codex" ? "signed_in" : "not_found", version: args.agent === "codex" ? "0.50.0" : null, plan: null, login: "idle" }
          : { agent: args.agent, auth_status: "signed_in", login: "idle" };
        case "refresh_catalog":
          if (window.focusCase === "welcome" && args.agent === "codex")
            setTimeout(() => emit("catalog-updated", { agent: "codex", status: "ready", models, skills: [], commands: [], cwd: args.cwd, fetched_at: 2 }), 0);
          return;
        case "context_of": return { used: 142000, window: 272000, compacted: false, at: Date.now(), agent: args.agent };
        case "agent_catalog": if (window.focusCase === "install" && args.agent !== "codex") return {
          agent: args.agent, status: args.agent === "agy" ? "not_found" : "signed_out", models: [], skills: [], commands: [], cwd: config.default_cwd, fetched_at: 1,
        };
        return window.focusCase === "welcome" ? {
          agent: args.agent, status: "not_found", models: [], skills: [], commands: [], cwd: config.default_cwd, fetched_at: 1,
        } : {
          agent: args.agent, status: "ready", models,
          skills: [], commands: [], cwd: config.default_cwd, fetched_at: 1,
        };
        case "switch_agent": switches.push(args.choice.agent); return;
        case "steer_prompt": return;
        case "open_cli_terminal": return;
        case "answer_approval": return;
        case "pending_approvals": return [];
        case "set_permission": config.permissions = { ...config.permissions, [args.agent]: args.mode }; return config;
        case "send_prompt":
          window.__lastConv = args.convId;
          setTimeout(async () => {
            emit("agent-event", { conv_id: args.convId, type: "thinking" });
            emit("agent-event", { conv_id: args.convId, type: "tool", call_id: "t1", kind: "command", title: "npm test" });
            emit("agent-event", { conv_id: args.convId, type: "tool_done", call_id: "t1", output: "3 passed", exit_code: 0, ok: true });
            emit("agent-event", { conv_id: args.convId, type: "tool", call_id: "t2", kind: "other", title: "Skill: brainstorming" });
            if (window.focusCase === "details") {
              const task = (id, kind, title, background, state, detail = null) => emit("agent-event", { conv_id: args.convId, type: "task", id, kind, title, background, state, detail });
              task("a1", "subagent", "general-purpose: Count files", false, "running");
              task("a1", "subagent", "general-purpose: Count files", false, "done", "There are 0 files");
              task("b1", "shell", "Sleep 25 then echo", true, "running");
              emit("agent-event", { conv_id: args.convId, type: "plan", steps: [{ text: "Read", state: "done" }, { text: "Fix", state: "active" }] });
            }
            emit("agent-event", { conv_id: args.convId, type: "tool_done", call_id: "t2", output: "", exit_code: null, ok: true });
            if (strict) emit("agent-event",{conv_id:args.convId,type:"text_delta",text:"First\n\n```js\nexample\n```\n\n"});
            emit("agent-event", { conv_id: args.convId, type: "text_delta", text: "Hello there!\n\nHow can I help?" });
            await held;
            emit("agent-event", { conv_id: args.convId, type: "turn_end", stop_reason: "end_turn" });
          }, 50);
          return 1;
        default: if (strict) document.title = "WEBKIT FAIL unmocked " + cmd; return null;
      }
    },
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };

  const q = (selector) => document.querySelector(selector);
  const all = (selector) => document.querySelectorAll(selector);
  async function until(description, check) {
    const deadline = performance.now() + 4000;
    do {
      if (check()) return;
      await new Promise(resolve => setTimeout(resolve, 25));
    } while (performance.now() < deadline);
    throw Error(description);
  }

  async function settings() {
    emit("open-settings");
    await until("General controls", () => q(".dwidth") && all(".swtrack").length === 4 && q(".checknow"));
    { const b = q(".checknow").getBoundingClientRect();
      if (b.height > 34 || b.right > innerWidth + 1) throw Error("Check now wraps or overflows"); }
    const toggle = q(".showquota");
    const track = toggle.nextElementSibling;
    const color = getComputedStyle(track).backgroundColor;
    toggle.click();
    await until("quota switch did not change", () =>
      !config.show_quota && !toggle.checked && getComputedStyle(track).backgroundColor !== color);
    toggle.click();
    await until("quota switch did not reset", () => config.show_quota && toggle.checked);
    const slider = q(".dwidth");
    slider.value = "480";
    for (const event of ["input", "change"]) slider.dispatchEvent(new Event(event, { bubbles: true }));
    await until("width preview and commit", () => JSON.stringify(widths) === "[[480,false],[480,true]]");
    all(".stabs button")[1].click();
    await until("provider cards", () => all(".pcard").length === 3);
    all(".stabs button")[2].click();
    await until("shortcut fields", () => all(".hkfield").length === 3);
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
    await until("Escape did not close Settings", () => !q(".settings"));
  }

  let clickId = 0;
  function click(el) {
    const r = el.getBoundingClientRect();
    document.title = ["CLICK", Math.round(r.x + r.width / 2), Math.round(r.y + r.height / 2), ++clickId].join(" ");
  }
  /** A real double-click (two X button presses 180 ms apart, the pointer still) at a point of the page. */
  function dblclickAt(x, y) {
    document.title = ["DBLCLICK", Math.round(x), Math.round(y), ++clickId].join(" ");
  }

  async function snapshot(name) {
    await new Promise(resolve => setTimeout(resolve, 350));
    const panel = q(name.startsWith("picker") ? ".picker" : ".rpop");
    const rect = panel.getBoundingClientRect();
    const composer = q(".comp").getBoundingClientRect();
    const top = q(".qband")?.getBoundingClientRect().top ?? composer.top;
    if (Math.abs(rect.width - composer.width) > 1 || Math.abs(rect.left - composer.left) > 1 ||
        Math.abs(top - rect.bottom - 8) > 1 || rect.top < 0 || panel.scrollWidth > panel.clientWidth)
      throw Error(name + " popover overlaps the footer or overflows");
    document.title = "SNAP " + name;
    await new Promise(resolve => setTimeout(resolve, 200));
  }

  async function checkToolbar() {
    const originalWidth = innerWidth;
    for (const width of [320, 397, 420, 540, 800, originalWidth]) {
      document.title = "RESIZE " + width;
      await until("dock width " + width, () => innerWidth === width);
      await new Promise(resolve => setTimeout(resolve, 120));
      const bar = q(".crow");
      const folder = q(".fname");
      if (bar.scrollWidth > bar.clientWidth || q(".nm").scrollWidth > q(".nm").clientWidth ||
          q(".lv").scrollWidth > q(".lv").clientWidth || q(".send").getBoundingClientRect().right > bar.getBoundingClientRect().right + 1)
        throw Error("composer controls clipped at " + width);
      if (folder.clientWidth && folder.getBoundingClientRect().right > folder.closest("button").getBoundingClientRect().right + 1)
        throw Error("folder label outside button at " + width);
      if (width >= 540 && !folder.clientWidth) throw Error("folder name missing at " + width);
      document.title = "SNAP toolbar-" + width;
      await new Promise(resolve => setTimeout(resolve, 60));
    }
  }

  async function run() {
    await until("dock ready", () => q("textarea") && events["open-settings"] && !q(".dock.away"));
    if (window.auditLong) return window.auditLong({ q, all, until, click, emit });
    if (window.auditFocus) return window.auditFocus({ q, all, until, click, dblclickAt, emit, calls, deferReply, finishFolder: path => finishFolder(path) });
    if (window.auditRecovery) return window.auditRecovery({ q, all, until, click, emit });
    if (window.auditStress) return window.auditStress({ q, all, until, click, emit, calls });
    await settings();
    await checkToolbar();
    const box = q("textarea");
    box.focus();
    for (let i = 0; i < 30; i++) {
      if (i < 8) {
        const log = q(".chat");
        // From the 7th message on the reader is far up the transcript when sending.
        if (i >= 6) {
          if (log.scrollHeight < log.clientHeight + 200) throw Error("the transcript is too short to test sending from far up");
          log.scrollTop = 0;
        }
        box.value = "Test " + i;
        box.dispatchEvent(new Event("input", { bubbles: true }));
        box.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
        await until("mock reply " + i, () => all(".ai")[i]?.textContent.includes("Hello") && !q(".chipbtn").disabled);
        await new Promise(resolve => setTimeout(resolve, 150));
        if (log.scrollHeight - log.scrollTop - log.clientHeight > 4) throw Error("the new message and its reply are not in view after sending (" + i + ")");
      }
      const ring = q(".rings .ring");
      click(ring);
      await until("context open " + i, () => q(".rpop .rmain"));
      if (document.activeElement !== box) throw Error("context took focus");
      if (i === 0) await snapshot("context");
      click(ring);
      await until("context close " + i, () => !q(".rpop"));
      if (i === 0) {
        const quota = all(".rings .ring")[1];
        click(quota);
        await until("quota rows", () => all(".rwin").length === 2);
        // Every bar is as long as the others: the windows' full-width bars, and the other agents' bars.
        for (const sel of [".rwin .rbar", ".rother .rbar"]) {
          const widths = [...all(sel)].map(b => Math.round(b.getBoundingClientRect().width));
          if (widths.length < 2 || widths.some(w => w !== widths[0]) || widths[0] < 40) throw Error("quota bars missing or of different lengths " + sel + ": " + widths.join(","));
        }
        // No label is cut: every window name in the other agents' rows shows whole.
        for (const l of all(".rother .rwn")) if (l.scrollWidth > l.clientWidth + 1) throw Error("a window label is cut: " + l.textContent);
        { const pop = q(".rpop").getBoundingClientRect(), bar = q(".rwin .rbar").getBoundingClientRect();
          if (bar.width < pop.width * 0.7) throw Error("a window bar is not full width: " + bar.width + " of " + pop.width); }
        await snapshot("quota");
        click(quota);
        await until("quota close", () => !q(".rpop"));
      }
      if (i === 2) {
        box.value = "One\nTwo\nThree\nFour";
        box.dispatchEvent(new Event("input", { bubbles: true }));
        await until("multiline composer", () => box.clientHeight > 70);
      }
      click(q(".chipbtn"));
      await until("agent picker", () => all(".picker .ag").length === 3);
      if (document.activeElement !== box) throw Error("picker took focus");
      if (i < 3) {
        await snapshot(["picker-banner", "picker", "picker-multiline"][i]);
        const levels = all(".eff button");
        if (levels.length !== efforts.length || levels[0].offsetTop !== levels[5].offsetTop)
          throw Error("thinking levels wrap onto a second line");
        // The label has its own line and the levels the full width under it (for every agent).
        { const label = q(".eff > span").getBoundingClientRect(), seg = q(".eff .seg").getBoundingClientRect(), eff = q(".eff").getBoundingClientRect();
          if (seg.top < label.bottom - 1 || seg.width < eff.width - 30) throw Error("thinking levels are not on their own full-width line"); }
        const list = q(".models").getBoundingClientRect();
        for (const item of all(".mo")) {
          const row = item.getBoundingClientRect();
          if (row.top < list.bottom && row.bottom > list.bottom + 1)
            throw Error("partial model at bottom of list");
        }
      }
      if (i === 2) {
        // agy (picked in the round before): its groups, each with equal full-width bars.
        click(q(".chipbtn"));
        await until("picker closed for agy quota", () => !q(".picker"));
        const quota = all(".rings .ring")[1];
        click(quota);
        await until("agy quota groups", () => all(".rpop .rgrp").length === 2);
        const widths = [...all(".rwin .rbar")].map(b => Math.round(b.getBoundingClientRect().width));
        if (widths.length !== 3 || widths.some(w => w !== widths[0])) throw Error("agy quota bars differ: " + widths.join(","));
        click(quota);
        await until("agy quota close", () => !q(".rpop"));
        click(q(".chipbtn"));
        await until("picker again", () => all(".picker .ag").length === 3);
      }
      const tab = all(".picker .ag")[[0, 2, 1][i % 3]];
      click(tab);
      await until("switch " + i, () => switches.length === i + 1 && tab.matches(".on"));
      if (getSelection().anchorNode === tab || switches[i] !== ["claude", "agy", "codex"][i % 3])
        throw Error("stale caret or wrong agent at " + i);
      // A switch draws nothing until a message goes to the new agent.
      if (all(".switchline").length !== Math.min(i, 7)) throw Error("a switch line before its message at " + i);
      await until("model list", () => all(".mo").length === models.length);
      const modelIndex = i === 29 ? 0 : i % 2;
      click(all(".mo")[modelIndex]);
      await until("model selection", () => !q(".picker"));
      if (modelIndex === 1) {
        const button = q(".model-chip");
        if (!button.title.includes(models[1].name) || button.scrollWidth > button.clientWidth ||
            q(".chiptext").scrollWidth > q(".chiptext").clientWidth)
          throw Error("long model overflows or lacks full title at " + innerWidth);
      }
      if (i === 2) {
        box.value = "";
        box.dispatchEvent(new Event("input", { bubbles: true }));
      }
      if (i % 3 === 2) {
        emit("dock-hidden");
        await until("hidden", () => q(".dock.away"));
        emit("dock-shown");
        await until("visible and focused", () => !q(".dock.away") && document.activeElement === box);
      }
    }
    // One "from → to" line before each of the 7 replies that came from another agent than the one
    // before; the 22 switches after the last reply draw none (nothing was sent), no boxed notice.
    if (all(".switchline").length !== 7 || all(".notice").length) throw Error("switch lines: " + all(".switchline").length + ", expected 7");
    if (all(".switchline .sw").length !== 14) throw Error("each switch line names both agents");
    if (all(".who img.agico").length !== 8) throw Error("each answer shows its agent icon");
    // A short sent message is as wide as its text, not the whole column.
    {
      const me = all(".msg.me")[0], row = me.closest(".merow").getBoundingClientRect(), r = me.getBoundingClientRect();
      if (r.width > row.width * 0.6) throw Error("a short sent message spans the column: " + r.width + " of " + row.width);
      if (Math.abs(r.right - row.right) > 1) throw Error("a sent message is not right-aligned: " + r.right + " vs " + row.right);
      const copy = me.closest(".merow").querySelector(".mecopy").getBoundingClientRect();
      if (copy.top < r.bottom - 1 || Math.abs(copy.right - (r.right - 2)) > 2) throw Error("the copy button is not under the message, right-aligned");
    }
    // Edgemate's own /usage: a local card, no message, nothing sent.
    {
      const before = calls("send_prompt"), msgs = all(".msg").length;
      box.value = "/usage";
      box.dispatchEvent(new Event("input", { bubbles: true }));
      await new Promise(resolve => setTimeout(resolve, 60));
      box.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
      box.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
      await until("usage card", () => q(".cmdcard"));
      if (calls("send_prompt") !== before || all(".msg").length !== msgs) throw Error("/usage added a message");
      click(q(".cmdcard .cx"));
      await until("usage card closed", () => !q(".cmdcard"));
    }
    for (const who of all(".who")) if (who.scrollWidth > who.clientWidth + 1) throw Error("answer label overflows at " + innerWidth);
    // A long chat should end above the floating editor, including when it grows.
    if (q(".qx")) click(q(".qx"));
    await until("no warning", () => !q(".qband"));
    await new Promise(resolve => setTimeout(resolve, 350));
    const chat = q(".chat");
    const editor = q(".comp");
    const last = chat.lastElementChild;
    const clear = () => editor.getBoundingClientRect().top - last.getBoundingClientRect().bottom >= 12;
    if (chat.scrollHeight <= chat.clientHeight || !clear()) throw Error("last line of the chat clipped");
    if (getComputedStyle(q(".dock-bottom")).backgroundColor !== "rgba(0, 0, 0, 0)") throw Error("opaque footer");
    if (!getComputedStyle(editor).backgroundColor.startsWith("rgba(255, 255, 255, 0.")) throw Error("missing glass on editor");
    // Compare the actual input pixels with and without the scrolled messages.
    async function checkGlass(name) {
      box.style.caretColor = "transparent";
      const r = editor.getBoundingClientRect();
      const bounds = [r.left + 20, r.top + 3, r.width - 40, r.height - 6].map(Math.round).join(" ");
      for (const stage of ["visible", "hidden"]) {
        chat.style.visibility = stage;
        await new Promise(resolve => setTimeout(resolve, 200));
        document.title = ["GLASS", stage, name, bounds].join(" ");
        await new Promise(resolve => setTimeout(resolve, 100));
      }
      chat.style.visibility = "";
      box.style.caretColor = "";
    }
    // Simulate the blue Linux wallpaper around the floating composer.
    q(".dock").style.backgroundImage = "linear-gradient(125deg, #091428 48%, #125da9 71%, #10162c 96%)";
    await new Promise(resolve => setTimeout(resolve, 180));
    document.title = "SNAP floating";
    await new Promise(resolve => setTimeout(resolve, 180));
    box.value = "One\nTwo\nThree\nFour\nFive";
    box.dispatchEvent(new Event("input", { bubbles: true }));
    await until("editor grows above last notice", () => box.clientHeight > 95 && clear());
    chat.scrollTop -= 215;
    await new Promise(resolve => setTimeout(resolve, 180));
    document.title = "SNAP scrolling";
    await new Promise(resolve => setTimeout(resolve, 180));
    await checkGlass("multiline");
    const reading = chat.scrollTop;
    box.value = "";
    box.dispatchEvent(new Event("input", { bubbles: true }));
    await until("editor shrinks", () => box.clientHeight < 70);
    await new Promise(resolve => setTimeout(resolve, 120));
    if (Math.abs(reading - chat.scrollTop) > 1) throw Error("reader lost scroll position");
    document.title = "SNAP single";
    await new Promise(resolve => setTimeout(resolve, 180));
    await checkGlass("normal");
    document.title = "WEBKIT PASS Settings, 8 replies, 30 context popovers, 30 agent/model selections, 10 hide/show events";
  }
  addEventListener("load", () => run().catch(error => { document.title = "WEBKIT FAIL " + error; }));
})();
