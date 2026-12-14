<script lang="ts">
  import { onMount } from "svelte";
  import Message from "./Message.svelte";
  import Composer from "./Composer.svelte";
  import { detectLanguage, t, type Lang, type MsgKey } from "$lib/i18n";
  import { summarizeActivity } from "$lib/activity";
  import { applyEvent, canChangeFolder, canStartNewChat, createChat, revertLastTurn, userMessage, type AgentEvent, type ChatState } from "$lib/chatStore";
  import { createFrameBatcher } from "$lib/markdown";
  import * as api from "$lib/api";

  let lang = $state<Lang>(detectLanguage(navigator.language));
  let cfg = $state<api.AppConfig | null>(null);
  let bg = $state<string | null>(null);
  let toast = $state<string | null>(null);
  let menuOpen = $state(false);
  let hotkeyWarn = $state<string | null>(null);
  let folder = $state<string | null>(null);
  let chat = $state<ChatState>(createChat(crypto.randomUUID()));
  let composer: Composer;
  let chatEl: HTMLDivElement;

  // Plan 1 runs only agy; other agents arrive with plan 2.
  const agentName = "Antigravity";
  const folderLabel = $derived(folder ? folder.split("/").filter(Boolean).pop() ?? folder : t("folderDefault", lang));

  // Apply streamed events at most once per animation frame (long answers stay smooth).
  const enqueue = createFrameBatcher<AgentEvent>((events) => {
    let s = chat;
    for (const e of events) s = applyEvent(s, e);
    chat = s;
    queueMicrotask(() => chatEl && (chatEl.scrollTop = chatEl.scrollHeight));
  });

  function showToast(msg: string, ms = 6000) { toast = msg; setTimeout(() => (toast = null), ms); }
  // Refresh the glass on show and whenever the desktop wallpaper changes; ignore stale results.
  // A wallpaper change while hidden keeps the old glass (the next show rebuilds it).
  let glassReq = 0;
  async function refreshGlass(keepOnFail = false) {
    const id = ++glassReq;
    const v = await api.glassBackground().catch(() => null);
    if (id === glassReq && (v || !keepOnFail)) bg = v;
  }

  onMount(() => {
    const un: Promise<() => void>[] = [];
    api.getConfig().then((c) => { cfg = c; if (c.language !== "system") lang = c.language; }).catch(() => {});
    // Kept until dismissed: the dock may first be opened from the tray long after startup.
    api.hotkeyError().then((m) => { if (m) hotkeyWarn = m; }).catch(() => {});
    un.push(api.onDockShown(() => { refreshGlass(); composer?.focus(); }));
    un.push(api.onWallpaperChanged(() => refreshGlass(true)));
    un.push(api.onAgentEvent(enqueue));
    un.push(api.onOpenSettings(() => openSettings()));
    un.push(api.onHotkeyError((m) => (hotkeyWarn = m)));
    const esc = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      if (menuOpen) { menuOpen = false; return; }
      api.hideDock().catch((err) => showToast(String(err)));
    };
    window.addEventListener("keydown", esc);
    // Clicking into the dock must give it the keyboard (the WM will not do it for a dock window).
    const grabFocus = () => { if (!document.hasFocus()) api.focusDock().catch(() => {}); };
    window.addEventListener("pointerdown", grabFocus, true);
    return () => { window.removeEventListener("pointerdown", grabFocus, true); window.removeEventListener("keydown", esc); un.forEach((p) => p.then((f) => f())); };
  });

  function newChat() {
    if (!canStartNewChat(chat)) { showToast(t("newChatBlocked", lang), 3000); return; }
    chat = createChat(crypto.randomUUID());
    folder = null;
    composer?.focus();
  }
  function send(text: string) {
    chat = userMessage(chat, text);
    const convId = chat.convId;
    api.sendPrompt(convId, "agy", text, folder).catch((err) => {
      if (chat.convId !== convId) return;
      if (String(err).includes("busy")) {
        chat = revertLastTurn(chat);
        composer?.setText(text);
        showToast(t("err_busy", lang), 3000);
      } else {
        enqueue({ type: "error", conv_id: convId, code: "start_failed" });
      }
    });
  }
  function stop() { api.cancelPrompt(chat.convId); }
  async function chooseFolder() {
    if (!canChangeFolder(chat)) return;
    const f = await api.pickFolder().catch(() => null);
    if (f && canChangeFolder(chat)) folder = f;
  }
  function openSettings() { menuOpen = false; showToast(t("settingsSoon", lang, { hotkey: cfg?.hotkey_toggle ?? "Ctrl+Alt+A" })); }
  async function copyHint(h: string) {
    try { await navigator.clipboard.writeText(h); showToast(t("copied", lang), 1200); } catch { showToast(t("copyFailed", lang), 2000); }
  }
</script>

<div class="dock" style={bg ? `background-image:url(${bg})` : ""}>
  <div class="head">
    <div class="ctitle">{chat.messages[0]?.text.slice(0, 42) ?? t("newChat", lang)}</div>
    <button class="ib" type="button" title={canStartNewChat(chat) ? t("newChat", lang) : t("newChatBlocked", lang)} aria-label={t("newChat", lang)} disabled={!canStartNewChat(chat)} onclick={newChat}>
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M12 5v14M5 12h14"/></svg>
    </button>
    <div class="menuwrap">
      <button class="ib" type="button" title={t("menu", lang)} aria-label={t("menu", lang)} aria-expanded={menuOpen} onclick={() => (menuOpen = !menuOpen)}>
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z"/></svg>
      </button>
      {#if menuOpen}
        <div class="menu" role="menu">
          <button type="button" role="menuitem" onclick={() => { menuOpen = false; api.hideDock(); }}>{t("hideDock", lang)} <small>{cfg?.hotkey_toggle ?? "Ctrl+Alt+A"}</small></button>
          <button type="button" role="menuitem" onclick={openSettings}>{t("settings", lang)}</button>
          <button type="button" role="menuitem" onclick={() => api.quitApp()}>{t("quit", lang)}</button>
        </div>
      {/if}
    </div>
  </div>
  {#if hotkeyWarn}
    <div class="toast persist">
      <span>{t("hotkeyError", lang, { message: hotkeyWarn })}</span>
      <button type="button" class="ib sm" aria-label={t("dismiss", lang)} onclick={() => (hotkeyWarn = null)}>✕</button>
    </div>
  {:else if toast}<div class="toast">{toast}</div>{/if}
  <div class="chat" bind:this={chatEl}>
    {#if chat.messages.length === 0}
      <div class="empty">{t("newChatWith", lang, { agent: agentName })}</div>
    {/if}
    {#each chat.messages as m, i (i)}
      <Message role={m.role} text={m.text} {agentName} {lang} activity={summarizeActivity(m.tools)} running={chat.running && i === chat.messages.length - 1} />
    {/each}
    {#if chat.error}
      <div class="err">
        <div>{t(`err_${chat.error.code}` as MsgKey, lang)}</div>
        {#if chat.error.hint}
          <div style="margin-top:6px">{t("runThis", lang)}</div>
          <button type="button" class="hintcmd" title={t("copy", lang)} onclick={() => copyHint(chat.error!.hint!)}><code>{chat.error.hint}</code></button>
        {/if}
      </div>
    {/if}
  </div>
  <Composer bind:this={composer} {lang} {agentName} {folderLabel} folderLocked={!canChangeFolder(chat)} running={chat.running} onsend={send} onstop={stop} onfolder={chooseFolder} />
</div>
