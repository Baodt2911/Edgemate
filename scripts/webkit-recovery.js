function verifyRestored(q, counts) {
  if (q(".ctitle").textContent !== "Conversation A" || !q("textarea").value.includes("draft A")) throw Error("wrong draft")
  if (q(".att img")?.naturalWidth !== 128 || q(".lb,.hist,.picker")) throw Error("image or overlay")
  if (counts.send !== 0 || counts.cancel !== 0 || counts.ready !== 1) throw Error("replayed request")
  if (document.querySelectorAll(".ai").length !== 1) throw Error("duplicate reply")
}

// Phase 1 opens a running chat, types a draft and asks Python to kill the renderer. Phase 2 is
// the reloaded page: it restores from the snapshot Python kept, then the old turn ends.
(() => {
  const state = window.restoreState, second = !!state.snapshot;
  const counts = { send: state.send, cancel: state.cancel, ready: state.ready };
  const post = (message) => window.webkit.messageHandlers.restore.postMessage(JSON.stringify(message));
  const count = (cmd) => { counts[cmd]++; post({ type: "count", cmd }); };
  let ended = false, confirmed = null;
  const image = () => window.previewImage;
  const message = (seq, role, text) => ({ seq, role, text, agent: role === "user" ? null : "codex", status: "done", images: [], tools: [] });
  const ipc = window.__TAURI_INTERNALS__;
  const invoke = ipc.invoke.bind(ipc);
  ipc.invoke = async (cmd, args) => {
    switch (cmd) {
      case "begin_recovery": return { epoch: second ? 2 : 1, snapshot: state.snapshot };
      case "save_recovery": confirmed = args.snapshot; post({ type: "save", snapshot: args.snapshot }); return true;
      case "recovery_ready": count("ready"); return null;
      case "send_prompt": count("send"); return 1;
      case "cancel_prompt": count("cancel"); return null;
      case "list_conversations": return args.offset ? [] : [{ id: "a", title: "Conversation A", agent: "codex", updated_at: Date.now(), running: !ended, unread: false }];
      case "load_conversation": return { id: "a", folder: "/mock", running: !ended, turn: ended ? null : 1,
        choice: { agent: "codex", model: null, effort: null },
        messages: [message(1, "user", "Conversation A"), message(2, "assistant", ended ? "Answer done" : "Answering")] };
      case "import_drop": return { files: [{ path: "/mock/file.png", url: image() }], overflow: 0 };
      case "image_data": await new Promise((resolve) => setTimeout(resolve, 400)); return image();
      case "open_conversation": return null;
      default: return invoke(cmd, args);
    }
  };

  window.auditRecovery = async ({ q, until, click, emit }) => {
    const restored = () => q(".ctitle")?.textContent === "Conversation A" && q("textarea").value.includes("draft A") && q(".att img")?.naturalWidth > 0;
    if (!second) {
      click(q(".history-toggle"));
      await until("history", () => q(".hist .open"));
      click(q(".hist .open"));
      await until("running chat", () => !q(".hist") && q(".ai") && q(".model-chip").disabled);
      const box = q("textarea");
      box.value = "draft A ";
      box.dispatchEvent(new Event("input", { bubbles: true }));
      emit("files-dropping", { id: 1, count: 1 });
      await until("image", () => q(".att img")?.naturalWidth > 0);
      await until("snapshot confirmed", () => {
        const draft = confirmed?.drafts.find(([id]) => id === "a")?.[1];
        return confirmed?.active === "a" && draft?.text.includes("draft A") && draft.atts.length === 1;
      });
      post({ type: "ready-to-crash" });
      return;
    }
    await until("restored draft", () => restored() && counts.ready === 1);
    ended = true;
    emit("agent-event", { conv_id: "a", type: "turn_end", stop_reason: "end_turn" });
    await until("turn end", () => !q(".model-chip").disabled);
    await new Promise((resolve) => setTimeout(resolve, 300));
    verifyRestored(q, counts);
    document.title = "RESTORE PASS one renderer replaced, no request replayed";
  };
})();
