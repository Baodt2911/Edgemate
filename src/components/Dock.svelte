<script lang="ts">
  import { onMount } from "svelte";
  import Message from "./Message.svelte";
  import Composer from "./Composer.svelte";
  import { detectLanguage, t, type Lang } from "$lib/i18n";
  import { summarizeActivity } from "$lib/activity";
  import { applyEvent, canChangeFolder, createChat, userMessage, type AgentEvent, type ChatState } from "$lib/chatStore";
  import { createFrameBatcher } from "$lib/markdown";
  import * as api from "$lib/api";

  let lang = $state<Lang>(detectLanguage(navigator.language));
  let cfg = $state<api.AppConfig | null>(null);
  let bg = $state<string | null>(null);
  let toast = $state<string | null>(null);
  let menuOpen = $state(false);
  let folder = $state<string | null>(null);
  let chat = $state<ChatState>(createChat(crypto.randomUUID()));
  let composer: Composer;
  let chatEl: HTMLDivElement;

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
  // Refresh the glass on show and every 20 s while open (wallpaper may change); ignore stale results.
  let glassReq = 0;
  async function refreshGlass() {
    const id = ++glassReq;
    const v = await api.glassBackground().catch(() => null);
    if (id === glassReq) bg = v;
  }

  onMount(() => {
    const un: Promise<() => void>[] = [];
    api.getConfig().then((c) => { cfg = c; if (c.language !== "system") lang = c.language; }).catch(() => {});
    api.hotkeyError().then((m) => m && showToast(t("hotkeyError", lang, { message: m }))).catch(() => {});
    un.push(api.onDockShown(() => { refreshGlass(); composer?.focus(); }));
    un.push(api.onAgentEvent(enqueue));
    un.push(api.onOpenSettings(() => openSettings()));
    un.push(api.onHotkeyError((m) => showToast(t("hotkeyError", lang, { message: m }))));
    const esc = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      if (menuOpen) { menuOpen = false; return; }
      api.hideDock().catch((err) => showToast(String(err)));
    };
    window.addEventListener("keydown", esc);
    const glassTimer = setInterval(() => { if (document.visibilityState === "visible") refreshGlass(); }, 20000);
    return () => { clearInterval(glassTimer); window.removeEventListener("keydown", esc); un.forEach((p) => p.then((f) => f())); };
  });

  function newChat() { chat = createChat(crypto.randomUUID()); composer?.focus(); }
  function send(text: string) {
    chat = userMessage(chat, text);
    api.sendPrompt(chat.convId, cfg?.default_agent ?? "agy", text, folder).catch((err) => enqueue({ type: "error", conv_id: chat.convId, message: String(err) }));
  }
  function stop() { api.cancelPrompt(chat.convId); }
  async function chooseFolder() {
    if (!canChangeFolder(chat)) return;
    const f = await api.pickFolder().catch(() => null);
    if (f) folder = f;
  }
  function openSettings() { menuOpen = false; showToast(t("settingsSoon", lang, { hotkey: cfg?.hotkey_toggle ?? "Super+A" })); }
  function copyHint(h: string) { navigator.clipboard?.writeText(h); showToast(t("copied", lang), 1200); }
</script>

<div class="dock" style={bg ? `background-image:url(${bg})` : ""}>
  <div class="head">
    <div class="ctitle">{chat.messages[0]?.text.slice(0, 42) ?? t("newChat", lang)}</div>
    <button class="ib" type="button" title={t("newChat", lang)} aria-label={t("newChat", lang)} onclick={newChat}>
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M12 5v14M5 12h14"/></svg>
    </button>
    <div class="menuwrap">
      <button class="ib" type="button" title={t("menu", lang)} aria-label={t("menu", lang)} aria-expanded={menuOpen} onclick={() => (menuOpen = !menuOpen)}>
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z"/></svg>
      </button>
      {#if menuOpen}
        <div class="menu" role="menu">
          <button type="button" role="menuitem" onclick={() => { menuOpen = false; api.hideDock(); }}>{t("hideDock", lang)} <small>{cfg?.hotkey_toggle ?? "Super+A"}</small></button>
          <button type="button" role="menuitem" onclick={openSettings}>{t("settings", lang)}</button>
          <button type="button" role="menuitem" onclick={() => api.quitApp()}>{t("quit", lang)}</button>
        </div>
      {/if}
    </div>
  </div>
  {#if toast}<div class="toast">{toast}</div>{/if}
  <div class="chat" bind:this={chatEl}>
    {#if chat.messages.length === 0}
      <div class="empty">{t("newChatWith", lang, { agent: agentName })}</div>
    {/if}
    {#each chat.messages as m, i (i)}
      <Message role={m.role} text={m.text} {agentName} {lang} activity={summarizeActivity(m.tools)} running={chat.running && i === chat.messages.length - 1} />
    {/each}
    {#if chat.notice === "context_lost"}
      <div class="notice">{t("contextLost", lang)}</div>
    {/if}
    {#if chat.error}
      <div class="err">
        <div>{t("errorTitle", lang)}: {chat.error.message}</div>
        {#if chat.error.hint}
          <div style="margin-top:6px">{t("runThis", lang)}</div>
          <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
          <code title={t("copy", lang)} onclick={() => copyHint(chat.error!.hint!)}>{chat.error.hint}</code>
        {/if}
      </div>
    {/if}
  </div>
  <Composer bind:this={composer} {lang} {agentName} {folderLabel} folderLocked={!canChangeFolder(chat)} running={chat.running} onsend={send} onstop={stop} onfolder={chooseFolder} />
</div>
