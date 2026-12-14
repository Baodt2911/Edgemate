<script lang="ts">
  import { onMount } from "svelte";
  import Message from "./Message.svelte";
  import Composer from "./Composer.svelte";
  import Lightbox from "./Lightbox.svelte";
  import { imagesInOrder, plainText, type Att } from "$lib/attachments";
  import { handBack } from "$lib/draft";
  import { detectLanguage, t, type Lang, type MsgKey } from "$lib/i18n";
  import { summarizeActivity } from "$lib/activity";
  import { applyEvent, canChangeFolder, chatFromStored, createChat, revertLastTurn, userMessage, type AgentEvent, type ChatState } from "$lib/chatStore";
  import { createFrameBatcher } from "$lib/markdown";
  import * as api from "$lib/api";
  import { createGlass } from "$lib/glass";
  import { whenSubscribed } from "$lib/ready";
  import Picker from "./Picker.svelte";
  import History from "./History.svelte";
  import { createDrafts, removeSummary, upsertSummary } from "$lib/conversations";
  import { agentMeta } from "$lib/agents";
  import { canSwitchAgent, chipLabel, imagesAllowed, resolveChoice, effortForModel, acceptCatalog, type Choice } from "$lib/picker";
  import { skillRefs } from "$lib/autocomplete";
  import { createTurnTracker } from "$lib/turns";

  let lang = $state<Lang>(detectLanguage(navigator.language));
  let cfg = $state<api.AppConfig | null>(null);
  let bg = $state<string | null>(null);
  let toast = $state<string | null>(null);
  let lightbox = $state<{ url: string; label: string } | null>(null);
  let catalogs = $state<Record<api.AgentKind, api.Catalog | null>>({ agy: null, codex: null, claude: null });
  let pickerOpen = $state(false);
  let dragging = $state(false);
  let agent = $state<api.AgentKind>("agy");
  /** The folder probes and @ search use: the chat's folder, else the default one. */
  const workDir = () => folder ?? cfg?.default_cwd ?? null;
  const keepCatalog = (c: api.Catalog) => {
    const kept = acceptCatalog(catalogs[c.agent], c, workDir());
    if (kept) catalogs[c.agent] = kept;
  };
  const loadCatalog = (a: api.AgentKind) => api.agentCatalog(a, workDir()).then(keepCatalog).catch(() => {});
  const catalog = $derived(catalogs[agent]);
  /** The model and level of the open conversation (null: the agent's saved default). */
  let convChoice = $state<Choice | null>(null);
  const choice = $derived<Choice | null>(resolveChoice(catalog, convChoice ?? cfg?.choices?.[agent] ?? null));
  // Saved conversations (☰), and what was typed in each one.
  let convs = $state<api.ConvSummary[]>([]);
  let historyOpen = $state(false);
  let histQuery = $state("");
  let histTimer: ReturnType<typeof setTimeout> | undefined;
  const drafts = createDrafts();
  const imageUrls = new Map<string, string>();
  let menuOpen = $state(false);
  let hotkeyWarn = $state<string | null>(null);
  let folder = $state<string | null>(null);
  let chat = $state<ChatState>(createChat(crypto.randomUUID()));
  let composer: Composer;
  // The running turn's id (from send); Stop quotes it so a late Stop never ends the next turn.
  const turns = createTurnTracker();
  // Until every listener is registered a reply could be missed, so sending waits for it.
  let ready = $state(false);
  // Content waits off to the side while hidden and slides in on show.
  let away = $state(true);
  let chatEl: HTMLDivElement;

  const meta = $derived(agentMeta(agent));
  const agentName = $derived(meta.name);
  const folderLabel = $derived(folder ? folder.split("/").filter(Boolean).pop() ?? folder : t("folderDefault", lang));

  // Apply streamed events at most once per animation frame (long answers stay smooth).
  const enqueue = createFrameBatcher<AgentEvent>((events) => {
    let s = chat;
    for (const e of events) s = applyEvent(s, e);
    chat = s;
    queueMicrotask(() => chatEl && (chatEl.scrollTop = chatEl.scrollHeight));
  });

  function showToast(msg: string, ms = 6000) { toast = msg; setTimeout(() => (toast = null), ms); }
  const glass = createGlass(api.glassBackground, (v) => (bg = v), api.dockVisible);
  let dockEl: HTMLDivElement;
  // Explicit keyframes: a CSS transition does not start when the "away" style was set while the
  // window was hidden (WebKit never computed it), so the entrance is driven by the Web Animations API.
  function slideIn() {
    const reduced = matchMedia("(prefers-reduced-motion: reduce)").matches;
    const from = reduced ? { opacity: 0 } : { opacity: 0, transform: "translateX(14px)" };
    const to = reduced ? { opacity: 1 } : { opacity: 1, transform: "translateX(0)" };
    for (const el of Array.from(dockEl?.children ?? [])) {
      (el as HTMLElement).animate([from, to], { duration: 260, easing: "cubic-bezier(.2,.8,.2,1)", fill: "backwards" });
    }
  }
  const onShown = () => { slideIn(); away = false; glass.refresh(); composer?.focus(); };

  onMount(() => {
    const un: Promise<() => void>[] = [];
    api.getConfig().then((c) => { cfg = c; agent = c.last_agent ?? "agy"; if (c.language !== "system") lang = c.language; }).catch(() => {});
    // Kept until dismissed: the dock may first be opened from the tray long after startup.
    api.hotkeyError().then((m) => { if (m) hotkeyWarn = m; }).catch(() => {});
    un.push(api.onDockShown(onShown));
    un.push(api.onDockHidden(() => (away = true)));
    un.push(api.onWallpaperChanged(() => glass.wallpaperChanged()));
    un.push(api.onAgentEvent(enqueue));
    un.push(api.onCatalogUpdated(keepCatalog));
    un.push(api.onConversationUpdated((s) => (convs = upsertSummary(convs, s))));
    un.push(api.onConversationDeleted((id) => {
      convs = removeSummary(convs, id);
      if (id === "*" || id === chat.convId) startFresh();
    }));
    refreshList();
    api.openConversation(null).catch(() => {});
    un.push(api.onFilesDropping((d) => (composer ? composer.dropStarted(d.id, d.count) : api.importDrop(d.id, 0).catch(() => {}))));
    un.push(api.onDragState((over) => (dragging = over)));
    for (const a of ["agy", "codex", "claude"] as const) loadCatalog(a);
    // (config arrives asynchronously; the default folder is resolved in Rust when none is given)
    un.push(api.onOpenSettings(() => openSettings()));
    un.push(api.onHotkeyError((m) => (hotkeyWarn = m)));
    whenSubscribed(un, api.dockVisible, onShown).finally(() => (ready = true));
    const esc = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      if (menuOpen) { menuOpen = false; return; }
      if (historyOpen) { historyOpen = false; return; }
      if (pickerOpen) { pickerOpen = false; return; }
      if (lightbox) return;
      api.hideDock().catch((err) => showToast(String(err)));
    };
    window.addEventListener("keydown", esc);
    // Clicking into the dock must give it the keyboard (the WM will not do it for a dock window).
    const grabFocus = () => { if (!document.hasFocus()) api.focusDock().catch(() => {}); };
    window.addEventListener("pointerdown", grabFocus, true);
    return () => { window.removeEventListener("pointerdown", grabFocus, true); window.removeEventListener("keydown", esc); un.forEach((p) => p.then((f) => f())); };
  });

  /** A new chat; the current one keeps running and stays in the list (☰). */
  function newChat() {
    if (composer) drafts.set(chat.convId, composer.draft());
    startFresh();
  }
  function startFresh() {
    chat = createChat(crypto.randomUUID());
    turns.reset();
    folder = null;
    convChoice = null;
    composer?.setDraft("", []);
    api.openConversation(null).catch(() => {});
    loadCatalog(agent); // back to the default folder's commands and skills
    composer?.focus();
  }
  function refreshList() {
    api.listConversations(histQuery, 0, 50).then((l) => (convs = l)).catch(() => {});
  }
  function moreList() {
    api.listConversations(histQuery, convs.length, 50).then((l) => {
      const have = new Set(convs.map((c) => c.id));
      convs = [...convs, ...l.filter((c) => !have.has(c.id))];
    }).catch(() => {});
  }
  function searchList(q: string) {
    histQuery = q;
    clearTimeout(histTimer);
    histTimer = setTimeout(refreshList, 150);
  }
  function toggleHistory() {
    historyOpen = !historyOpen;
    if (historyOpen) { menuOpen = false; pickerOpen = false; refreshList(); }
  }
  /** Show a saved conversation (a running one keeps streaming into it). */
  async function openConv(id: string) {
    historyOpen = false;
    if (id === chat.convId) return;
    if (composer) drafts.set(chat.convId, composer.draft());
    const c = await api.loadConversation(id).catch(() => null);
    if (!c) return;
    chat = { ...chatFromStored(c), running: convs.find((s) => s.id === id)?.running ?? false };
    turns.reset();
    agent = c.choice.agent;
    convChoice = c.choice.model ? { model: c.choice.model, effort: c.choice.effort } : null;
    folder = c.folder === cfg?.default_cwd ? null : c.folder;
    const d = drafts.get(id);
    composer?.setDraft(d.text, d.atts);
    api.openConversation(id).catch(() => {});
    loadCatalog(agent);
    loadImages(id);
    queueMicrotask(() => chatEl && (chatEl.scrollTop = chatEl.scrollHeight));
  }
  /** Saved images are fetched when their conversation is shown. */
  async function loadImages(id: string) {
    const want = chat.messages.flatMap((m) => m.imagePaths ?? []);
    for (const p of want) {
      if (imageUrls.has(p)) continue;
      const url = await api.imageData(p).catch(() => null);
      if (url) imageUrls.set(p, url);
    }
    if (chat.convId !== id) return;
    chat = { ...chat, messages: chat.messages.map((m) => (m.imagePaths?.length ? { ...m, images: m.imagePaths.map((p) => imageUrls.get(p) ?? "") } : m)) };
  }
  async function removeConv(id: string) {
    await api.deleteConversation(id).catch(() => {});
  }
  async function removeAll() {
    await api.deleteAllConversations().catch(() => {});
  }
  /** False when the dock refuses the send (the composer then keeps the draft). `raw` keeps the
   *  image markers: the transcript and a refused send use it, the agent gets the plain text. */
  function send(raw: string, atts: Att[] = []): boolean {
    const text = plainText(raw);
    if (!ready) return false;
    if (atts.length && !imagesAllowed(catalog, choice)) {
      showToast(t("notice_images_unsupported", lang), 4000);
      return false;
    }
    chat = userMessage(chat, raw, atts.map((a) => a.url), { agent, model: choice?.model ?? null });
    const convId = chat.convId;
    const skills = agent === "codex" ? skillRefs(text, catalog?.skills ?? []) : [];
    const sent = api.sendPrompt(convId, agent, text, folder, { raw, images: imagesInOrder(atts), skills, model: choice?.model ?? null, effort: choice?.effort ?? null });
    turns.begin(sent);
    sent.catch((err) => {
      if (chat.convId !== convId) return;
      // Refused before the agent got it: the draft comes back, unless something newer was typed
      // meanwhile (then the refused text stays readable in the transcript).
      const e = String(err);
      const why = e.includes("busy") ? "err_busy" : e.includes("limit") ? "err_limit" : e.includes("bad_attachment") ? "attachmentMissing" : null;
      if (why) {
        const back = !!composer && handBack(composer.draft());
        chat = revertLastTurn(chat, !back);
        if (back) composer.setDraft(raw, atts);
        showToast(t(why, lang), 4000);
      } else {
        enqueue({ type: "error", conv_id: convId, code: "start_failed" });
      }
    });
    return true;
  }
  function saveConfig(next: api.AppConfig) {
    cfg = next;
    api.setConfig(next).catch(() => {});
  }
  /** The model/level becomes the agent's default and the open conversation's choice. */
  function saveChoice(c: Choice) {
    convChoice = c;
    if (chat.messages.length) api.setChoice(chat.convId, { agent, model: c.model, effort: c.effort }).catch(() => {});
    if (!cfg) return;
    saveConfig({ ...cfg, choices: { ...cfg.choices, [agent]: c } });
  }
  /** Another agent continues the same chat: nothing is sent now; the next message carries the
   *  earlier conversation to it (handoff, in Rust). */
  function pickAgent(k: api.AgentKind) {
    if (k === agent) return;
    if (!canSwitchAgent(chat)) { showToast(t("err_busy", lang), 3000); return; }
    if (chat.messages.length) {
      const c = cfg?.choices?.[k];
      api.switchAgent(chat.convId, { agent: k, model: c?.model ?? null, effort: c?.effort ?? null }).catch(() => {});
      chat = { ...chat, messages: [...chat.messages, { role: "notice", text: "switched:" + k, tools: [] }] };
    }
    agent = k;
    convChoice = null;
    if (cfg) saveConfig({ ...cfg, last_agent: k });
  }
  function pickModel(id: string) {
    if (chat.running) return;
    saveChoice({ model: id, effort: effortForModel(catalog, id, choice?.effort ?? null) });
    pickerOpen = false;
    composer?.focus();
  }
  function pickEffort(e: string) {
    if (chat.running) return;
    if (choice) saveChoice({ model: choice.model, effort: e });
  }
  /** Edgemate's own / commands. */
  function local(cmd: string) {
    if (cmd === "model") openPicker();
    else newChat();
  }
  /** The picker only opens between turns (agent, model and effort are fixed while answering). */
  function openPicker() {
    if (chat.running) return;
    menuOpen = false;
    pickerOpen = true;
    for (const a of ["agy", "codex", "claude"] as const) loadCatalog(a); // a CLI may have been installed or signed in since
  }
  async function stop() {
    const convId = chat.convId;
    const id = await turns.stopTarget();
    // A reopened chat that is still replying has no turn id here: stop whatever it runs.
    if (id !== null || chat.running) api.cancelPrompt(convId, id);
  }
  async function chooseFolder() {
    if (!canChangeFolder(chat)) return;
    const f = await api.pickFolder().catch(() => null);
    if (f && canChangeFolder(chat)) {
      folder = f;
      loadCatalog(agent); // project commands and skills come from the chosen folder
    }
  }
  function openSettings() { menuOpen = false; showToast(t("settingsSoon", lang, { hotkey: cfg?.hotkey_toggle ?? "Ctrl+Alt+A" })); }
  async function copyHint(h: string) {
    try { await navigator.clipboard.writeText(h); showToast(t("copied", lang), 1200); } catch { showToast(t("copyFailed", lang), 2000); }
  }
</script>

<div class="dock" class:away bind:this={dockEl} style={bg ? `background-image:url(${bg})` : ""}>
  <div class="head">
    <button class="ib" type="button" title={t("history", lang)} aria-label={t("history", lang)} aria-expanded={historyOpen} onclick={toggleHistory}>
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M4 7h16M4 12h16M4 17h16"/></svg>
    </button>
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
      <div class="empty"><img class="agico big" class:inv={meta.invert} src={meta.icon} alt="" /><div>{t("newChatWith", lang, { agent: agentName })}</div></div>
    {/if}
    {#each chat.messages as m, i (i)}
      <Message role={m.role} text={m.text} agentName={m.role === "assistant" && m.agent ? agentMeta(m.agent).name : agentName} status={m.status} {lang} activity={summarizeActivity(m.tools)} running={chat.running && i === chat.messages.length - 1} images={m.images ?? []} onimage={(url, label) => (lightbox = { url, label })} />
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
  <Composer bind:this={composer} {dragging} {lang} {agentName} {folderLabel} folderLocked={!canChangeFolder(chat)} running={chat.running} chip={chipLabel(catalog, choice) || agentName} chipLocked={chat.running} onchip={() => (pickerOpen ? (pickerOpen = false) : openPicker())} commands={catalog?.commands ?? []} skills={agent === "codex" ? (catalog?.skills ?? []) : null} cwd={folder ?? cfg?.default_cwd ?? ""} onlocal={local} onsend={send} onstop={stop} onfolder={chooseFolder} onerror={(k) => showToast(t(k, lang), 3000)} onimage={(url, label) => (lightbox = { url, label })} />
  {#if pickerOpen}
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div class="pickback" onclick={() => (pickerOpen = false)}></div>
    <Picker {lang} {agent} {catalogs} {choice} onagent={pickAgent} onmodel={pickModel} oneffort={pickEffort} />
  {/if}
  {#if historyOpen}
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div class="pickback" onclick={() => (historyOpen = false)}></div>
    <History {lang} items={convs} current={chat.convId} query={histQuery} onquery={searchList} onopen={openConv} ondelete={removeConv} ondeleteall={removeAll} onmore={moreList} />
  {/if}
  <Lightbox url={lightbox?.url ?? null} label={lightbox?.label ?? ""} {lang} onclose={() => (lightbox = null)} />
</div>
