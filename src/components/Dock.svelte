<script lang="ts">
  import Icon from "./Icon.svelte";
  import { canDismiss } from "#lib/focusReturn";
  import { installFocusPolicy, clearCollapsedCaret } from "#lib/focus";
  import { SecondPressGuard } from "#lib/secondPress";
  import { installBrowserGuards, isMac } from "#lib/browserChrome";
  import { available, returnFocus } from "#lib/focusReturn";
  import { createCheckpointer, packDraft, restoreDraft, type Lease, type StoredDraft } from "#lib/recovery";
  import { tick, untrack, onMount } from "svelte";
  import Message from "./Message.svelte";
  import Composer from "./Composer.svelte";
  import QueueList from "./Queue.svelte";
  import { emptyQueue, enqueue as queueAdd, firstReady, pause as pauseQueue, remove as queueRemove, resume as resumeQueue, take as queueTake, type Queue } from "#lib/queue";
  import Lightbox from "./Lightbox.svelte";
  import { imagesInOrder, plainText, type Att } from "#lib/attachments";
  import { mergeDraft } from "#lib/draft";
  import { detectLanguage, t, type Lang, type MsgKey } from "#lib/i18n";
  import { summarizeActivity } from "#lib/activity";
  import { applyEvent, canChangeFolder, chatFromStored, createChat, keepSending, removeTurn, steerMessage, transcript, userMessage, type AgentEvent, type ChatState, type Msg, type TaskInfo } from "#lib/chatStore";
  import { createFrameBatcher } from "#lib/markdown";
  import * as api from "#lib/api";
  import { installLine } from "#lib/install";
  import { createGlass, dockClass, overlayAlphaFor } from "#lib/glass";
  import { whenSubscribed } from "#lib/ready";
  import Picker from "./Picker.svelte";
  import Settings from "./Settings.svelte";
  import ResizeHandle from "./ResizeHandle.svelte";
  import { handleEscape } from "#lib/escChain";
  import { matchesEvent } from "#lib/hotkeys";
  import { folderName } from "#lib/path";
  import ContextRing from "./ContextRing.svelte";
  import QuotaRing from "./QuotaRing.svelte";
  import QuotaBanner from "./QuotaBanner.svelte";
  import UpdateBar from "./UpdateBar.svelte";
  import SwitchAgent from "./SwitchAgent.svelte";
  import SignIn from "./SignIn.svelte";
  import Welcome from "./Welcome.svelte";
  import { settleStatuses, welcomeAgents, startAgent, startResolved, type Known } from "#lib/welcome";
  import { bannerState, isSignedOut, settleQuota } from "#lib/quota";
  import { createTicker } from "#lib/ticker";
  import Recent from "./Recent.svelte";
  import History from "./History.svelte";
  import { createDrafts, placeInDrafts, byNewest, removeSummary, upsertSummary, createEntries, createTitles, cutName } from "#lib/conversations";
  import { AGENTS, agentMeta } from "#lib/agents";
  import { canSwitchAgent, chipLabel, imagesAllowed, resolveChoice, effortForModel, acceptCatalog, type Choice } from "#lib/picker";
  import { skillRefs } from "#lib/autocomplete";
  import type { SlashCommand } from "#lib/slashCommands";
  import { contextCard, statusCard, usageCard, type Card } from "#lib/commandCard";
  import { sendableNow } from "#lib/slashCommands";
  import CommandCard from "./CommandCard.svelte";
  import ApprovalCard from "./ApprovalCard.svelte";
  import { createSendings } from "#lib/sendings";
  import { createTurnTracker, nextRequestId } from "#lib/turns";

  let lang = $state<Lang>(detectLanguage(navigator.language));
  let cfg = $state<api.AppConfig | null>(null);
  let defHotkeys = $state<api.DefaultHotkeys>({ toggle: "Ctrl+Alt+A", new_chat: "Ctrl+N", model: "Ctrl+Shift+M" });
  let bg = $state<string | null>(null);
  let glassKind = $state<api.GlassMode>("image");
  let toast = $state<string | null>(null);
  let installInfo = $state<api.InstallHint | null>(null);
  let lightbox = $state<{ url: string; label: string } | null>(null);
  /** Catalogs by agent and folder ("codex|/w"): another project's commands, skills and models never apply. */
  let catalogs = $state<Record<string, api.Catalog>>({});
  const catKey = (a: api.AgentKind, dir: string | null) => a + "|" + (dir ?? "");
  let pickerOpen = $state(false);
  let settingsOpen = $state(false);
  /** Live glass opacity while dragging the slider in Settings (null: use stored config). */
  let glassPreview = $state<number | null>(null);
  /** Width limits of the primary monitor (logical px); null until Rust answers. */
  let nativeDrag = $state<[number, number] | null>(null);
  let bounds = $state<api.DockBounds | null>(null);
  /** A shortcut is being recorded in the settings (in-dock hotkeys pause). */
  let recording = $state(false);
  /** Bumped when the dock hides: a recording in progress is cancelled. */
  let hideTick = $state(0);
  /** The agent whose sign-out question is open in the settings panel. */
  let logoutAsk = $state<api.AgentKind | null>(null);
  let dragging = $state(false);
  let agent = $state<api.AgentKind>("agy");
  // Context of the open chat, quota and sign-in state of every agent (Rust sends them; nothing is asked for a prompt).
  let ctxState = $state<api.ContextState | null>(null);
  let quotas = $state<api.QuotaState[]>([]);
  let providers = $state<api.ProviderStatus[]>([]);
  let nowSec = $state(Math.floor(Date.now() / 1000));
  /** Which ring popover is open (they close each other). */
  let ringOpen = $state<"ctx" | "quota" | null>(null);
  /** The band the user closed (by key: it returns when it gets worse or a new period starts). */
  let dismissedBand = $state<string | null>(null);
  /** What Rust knows about a newer release, and the version whose bar the user closed. */
  let update = $state<api.UpdateState>({ state: "idle" });
  let dismissedUpdate = $state<string | null>(null);
  /** The bar may lose the focused button (download starts, closed): the editor takes the focus first. */
  function showUpdate(s: api.UpdateState) {
    if (document.activeElement?.closest(".uband")) editor()?.focus({ preventScroll: true });
    update = s;
  }
  /** The agent whose Sign in button was pressed last. */
  let loginTried = $state<api.AgentKind | null>(null);
  const putBy = <T extends { agent: api.AgentKind }>(list: T[], x: T): T[] => [...list.filter((y) => y.agent !== x.agent), x];
  const ticker = createTicker(() => (nowSec = Math.floor(Date.now() / 1000)));
  /** The clock of a running turn ("Working for 7s"): once a second, only while it is on screen. */
  let nowMs = $state(Date.now());
  const turnTicker = createTicker(() => (nowMs = Date.now()), 1000);
  /** The folder probes and @ search use: the chat's folder, else the default one. */
  const workDir = () => folder ?? cfg?.default_cwd ?? null;
  const keepCatalog = (c: api.Catalog) => {
    const k = catKey(c.agent, c.cwd || null);
    const kept = acceptCatalog(catalogs[k] ?? null, c, c.cwd || null);
    if (kept) catalogs[k] = kept;
  };
  const loadCatalog = (a: api.AgentKind, cacheOnly = false) => api.agentCatalog(a, workDir(), cacheOnly).then(keepCatalog).catch(() => {});
  /** The agent's catalog for this chat's folder only (another project's commands and skills never apply). */
  const catalog = $derived.by<api.Catalog | null>(() => catalogs[catKey(agent, folder ?? cfg?.default_cwd ?? null)] ?? null);
  /** What the picker offers: each agent's catalog for this chat's folder. */
  const folderCatalogs = $derived.by(() => {
    const dir = folder ?? cfg?.default_cwd ?? null;
    return { agy: catalogs[catKey("agy", dir)] ?? null, codex: catalogs[catKey("codex", dir)] ?? null, claude: catalogs[catKey("claude", dir)] ?? null };
  });
  /** The model and level of the open conversation (null: the agent's saved default). */
  let convChoice = $state<Choice | null>(null);
  // While the catalog loads, the saved choice stands (a send then keeps the chat's model and level).
  const choice = $derived<Choice | null>(resolveChoice(catalog, convChoice ?? cfg?.choices?.[agent] ?? null) ?? convChoice ?? cfg?.choices?.[agent] ?? null);
  // Saved conversations (☰), and what was typed in each one.
  let convs = $state<api.ConvSummary[]>([]);
  /** What the search in History found (the recent row always shows `convs`). */
  let found = $state<api.ConvSummary[]>([]);
  let historyOpen = $state(false);
  /** The title is being edited. */
  let renaming = $state<{ id: string; from: string; text: string } | null>(null);
  let titleInput = $state<HTMLInputElement>();
  let histQuery = $state("");
  const listed = $derived(histQuery ? found : convs);
  let histTimer: ReturnType<typeof setTimeout> | undefined;
  /** The matches are asked for again after a change (a later change does not put it off). */
  let matchTimer: ReturnType<typeof setTimeout> | undefined;
  // The list answers one query at a time: older answers and pages are dropped.
  let histGen = 0;
  /** The same for the whole list, which a search does not replace. */
  let allGen = 0;
  let histOffset = 0;
  let histPaging = false;
  /** The last page came back short: nothing more to read for this query. */
  let histEnd = $state(false);
  const drafts = createDrafts();
  /** The new chat not sent yet (its draft comes back with New chat). */
  let unsavedId: string | null = null;
  // A reopened chat that is still replying is shown from the history, reloaded until it ends.
  let following: string | null = null;
  let followTimer: ReturnType<typeof setInterval> | undefined;
  // Each follow (and its end) has a generation: an older poll's answer is dropped.
  let followGen = 0;
  let polling = false;
  /** A followed chat whose final snapshot is still loading: its stream stays ignored until then. */
  let finalizing: string | null = null;
  /** A followed chat whose final snapshot is shown: late events of that turn are ignored. */
  let closed: string | null = null;
  let finalTimer: ReturnType<typeof setTimeout> | undefined;
  /** Bumped whenever the transcript on screen is replaced (events queued for an older one drop). */
  let view = 0;
  /** Unsent new chats whose draft came back while another unsent chat held the slot. */
  const unsent: string[] = [];
  let listTimer: ReturnType<typeof setTimeout> | undefined;
  /** List entries that arrived while the list was being read (applied on top of the answer). */
  let upserts: api.ConvSummary[] = [];
  /** Bumped when chats are deleted: an image read for a deleted chat is not kept. */
  let imgGen = 0;
  let imageBytes = 0;
  const IMAGE_BYTES = 64 * 1024 * 1024;
  const imageQueue: (() => void)[] = [];
  let imagesReading = 0;
  let openSeq = 0;
  /** The chat an open is loading (dropped if it is deleted meanwhile). */
  let opening: string | null = null;
  /** Chats Rust has saved (known from the list, opening and accepted sends), whatever the list shows. */
  const saved = new Set<string>();
  /** An agent switch is being recorded: nothing is sent meanwhile. */
  let switching = false;
  // Saved images as data URLs ("" when the file could not be read); a bounded cache that never
  // drops an image of the chat on screen.
  const imageUrls = new Map<string, string>();
  const imageReads = new Map<string, Promise<string>>();
  const IMAGE_CACHE = 60;
  // The list answers one query at a time; paging waits for the query's first page.
  let histReady = false;
  let menuOpen = $state(false);
  /** Chats with writes the history has not taken yet (Rust retries them). */
  let unsavedChats = $state<string[]>([]);
  const markUnsaved = (id: string, on: boolean) => {
    const has = unsavedChats.includes(id);
    if (on && !has) unsavedChats = [...unsavedChats, id];
    else if (!on && has) unsavedChats = unsavedChats.filter((x) => x !== id);
    // Everything was saved after all: quitting no longer loses anything.
    if (!on && unsavedChats.length === 0) quitBlocked = null;
  };
  /** Quit was put off: how many history writes are still unsaved (the user decides). */
  let quitBlocked = $state<number | null>(null);
  let hotkeyWarn = $state<string | null>(null);
  let folder = $state<string | null>(null);
  /** A saved chat's own folder, as the history keeps it (`folder` is null when it equals the
   *  default of the time, which may have changed since). */
  let savedFolder = $state<string | null>(null);
  let chat = $state<ChatState>(createChat(crypto.randomUUID()));
  /** The saved title of a chat (kept by id: another chat on screen never shows it). */
  const freshTitle = createTitles();
  const entries = createEntries();
  const freshEntry = (s: api.ConvSummary) => entries.newest(freshTitle(s));
  let named = $state<{ id: string; title: string } | null>(null);
  const chatTitle = $derived((named?.id === chat.convId && named.title) || chat.messages[0]?.text.slice(0, 42) || t("newChat", lang));
  let composer: Composer;
  // The running turn's id (from send); Stop quotes it so a late Stop never ends the next turn.
  const turns = createTurnTracker((id, conv) => { if (conv) api.cancelPrompt(conv, id).catch(() => {}); });
  /** The turn a followed chat's last snapshot showed running (its Stop quotes it). */
  let followedTurn: number | null = null;
  // Until every listener is registered a reply could be missed, so sending waits for it.
  let ready = $state(false);
  // Content waits off to the side while hidden and slides in on show.
  let away = $state(true);
  let chatEl: HTMLDivElement;

  // Keep the last message visible as the composer grows. Use the previous
  // viewport height so a reader who scrolled up stays in place.
  let writer: ReturnType<typeof createCheckpointer> | undefined;
  let leaseGeneration = 0;
  const pending = new Set<string>();
  const lazyDrafts = new Map<string, StoredDraft>();

  function checkpoint() {
    if (composer) { const d = composer.draft(); hasDraft = !!(d.text || d.atts.length); }
    if (!writer || !ready || !composer) return;
    const active = chat.convId;
    const all = new Map(drafts.entries().map(([key, d]) => [key, packDraft(d)]));
    all.set(active, packDraft({ ...composer.draft(), ctx: saved.has(active) ? undefined : { agent, folder, choice: convChoice, auto: autoConv === active } }));
    for (const [key, d] of lazyDrafts) all.set(key, d);
    const queue = unsent.filter(id => !saved.has(id) && id !== active);
    if (unsavedId && unsavedId !== active && !saved.has(unsavedId)) queue.push(unsavedId);
    writer.push({ active, saved: saved.has(active), pending: pending.has(active),
      drafts: [...all], unsent: [...new Set(queue)], selection: composer.selection() });
  }
  $effect(() => {
    void chat.convId; void agent; void folder; void convChoice; void ready; void autoConv;
    untrack(checkpoint);
  });

  // A hidden draft has only metadata until the user actually opens its chat.
  async function readDraft(id: string) {
    const stored = lazyDrafts.get(id);
    if (!stored) return;
    const result = await restoreDraft(stored, path => api.imageData(path));
    if (lazyDrafts.get(id) !== stored) return;
    lazyDrafts.delete(id);
    drafts.set(id, result.draft);
    if (result.incomplete) showToast(t("recoveryIncomplete", lang), 5000);
  }

  async function restoreSession({ snapshot: s, epoch }: Lease, generation: number) {
    const untouched = () => generation === leaseGeneration && openSeq === 0 && composer &&
      !composer.draft().text && !composer.draft().atts.length;
    if (!s) {
      if (!openSeq) await api.openConversation(null).catch(() => {});
      return;
    }
    // Rust confirmed these drafts, and the next checkpoint overwrites its copy: never drop them,
    // even when the user already typed or opened something else.
    for (const [id, d] of s.drafts) {
      lazyDrafts.set(id, d);
      drafts.set(id, { text: d.text, atts: [], ctx: d.ctx });
    }
    unsent.push(...s.unsent);
    const keepActive = () => {
      if (s.active && !s.saved && !s.pending && s.active !== chat.convId && !unsent.includes(s.active)) unsent.push(s.active);
    };
    if (!untouched()) {
      keepActive();
      if (!openSeq) await api.openConversation(null).catch(() => {});
      return;
    }
    unsavedId = null;
    if (s.pending) showToast(t("recoveryPending", lang), 6000);
    const id = s.active;
    if (!id) { startFresh(pickUnsent()); return; }
    await readDraft(id);
    if (!untouched()) { keepActive(); return; }
    if (s.saved || s.pending) {
      await openConv(id, generation);
      if (generation !== leaseGeneration || openSeq !== 1) return;
      if (chat.convId !== id) {
        if (!composer?.draft().text && !composer?.draft().atts.length) {
          if (s.saved) drafts.set(id, { text: "", atts: [] });
          startFresh(s.saved ? pickUnsent() : id);
        }
        return;
      }
    } else startFresh(id);
    const seq = openSeq;
    await tick();
    if (seq === openSeq && generation === leaseGeneration && chat.convId === id) {
      composer?.restoreSelection(s.selection);
      await api.recoveryReady(epoch).catch(() => {});
    }
  }

  async function acquireLease(initial: boolean) {
    const generation = ++leaseGeneration;
    writer?.dispose();
    const lease = await api.beginRecovery().catch(() => null);
    if (generation !== leaseGeneration) return;
    if (lease) writer = createCheckpointer((seq, s) => api.saveRecovery(lease.epoch, seq, s));
    if (initial) await restoreSession(lease ?? {epoch:0,snapshot:null}, generation);
    else checkpoint();
  }

  onMount(() => {
    let height = chatEl.clientHeight;
    const observer = new ResizeObserver(() => {
      const before = height;
      height = chatEl.clientHeight;
      if (height < before && chatEl.scrollHeight - chatEl.scrollTop - before <= 2) {
        chatEl.scrollTop = chatEl.scrollHeight;
      }
    });
    observer.observe(chatEl);
    return () => observer.disconnect();
  });

  function followEnd(tolerance = 120) {
    if (chatEl && chatEl.scrollHeight - chatEl.scrollTop - chatEl.clientHeight < tolerance) {
      queueMicrotask(() => chatEl && (chatEl.scrollTop = chatEl.scrollHeight));
    }
  }

  const meta = $derived(agentMeta(agent));
  const agentName = $derived(meta.name);
  // Tracked as a string, so the stream replacing `chat` many times a second does not re-run it.
  const ctxKey = $derived(chat.convId + "|" + agent);
  $effect(() => {
    const [id, a] = ctxKey.split("|") as [string, api.AgentKind];
    ctxState = null;
    // The stored reading only fills an empty ring: a `context-updated` that came while it was read is newer.
    api.contextOf(id, a).then((c) => { if (c && ctxKey === id + "|" + a && ctxState === null) ctxState = c; }).catch(() => {});
  });
  $effect(() => {
    const on = !away && chat.running;
    if (on) nowMs = Date.now();
    turnTicker.setActive(on);
  });
  // The clock runs only while the dock is on screen and a popover, the band or a /usage card shows times.
  $effect(() => {
    const on = !away && (ringOpen !== null || bandOn || cardFor?.cmd === "usage");
    if (on) nowSec = Math.floor(Date.now() / 1000);
    ticker.setActive(on);
  });
  // Otherwise the clock is woken at the next reset of the agent's windows, so a red ring never
  // outlives its window (a reset already passed wakes it at once).
  $effect(() => {
    if (away) return;
    const q = quotas.find((x) => x.agent === agent);
    const next = Math.min(...(q?.windows ?? []).map((w) => (w.resets_at !== null && !w.expired ? w.resets_at : Infinity)));
    if (!Number.isFinite(next)) return;
    const id = setTimeout(() => (nowSec = Math.floor(Date.now() / 1000)), Math.min(Math.max(0, (next - nowSec) * 1000 + 500), 2 ** 31 - 1));
    return () => clearTimeout(id);
  });
  const bandOn = $derived.by(() => {
    const q = quotas.find((x) => x.agent === agent);
    return !!q && bannerState(q, cfg?.show_quota ?? true, nowSec) !== null;
  });
  // Install help in the empty chat: all agents when no CLI is installed, else the chosen one if missing.
  let knownPrev: Known = {};
  const known = $derived.by(() => (knownPrev = settleStatuses(knownPrev, providers)));
  // The agent of a new chat is decided by the start rule (`startAgent`) until the user chooses one.
  // `autoConv` is the unsent chat whose agent is still automatic: a pick (agent, model or level), a
  // send or opening a saved chat ends it, and so does the settled choice (a CLI that appears later
  // never moves the chat; New chat decides again). Nothing is written to the saved config.
  let startCfg = $state<{ def: api.AgentKind; last: api.AgentKind | null } | null>(null);
  let autoConv = $state<string | null>(null);
  let startLate = $state(false);
  let hasDraft = $state(false);
  const convKey = $derived(chat.convId);
  const startSettled = $derived(!startCfg || startLate || startResolved(startCfg.def, known));
  // While the choice is open, or its switch is waiting (picker open, draft), no single-agent install card.
  const autoPending = $derived(!!startCfg && autoConv === convKey && (!startSettled || startAgent(startCfg.def, startCfg.last, known) !== agent));
  const welcome = $derived(autoPending ? [] : welcomeAgents(known, agent));
  // A status that never arrives must not hold the first send for ever.
  $effect(() => {
    if (!startCfg) return;
    const id = setTimeout(() => (startLate = true), 8000);
    return () => clearTimeout(id);
  });
  $effect(() => {
    const cfgNow = startCfg;
    const mine = autoConv === convKey;
    const settled = startSettled;
    const blocked = pickerOpen || hasDraft; // never moved under the user's hands or typing
    if (!cfgNow || !mine) return;
    const next = settled ? startAgent(cfgNow.def, cfgNow.last, known) : cfgNow.def;
    untrack(() => {
      if (next !== agent) {
        if (blocked || chat.messages.length || chat.running || switching) return;
        agent = next;
        convChoice = null;
      }
      if (settled) autoConv = null;
    });
  });
  let installHints = $state<Partial<Record<api.AgentKind, api.InstallHint | null>>>({});
  let checking = $state(false);
  let welcomeEl = $state<HTMLElement | null>(null);
  // A row or the whole card goes away once a CLI is found: move the focus out of what goes first
  // (WebKitGTK). Check again stays while the card does.
  $effect.pre(() => {
    const next = welcome; // read first: the effect must re-run on every change of the list
    const active = document.activeElement;
    if (!welcomeEl?.contains(active)) return;
    const row = active?.closest<HTMLElement>(".wl-agent");
    if (next.length === 0 || (row && !next.includes(row.dataset.agent as api.AgentKind))) editor()?.focus();
  });
  /** "Check again" after installing: each CLI's status, then the catalogs (the picker enables a found agent). */
  let disposed = false;
  async function recheck() {
    if (checking) return;
    checking = true;
    // The folder of the chat where it was pressed (another chat may open while the CLIs are read).
    const cwd = workDir();
    for (const a of AGENTS) api.refreshCatalog(a.kind, cwd).catch(() => {});
    try {
      await Promise.all(AGENTS.map((a) => api.refreshProvider(a.kind).then((p) => { if (!disposed) providers = putBy(providers, p); }).catch(() => {})));
    } finally {
      if (!disposed) checking = false;
    }
  }
  const signedOut = $derived(isSignedOut(providers.find((p) => p.agent === agent), catalog?.status));
  // A dismissed band comes back when its agent dropped below the threshold and rose again.
  $effect(() => {
    if (dismissedBand === null) return;
    const q = quotas.find((x) => x.agent === dismissedBand!.split("|")[0]);
    if (!q || bannerState(q, cfg?.show_quota ?? true, nowSec) === null) dismissedBand = null;
  });
  function startLogin(k: api.AgentKind) {
    loginTried = k;
    api.login(k).catch((e) => {
      const s = String(e);
      if (s.includes("already_waiting")) return;
      showToast(t(s.includes("busy") ? "err_busy" : s.includes("not_found") ? "err_not_found" : "err_send", lang), 4000);
    });
  }
  const stopLogin = (k: api.AgentKind) => { api.cancelLogin(k).catch(() => {}); };
  function askQuota() {
    api.refreshQuota(agent, false).then((q) => (quotas = putBy(quotas, q))).catch(() => {});
  }
  const folderLabel = $derived(folder ? folderName(folder) ?? folder : t("folderDefault", lang));

  /** The answer on screen is of a turn the agent started by itself. */
  let autoAnswer = false;
  // Apply streamed events at most once per animation frame (long answers stay smooth).
  const enqueue = createFrameBatcher<{ e: AgentEvent; view: number }>((items) => {
    let s = chat;
    let mine = false;
    let ended: "done" | "stopped" | null = null;
    for (const { e, view: v } of items) {
      // Queued for a view that is gone (another chat, or this chat reloaded since): dropped.
      if (v !== view || e.conv_id !== s.convId) continue;
      mine = true;
      s = applyEvent(s, e);
      if (e.type === "auto_turn") autoAnswer = true;
      if (e.type === "turn_end") ended = e.stop_reason === "cancelled" ? "stopped" : "done";
      if (e.type === "error") ended = "stopped";
    }
    chat = s;
    if (ended) turnEnded(s.convId, ended === "done");
    // Only this chat's replies scroll, and only when the reader is at the end.
    if (mine) followEnd();
  });

  /** A chat shown from the history (followed, or loading its final snapshot) ignores its stream,
   *  decided as each event arrives, so nothing queued before the final snapshot is added again. */
  let lateResults: AgentEvent[] = [];
  function arrive(e: AgentEvent) {
    // A turn that was stopped or failed, on screen or not: a message it refuses waits for the user.
    if (e.type === "error" || (e.type === "turn_end" && e.stop_reason === "cancelled")) {
      sendings.park(e.conv_id);
      setQueue(e.conv_id, pauseQueue(queueOf(e.conv_id))); // also what it refused before
    }
    // Whether a chat is fully saved is shown as a warning, not as a transcript row.
    if (e.type === "notice" && (e.code === "history_unsaved" || e.code === "history_saved")) {
      markUnsaved(e.conv_id, e.code === "history_unsaved");
      return;
    }
    // Permission requests of the chat on screen come and go live, also while it is followed or
    // its final snapshot loads (their cards are never in the history).
    if ((e.type === "approval" || e.type === "approval_done") && e.conv_id === chat.convId) {
      if (e.type === "approval_done" && document.activeElement?.closest(".ap-card")) editor()?.focus({ preventScroll: true });
      chat = applyEvent(chat, e);
      if (e.type === "approval_done") { const b = new Set(approvalBusy); b.delete(e.id); approvalBusy = b; approvalsDone.add(e.id); }
      // The agent waits on this card: it is brought into view, wherever the reader was.
      if (e.type === "approval") scrollToEnd();
      return;
    }
    // The agent goes on by itself while the turn before is still being read: that read is too old,
    // the new turn is followed.
    if (e.type === "auto_turn" && e.conv_id === chat.convId && (following === e.conv_id || finalizing === e.conv_id)) {
      stopFollowing(false);
      finalizing = null;
      lateResults = [];
      followedTurn = null; // not read yet: a Stop goes to whatever turn the chat runs
      follow(e.conv_id);
      return;
    }
    if (following === e.conv_id) {
      if (e.type === "turn_end" || e.type === "error") stopFollowing(true);
      return;
    }
    // Background commands are listed per chat, also for chats not on screen.
    if (e.type === "task") backgrounds = putBackground(backgrounds, e);
    // The agent continuing by itself opens a new answer, also after a final snapshot.
    if (e.type === "auto_turn" && closed === e.conv_id) closed = null;
    // A command that ends after its turn: Rust says which one it is, so a chat shown from a snapshot
    // takes it too (once the snapshot is there, if that is still being read).
    if (e.type === "tool_done" && e.call && e.conv_id === chat.convId) {
      if (finalizing === e.conv_id) { lateResults.push(e); return; }
      if (closed === e.conv_id) { enqueue({ e, view }); return; }
    }
    // A chat not on screen is read from the history when opened; a finished followed turn
    // stays as its final snapshot shows it until the next send.
    if (e.conv_id !== chat.convId || finalizing === e.conv_id || closed === e.conv_id) return;
    // A permission card about to go (answered, the turn ended): a focused button hands the focus
    // to the editor first (WebKitGTK aborts when a focused element is removed).
    if ((e.type === "approval_done" || e.type === "turn_end" || e.type === "error") && document.activeElement?.closest(".ap-card")) editor()?.focus({ preventScroll: true });
    enqueue({ e, view });
  }
  function showToast(msg: string, ms = 6000) { toast = msg; setTimeout(() => (toast = null), ms); }
  // The wallpaper copy is only built for image glass: wait for the mode, then skip it when native.
  let modeKnown: (m: api.GlassMode) => void = () => {};
  const glassReady = new Promise<api.GlassMode>((r) => (modeKnown = r));
  const glass = createGlass(() => glassReady.then((m) => (m === "image" ? api.glassBackground() : null)), (v) => (bg = v), api.dockVisible);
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
  const loadBounds = () => api.dockBounds().then((b) => (bounds = b)).catch(() => {});
  // WebKitGTK 2.52 can index past the AT-SPI text map when a document caret
  // outlives the picker contents. Leave text selections and the draft alone.
  const clearDocumentCaret = () => clearCollapsedCaret(dockEl);
  /** `shownAgain`: the `dock-shown` event (hotkey, tray, --toggle). Rust then gave the window its
   *  full saved width, so a collapsed dock opens fully. The first call after a page load is not
   *  that: the window keeps whatever width it has, collapsed or not. */
  /** The dock was collapsed when it was hidden: it comes back at another width, so its glass (the
   *  wallpaper crop behind it) is for the wrong size until a new one has been built. */
  let changesWidth = false;
  const onShown = (shownAgain = false) => {
    clearDocumentCaret();
    loadBounds();
    nowSec = Math.floor(Date.now() / 1000);
    if (shownAgain) {
      collapsed = false;
      railReady = false;
      // Shown while it was the rail (a clicked notification): the editor takes the keyboard before
      // the rail, which may hold it, goes away.
      if (railShown) void tick().then(() => { composer?.focus(); railShown = false; });
    }
    const focus = () => (railShown ? dockEl?.querySelector<HTMLElement>(".rail")?.focus() : composer?.focus());
    const reveal = () => {
      slideIn();
      away = false;
      // After the flush: a collapsed editor is still `visibility:hidden` until the class is gone.
      if (shownAgain) void tick().then(focus);
      else focus();
    };
    const fresh = glass.refresh();
    if (shownAgain && changesWidth) {
      // Stay unseen (the content is parked) until the glass for this width is built, at most a moment.
      changesWidth = false;
      void Promise.race([fresh, new Promise((resolve) => setTimeout(resolve, 350))]).then(reveal);
    } else reveal();
  };

  onMount(() => {
    unsavedId = chat.convId; // the chat shown at start is the unsent new one
    autoConv = chat.convId; // its agent follows the start rule until the user chooses
    const un: Promise<() => void>[] = [];
    // The default agent decides the start; the last one used only matters inside a running session.
    const configured = api.getConfig().then((c) => { applyCfg(c); }).catch(() => {});
    un.push(api.onConfigUpdated(applyCfg));
    un.push(api.onDockDrag((drag) => {
      nativeDrag = Array.isArray(drag) ? drag : null;
      if (drag === "failed") showToast(t("saveFailed", lang), 3000);
    }));
    un.push(api.onDockResized(() => glass.refresh()));
    loadBounds();
    // Kept until dismissed: the dock may first be opened from the tray long after startup.
    api.hotkeyError().then((m) => { if (m) hotkeyWarn = m; }).catch(() => {});
    un.push(api.onDockShown(() => {
      onShown(true);
      // Whatever was changed in the CLI's terminal (sign-in, MCP, its defaults) shows here now.
      refreshAfterTerminal();
    }));
    un.push(api.onDockHidden(() => { endRename(true); checkpoint(); void writer?.flush(); closeLightbox(true); away = true; hideTick++; recording = false; changesWidth = collapsed || railShown; collapsed = false; railShown = false; railReady = false; }));
    un.push(api.onWallpaperChanged(() => glass.wallpaperChanged()));
    un.push(api.onAgentEvent(arrive));
    un.push(api.onCatalogUpdated(keepCatalog));
    un.push(api.onConversationUpdated((raw) => {
      const s = freshTitle(raw);
      if (entries.newest(s) !== s) return; // read before one already shown, or before its chat was deleted
      saved.add(s.id);
      if (s.id === chat.convId) named = { id: s.id, title: s.title };
      if (following === s.id && !s.running) stopFollowing(true);
      convs = upsertSummary(convs, s);
      upserts.push(s);
      if (!histQuery) return;
      // A search shows Rust's matches: those shown change at once, which chats match is asked again.
      if (found.some((x) => x.id === s.id)) found = upsertSummary(found, s);
      matchTimer ??= setTimeout(() => { matchTimer = undefined; void refreshList(Math.max(50, found.length)); }, 300);
    }));
    un.push(api.onContextUpdated((c) => { if (c.conv_id === chat.convId && c.agent === agent) ctxState = c; }));
    un.push(api.onQuotaUpdated((q) => (quotas = putBy(quotas, q))));
    un.push(api.onUpdateState(showUpdate));
    api.updateState().then(showUpdate).catch(() => {});
    // A status event is newer than the snapshot read below, which may answer after it.
    const announced = new Set<api.AgentKind>();
    un.push(api.onProviderUpdated((p) => { announced.add(p.agent); providers = putBy(providers, p); }));
    api.quotaStates().then((l) => (quotas = l)).catch(() => {});
    api.providerStatus().then((l) => { providers = l.reduce((acc, p) => (announced.has(p.agent) ? acc : putBy(acc, p)), providers); }).catch(() => {});
    for (const a of AGENTS) api.installHint?.(a.kind)?.then((h) => (installHints = { ...installHints, [a.kind]: h })).catch(() => {});
    un.push(api.onConversationDeleted((id, rev) => {
      sendings.deleted(id);
      entries.deleted(id, rev);
      convs = removeSummary(convs, id);
      found = removeSummary(found, id);
      dropUnshownImages(); // images of a deleted chat go; the chat on screen keeps its own
      if (id === "*" || id === opening) { openSeq++; opening = null; }
      if (id === "*") {
        saved.clear(); lazyDrafts.clear(); unsent.length = 0; unsavedId = null;
        for (const [key] of drafts.entries()) drafts.set(key, { text: "", atts: [] });
      }
      else { lazyDrafts.delete(id); saved.delete(id); drafts.set(id, { text: "", atts: [] }); }
      imgGen++;
      histReady = false; // no page from the old offsets until the list is read again
      // The loaded rows moved up: ask again for the same window (once for a burst of deletes),
      // so the next page starts right.
      clearTimeout(listTimer);
      const keep = Math.max(50, listed.length);
      listTimer = setTimeout(() => refreshList(keep), 50);
      if (id === "*" || id === chat.convId) startFresh(pickUnsent());
      void acquireLease(false);
    }));
    refreshList();
    un.push(api.onFilesDropping((d) => (composer ? composer.dropStarted(d.id, d.count) : api.importDrop(d.id, 0).catch(() => {}))));
    un.push(api.onDragState((over) => (dragging = over)));
    for (const a of ["agy", "codex", "claude"] as const) loadCatalog(a);
    // (config arrives asynchronously; the default folder is resolved in Rust when none is given)
    un.push(api.onOpenSettings(() => openSettings()));
    un.push(api.onOpenChat((id) => {
      // What covers the chat goes first, as when the user closes it (the focus leaves it before).
      if (lightbox) closeLightbox();
      if (ringOpen) closeRing();
      if (pickerOpen) closePicker();
      if (menuOpen) restore(".menu");
      closePopovers(null);
      logoutAsk = null;
      if (settingsOpen) closeSettings();
      // The answers on screen are about to be replaced.
      if (id !== chat.convId && chatEl?.contains(document.activeElement)) editor()?.focus({ preventScroll: true });
      void openConv(id);
    }));
    api.defaultHotkeys?.()?.then((d) => { if (d) defHotkeys = d; }).catch(() => {});
    const asked = api.glassMode?.();
    if (asked) asked.then((m) => { if (m) glassKind = m; modeKnown(m || "image"); }).catch(() => modeKnown("image"));
    else modeKnown("image");
    api.dockCollapsed?.()?.then(async (c) => {
      if (!c) return;
      // A reloaded page finds the window already narrow: same order as collapsing it by hand.
      railShown = true;
      railReady = true;
      await tick();
      dockEl?.querySelector<HTMLElement>(".rail")?.focus();
      collapsed = true;
    }).catch(() => {});
    un.push(api.onHotkeyError((m) => (hotkeyWarn = m)));
    un.push(api.onQuitBlocked((n) => { quitting = false; quitBlocked = n; if (collapsed) void setCollapsed(false); })); // its buttons must be visible
    Promise.all([configured, whenSubscribed(un, api.dockVisible, () => onShown())])
      .then(() => leaseGeneration === 0 && dockEl?.isConnected ? acquireLease(true) : undefined)
      .finally(() => (ready = true));
    // Esc closes one thing, from the top: see escLayers.
    const esc = (e: KeyboardEvent) => {
      if (!canDismiss(e)) return;
      if (!handleEscape(escLayers)) api.hideDock().catch((err) => showToast(String(err)));
    };
    window.addEventListener("keydown", esc);
    // The dock's own shortcuts (only while it has the keyboard); never while recording one, in the panel or over the viewer.
    const hot = (e: KeyboardEvent) => {
      if (e.isComposing || e.keyCode === 229 || e.defaultPrevented || e.key === "Escape" || recording || settingsOpen || lightbox || !cfg) return;
      if (matchesEvent(cfg.hotkey_new_chat, e)) { e.preventDefault(); if (collapsed) void expandThen(newChat); else newChat(); }
      else if (matchesEvent(cfg.hotkey_model, e)) { e.preventDefault(); if (collapsed) void expandThen(openPicker); else openPicker(); }
    };
    window.addEventListener("keydown", hot);
    // A switch-agent menu opening closes the dock's own popovers (the event names its element; the Esc chain sends none).
    const otherMenuOpened = (e: Event) => { if ((e as CustomEvent).detail instanceof HTMLElement) closePopovers(null, false); };
    window.addEventListener("edgemate:close-menus", otherMenuOpened);
    // Clicking into the dock must give it the keyboard (the WM will not do it for a dock window).
    const grabFocus = () => { if (!document.hasFocus()) api.focusDock().catch(() => {}); };
    window.addEventListener("pointerdown", grabFocus, true);
    // Back from a CLI opened in a terminal (the dock may have stayed shown): re-read that agent.
    const backFromTerminal = () => refreshAfterTerminal();
    window.addEventListener("focus", backFromTerminal);
    const removePolicy = installFocusPolicy(dockEl);
    // After `hot`: a hotkey bound to F5 or Ctrl+R still runs before the webview's own action is blocked.
    const removeGuards = installBrowserGuards(window, { dev: import.meta.env.DEV, mac: isMac() });
    return () => { disposed = true; leaseGeneration++; writer?.dispose(); removePolicy(); removeGuards(); turnTicker.setActive(false); ticker.setActive(false); clearInterval(followTimer); clearTimeout(finalTimer); followGen++; openSeq++; window.removeEventListener("pointerdown", grabFocus, true); window.removeEventListener("focus", backFromTerminal); window.removeEventListener("keydown", esc); window.removeEventListener("keydown", hot); window.removeEventListener("edgemate:close-menus", otherMenuOpened); un.forEach((p) => p.then((f) => f())); };
  });

  let layerGeneration = 0;
  let trigger: HTMLElement | null = null;
  const editor = () => dockEl.querySelector<HTMLTextAreaElement>("textarea");
  function rememberTrigger() {
    layerGeneration++;
    const active = document.activeElement;
    trigger = active instanceof HTMLElement && active.matches("button") &&
      !active.closest(".menu,.hist,.picker,.rpop,.settings,.lb") ? active : null;
  }
  function restore(selector: string) {
    const layer = dockEl.querySelector<HTMLElement>(selector);
    if (layer) returnFocus(layer, available(trigger) ? trigger : editor(), "dismiss");
  }
  function closePicker() { restore(".picker"); pickerOpen = false; }
  function closeRing() { restore(".rpop"); ringOpen = null; }

  /** What Esc closes, in order: the first open one only; none open hides the dock.
   *  (Autocomplete and the image viewer take Esc themselves before it gets here.) */
  const escLayers: { open: () => boolean; close: () => void }[] = [
    { open: () => !!lightbox, close: closeLightbox },
    { open: () => recording, close: () => (recording = false) },
    { open: () => logoutAsk !== null, close: () => (logoutAsk = null) },
    { open: () => quitBlocked !== null, close: () => (quitBlocked = null) },
    { open: () => ringOpen !== null, close: closeRing },
    { open: () => pickerOpen, close: closePicker },
    { open: () => historyOpen, close: closeHistory },
    { open: () => menuOpen, close: () => { restore(".menu"); menuOpen = false; } },
    { open: () => renaming !== null, close: () => void endRename(false) },
    { open: () => settingsOpen, close: closeSettings },
    { open: () => card !== null, close: closeCard },
  ];

  /** A new chat (the unsent one, with its draft, if there is one); the current chat keeps
   *  running and stays in the list (☰). */
  function newChat() {
    openSeq++; // a chat still loading is not shown any more
    if (chat.messages.length === 0) {
      // Already a new chat: go round the unsent ones whose draft came back (this one waits its turn).
      const other = pickUnsent();
      if (!other || emptyDraft(drafts.get(other))) { composer?.focus(); return; }
      keepDraft();
      if (composer && !emptyDraft(composer.draft())) unsent.unshift(chat.convId);
      startFresh(other);
      return;
    }
    keepDraft();
    startFresh(pickUnsent());
  }
  const emptyDraft = (d: { text: string; atts: Att[] }) => !d.text.trim() && d.atts.length === 0;
  /** The unsent new chat to come back to: the New chat slot when it holds a draft, else one whose
   *  draft came back later, else the (empty) slot. */
  function pickUnsent(): string | null {
    const slot = unsavedId && unsavedId !== chat.convId && !saved.has(unsavedId) ? unsavedId : null;
    if (slot && !emptyDraft(drafts.get(slot))) return slot;
    while (unsent.length) {
      const id = unsent.pop()!;
      if (!saved.has(id) && id !== chat.convId) return id;
    }
    return slot;
  }
  /** Keep what was typed in the chat being left (an unsent new chat keeps its agent and folder too). */
  function keepDraft() {
    if (!composer) return;
    const d = composer.draft();
    drafts.set(chat.convId, chat.convId === unsavedId || !saved.has(chat.convId) ? { ...d, ctx: { agent, folder, choice: convChoice, auto: autoConv === chat.convId } } : d);
  }
  function startFresh(reuse: string | null = null) {
    if (reuse && lazyDrafts.has(reuse)) {
      const seq = ++openSeq;
      void readDraft(reuse).then(() => {
        if (seq === openSeq && !saved.has(reuse)) { keepDraft(); startFresh(reuse); }
      });
      return;
    }
    endRename(true);
    stopFollowing(false);
    finalizing = null;
    closed = null;
    view++;
    closeLightbox(true);
    openSeq++;
    if (unsavedId && unsavedId !== reuse && unsavedId !== chat.convId && !saved.has(unsavedId) && drafts.get(unsavedId).text) unsent.push(unsavedId);
    const id = reuse && !saved.has(reuse) ? reuse : crypto.randomUUID();
    unsavedId = id;
    chat = createChat(id);
    trimImages();
    turns.reset();
    autoAnswer = false;
    const d = drafts.get(id);
    folder = d.ctx?.folder ?? null;
    savedFolder = null;
    convChoice = d.ctx?.choice ?? null;
    if (d.ctx) {
      agent = d.ctx.agent;
      autoConv = d.ctx.auto ? id : null; // a restored chat keeps its agent; only an automatic one may still change
    } else if (startCfg) {
      // A genuinely new chat: keep the agent in use unless its CLI is known to be missing, then decide again.
      const missing = known[agent] === "not_found";
      if (missing) agent = startAgent(startCfg.def, startCfg.last, known);
      autoConv = missing || autoConv !== null ? id : null;
    }
    composer?.setDraft(d.text, d.atts, true, d.held);
    api.openConversation(null).catch(() => {});
    loadCatalog(agent); // back to the default folder's commands and skills
    composer?.focus();
  }
  function follow(id: string) {
    following = id;
    const g = ++followGen;
    followTimer = setInterval(() => poll(id, g), 700);
  }
  function stopFollowing(reload: boolean) {
    clearInterval(followTimer);
    clearTimeout(finalTimer);
    const g = ++followGen;
    const id = following;
    following = null;
    if (reload && id && chat.convId === id) finalLoad(id, g, 0);
  }
  /** One poll at a time; an answer from an older follow (or after the end) is dropped. */
  async function poll(id: string, g: number) {
    if (polling) return;
    polling = true;
    try {
      const c = await readConv(id);
      if (!c || g !== followGen || chat.convId !== id) return;
      show(c);
      if (!c.running) stopFollowing(false);
    } finally {
      polling = false;
    }
  }
  /** The finished answer, read again until it is read (the stream stays ignored meanwhile). */
  async function finalLoad(id: string, g: number, tries: number) {
    if (g !== followGen || chat.convId !== id) return;
    if (finalizing !== id) lateResults = [];
    finalizing = id;
    const c = await readConv(id);
    if (g !== followGen || chat.convId !== id) { if (finalizing === id) finalizing = null; return; }
    if (!c) {
      // Read again (slower each time) while this chat stays on screen.
      finalTimer = setTimeout(() => finalLoad(id, g, tries + 1), Math.min(700 * 2 ** tries, 10_000));
      return;
    }
    finalizing = null;
    show(c);
    for (const e of lateResults) enqueue({ e, view });
    lateResults = [];
    if (c.running) follow(id); // not written yet (e.g. a retried write): keep following
    else closed = id;
  }
  function show(c: api.Conversation) {
    // A followed answer that ended: its chat's queue goes on (or pauses after a failure).
    const ended = chat.convId === c.id && chat.running && !c.running;
    const last = c.messages.findLast((m) => m.role === "assistant");
    if (ended) queueMicrotask(() => turnEnded(c.id, last?.status === "done"));
    markUnsaved(c.id, !!c.unsaved);
    followedTurn = c.running ? (c.turn ?? null) : null;
    view++;
    closeLightbox(true);
    // Waiting permission cards are not in the history: they stay while the turn runs.
    const approvals = c.running && chat.convId === c.id ? chat.approvals : [];
    if (!approvals?.length && document.activeElement?.closest(".ap-card")) editor()?.focus({ preventScroll: true });
    chat = { ...withSending(c), running: c.running, approvals };
    loadImages(c.id);
    followEnd();
  }
  /** The chat's permission requests still waiting in Rust (a reopened, followed or reloaded chat). */
  function loadApprovals(id: string) {
    api.pendingApprovals(id).then((all) => {
      // Merged with what came live meanwhile; one already answered never comes back.
      const known = new Set((chat.approvals ?? []).map((a) => a.id));
      const list = all.filter((a) => !approvalsDone.has(a.id) && !known.has(a.id));
      if (chat.convId === id && list.length) { chat = { ...chat, approvals: [...(chat.approvals ?? []), ...list] }; scrollToEnd(); }
    }).catch(() => {});
  }
  /** Read the first `limit` rows again (in pages Rust accepts); entries that arrived meanwhile win. */
  async function refreshList(limit = 50) {
    const q = histQuery, gen = ++histGen;
    const all = q ? 0 : ++allGen;
    const live = () => (q ? gen === histGen : all === allGen);
    histReady = false;
    if (!q) upserts = [];
    let rows: api.ConvSummary[] = [];
    try {
      while (rows.length < limit) {
        const page = await api.listConversations(q, rows.length, Math.min(200, limit - rows.length));
        if (!live()) return;
        rows = rows.concat(page);
        if (page.length === 0 || page.length < Math.min(200, limit - (rows.length - page.length))) break;
      }
    } catch {
      return;
    }
    if (!live()) return;
    const shown = rows.map(freshEntry).filter((s) => s !== null).sort(byNewest);
    for (const s of shown) saved.add(s.id);
    if (q) found = shown;
    else {
      convs = upserts.map(freshEntry).filter((s) => s !== null).reduce(upsertSummary, shown);
      upserts = [];
    }
    if (gen !== histGen) return; // a search began meanwhile: its pages are read next
    histOffset = rows.length;
    histEnd = rows.length < limit;
    histReady = true;
  }
  function moreList() {
    if (histPaging || !histReady) return;
    histPaging = true;
    const gen = histGen;
    api.listConversations(histQuery, histOffset, 50).then((page) => {
      if (gen !== histGen) return;
      const l = page.map(freshEntry).filter((s) => s !== null);
      histOffset += page.length;
      if (page.length < 50) histEnd = true;
      for (const s of l) saved.add(s.id);
      const have = new Set(listed.map((c) => c.id));
      const longer = [...listed, ...l.filter((c) => !have.has(c.id))];
      if (histQuery) found = longer;
      else convs = longer;
    }).catch(() => {}).finally(() => (histPaging = false));
  }
  function searchList(q: string) {
    if (!histQuery) found = convs; // shown until the first matches are read
    histQuery = q;
    histGen++; // answers to the old query (and its pages) are dropped from now on
    histReady = false;
    histEnd = false;
    clearTimeout(histTimer);
    histTimer = setTimeout(() => refreshList(), 150);
  }
  /** One popover at a time: every one but `keep` closes (`tell`: also the switch-agent menus, which hear it by event). */
  function closePopovers(keep: "ring" | "picker" | "history" | "menu" | null, tell = true) {
    rememberTrigger();
    if (keep !== "menu") menuOpen = false;
    if (keep !== "ring") ringOpen = null;
    if (keep !== "picker") pickerOpen = false;
    if (keep !== "history") closeHistory();
    if (tell) window.dispatchEvent(new Event("edgemate:close-menus"));
  }
  // The app on its way out: a name typed now would be lost. These only keep the title from being
  // edited; they never hold a Quit back.
  /** Ways out that still save the name being typed. */
  let savingToLeave = 0;
  /** Update was clicked and has not been answered yet (a second click does nothing). */
  let installing = false;
  /** Rust was told to quit (until `quit-blocked`). */
  let quitting = false;
  const onTheWayOut = () => savingToLeave > 0 || installing || quitting || update.state === "downloading";
  /** Save the name being typed before the app goes. False: not saved; the field is back. */
  async function nameSaved(): Promise<boolean> {
    const r = renaming;
    savingToLeave++;
    const ok = await endRename(true);
    savingToLeave--;
    if (!ok && r && !renaming && chat.convId === r.id) await editName(r);
    return ok;
  }
  async function installNow() {
    if (installing) return;
    installing = true;
    try {
      if (!(await nameSaved())) return;
      // These only open the release page.
      const stays = update.state === "install_failed" || (update.state === "available" && update.kind === "manual");
      quitting = !stays; // now: a quit-blocked that comes before the answer must win
      await api.installUpdate().catch((e) => { quitting = false; throw e; });
    } finally {
      installing = false;
    }
  }
  async function quitNow() {
    if (!(await nameSaved())) return;
    quitting = true;
    await api.quitApp(false).catch(() => { quitting = false; });
  }
  /** An answer of the unsaved-answers question, which goes at once (it cannot be put off any
   *  more) and comes back if the app stays. For an update Rust refuses while an answer runs. */
  async function quitAgain(force: boolean) {
    const n = quitBlocked;
    quitBlocked = null;
    if (!(await nameSaved())) { quitBlocked ??= n; return; }
    quitting = true;
    await api.quitApp(force, true).catch((e) => {
      quitting = false;
      if (e !== "busy") return;
      quitBlocked ??= n;
      showToast(t("updateBusy", lang), 4000);
    });
  }
  /** Edit the title in place (a chat not saved yet has none to change). */
  async function startRename() {
    if (renaming || onTheWayOut() || !saved.has(chat.convId)) return;
    closePopovers(null);
    await editName({ id: chat.convId, from: chatTitle, text: chatTitle });
  }
  async function editName(r: NonNullable<typeof renaming>) {
    composer?.focus(); // the title may hold the keyboard, and it goes away now
    renaming = r;
    await tick();
    titleInput?.focus();
    titleInput?.select();
  }
  function typeName(e: Event & { currentTarget: HTMLInputElement }) {
    if (!renaming) return;
    const el = e.currentTarget, at = el.selectionStart;
    const cut = cutName(el.value);
    // Never under an input method's hands: what it composes is cut when the name is saved.
    if (cut !== el.value && !(e as unknown as InputEvent).isComposing) { el.value = cut; el.setSelectionRange(at, at); }
    renaming.text = el.value;
  }
  /** The save under way (a second click must not overtake it). */
  let saving: Promise<boolean> = Promise.resolve(true);
  /** Enter, or the keyboard going elsewhere, saves; Esc does not. False: the name was not saved. */
  function endRename(save: boolean): Promise<boolean> {
    const r = renaming;
    if (!r) return saving;
    renaming = null;
    // Before the field is removed (its blur comes back here and finds nothing to do).
    if (document.activeElement === titleInput) composer?.focus();
    if (!save || r.text === r.from) return saving;
    const title = cutName(r.text.trim().replace(/\s+/g, " ")).trim();
    if (title === r.from) return saving;
    const before = named;
    if (title) named = { id: r.id, title }; // Rust's answer follows (an empty name gets the automatic one)
    // A save with no answer in 3 s counts as failed, so nothing waits for it forever (Rust's
    // own event shows the name if it was written after all).
    const late = new Promise<never>((_, fail) => setTimeout(() => fail("timeout"), 3000));
    const mine = Promise.race([api.renameConversation(r.id, title), late]).then(() => true, () => {
      if (named?.id === r.id && named.title === title) named = before;
      showToast(t("saveFailed", lang), 3000);
      return false;
    });
    saving = mine;
    void mine.then(() => { if (saving === mine) saving = Promise.resolve(true); }); // an old failure holds nothing up
    return mine;
  }
  function toggleHistory() {
    if (historyOpen) return closeHistory();
    historyOpen = true;
    closePopovers("history");
    refreshList();
  }
  function closeHistory() {
    if (!historyOpen) return;
    // Move focus before WebKit loses the focused search field on unmount, also when another
    // layer replaces History (a layer that wants the keyboard takes it after it mounts).
    restore(".hist");
    historyOpen = false;
    if (!histQuery) return;
    // The search ends with the panel.
    histQuery = "";
    clearTimeout(histTimer);
    clearTimeout(matchTimer);
    matchTimer = undefined;
    void refreshList();
  }
  /** Show a saved conversation (a running one keeps streaming into it). */
  async function openConv(id: string, restoring?: number) {
    closeHistory();
    const my = ++openSeq; // also cancels an open still loading
    if (id === chat.convId) { opening = null; return; }
    opening = id;
    const [c] = await sendings.read(() => Promise.all([readConv(id), readDraft(id)]));
    if (my === openSeq) opening = null;
    if (restoring !== undefined && (restoring !== leaseGeneration || composer?.draft().text || composer?.draft().atts.length)) return;
    if (!c || my !== openSeq) return; // a later open (or New chat) won
    saved.add(id);
    markUnsaved(id, !!c.unsaved);
    followedTurn = c.running ? (c.turn ?? null) : null;
    keepDraft(); // what was typed until now, in the chat being left
    stopFollowing(false);
    finalizing = null;
    closed = null;
    view++;
    closeLightbox(true);
    endRename(true);
    chat = { ...withSending(c), running: c.running };
    named = { id, title: freshTitle(c).title ?? "" };
    if (c.running) { follow(id); loadApprovals(id); }
    turns.reset();
    autoAnswer = false;
    agent = c.choice.agent;
    autoConv = null;
    convChoice = c.choice.model ? { model: c.choice.model, effort: c.choice.effort } : null;
    folder = c.folder === cfg?.default_cwd ? null : c.folder;
    savedFolder = c.folder;
    const d = drafts.get(id);
    composer?.setDraft(d.text, d.atts, true, d.held);
    api.openConversation(id).catch(() => {});
    loadCatalog(agent, true); // the cache only: opening a chat starts no CLI
    loadImages(id);
    queueMicrotask(() => chatEl && (chatEl.scrollTop = chatEl.scrollHeight));
  }
  /** Saved images are fetched when their conversation is shown. */
  /** Saved images are fetched when their conversation is shown, a few at a time, each shown
   *  as soon as it is read. */
  function loadImages(id: string) {
    const want = [...new Set(chat.messages.flatMap((m) => m.imagePaths ?? []))];
    trimImages(); // another chat's images may go now
    const got = new Map<string, string>();
    const v = view;
    const apply = () => {
      if (chat.convId !== id || view !== v) return;
      // Not read yet: "pending" (nothing shown); "" a file that could not be read.
      chat = { ...chat, messages: chat.messages.map((m) => (m.imagePaths?.length ? { ...m, images: m.imagePaths.map((q) => got.get(q) ?? "pending") } : m)) };
    };
    for (const p of want) {
      const known = imageUrls.get(p);
      if (known !== undefined) got.set(p, known);
    }
    apply();
    for (const p of want.filter((q) => !got.has(q))) {
      imageUrl(p).then((url) => {
        got.set(p, url);
        apply();
      });
    }
  }
  /** At most four reads at once; a read no longer wanted when its turn comes is skipped (null). */
  function limited<T>(job: () => Promise<T>, wanted: () => boolean): Promise<T | null> {
    return new Promise<T | null>((resolve) => {
      const run = () => {
        if (!wanted()) { resolve(null); imageQueue.shift()?.(); return; }
        imagesReading++;
        job().then(resolve).finally(() => {
          imagesReading--;
          imageQueue.shift()?.();
        });
      };
      if (imagesReading < 4) run();
      else imageQueue.push(run);
    });
  }
  /** Transcript images are small copies (the lightbox reads the original). */
  const THUMB = 480;
  /** Which file a shown small copy is (to read its original for the lightbox). */
  /** One read per image at a time; "" when the file could not be read. A missing or foreign file
   *  is remembered as such; a read that failed for now is tried again next time. */
  function imageUrl(p: string): Promise<string> {
    const have = imageUrls.get(p);
    if (have !== undefined) return Promise.resolve(have);
    let r = imageReads.get(p);
    if (!r) {
      const gen = imgGen;
      const wanted = () => chat.messages.some((m) => m.imagePaths?.includes(p));
      r = limited(
        () =>
          api.imageData(p, THUMB).then(
            (u) => ({ url: u ?? "", keep: true }),
            (e) => ({ url: "", keep: /not_found|bad_attachment/.test(String(e)) }),
          ),
        wanted,
      ).then((got) => {
        imageReads.delete(p);
        if (!got) return "";
        if (got.keep && gen === imgGen) remember(p, got.url);
        return got.url;
      });
      imageReads.set(p, r);
    }
    return r;
  }
  function remember(p: string, url: string) {
    imageUrls.set(p, url);
    imageBytes += url.length;
    trimImages();
  }
  /** Keep the cache within its bounds, never dropping an image of the chat on screen. */
  function trimImages() {
    if (imageUrls.size <= IMAGE_CACHE && imageBytes <= IMAGE_BYTES) return;
    const shown = new Set(chat.messages.flatMap((m) => m.imagePaths ?? []));
    for (const [k, v] of imageUrls) {
      if (imageUrls.size <= IMAGE_CACHE && imageBytes <= IMAGE_BYTES) break;
      if (!shown.has(k)) {
        imageUrls.delete(k);
        imageBytes -= v.length;
      }
    }
  }
  /** Drop every cached image the chat on screen does not show. */
  function dropUnshownImages() {
    const shown = new Set(chat.messages.flatMap((m) => m.imagePaths ?? []));
    for (const [k, v] of imageUrls) {
      if (!shown.has(k)) { imageUrls.delete(k); imageBytes -= v.length; }
    }
  }
  let previewSeq = 0;
  function closeLightbox(hiding = false) {
    previewSeq++;
    if (!hiding && lightbox) restore(".lb");
    lightbox = null;
  }
  /** The lightbox shows the small copy at once and the original (its file `path`) once read. */
  function openLightbox(url: string, label: string, path?: string) {
    const seq = ++previewSeq, id = chat.convId;
    rememberTrigger();
    clearDocumentCaret();
    lightbox = { url, label };
    if (!path) return;
    api.imageData(path).then((full) => { if (previewSeq === seq && chat.convId === id) lightbox = { url: full, label }; }, () => {});
  }
  /** The model of an answer by its catalog name when known (this folder's catalog first: another
   *  project may name a model differently). */
  function answerModel(m: (typeof chat.messages)[number]): string {
    if (m.role !== "assistant" || !m.agent || !m.model) return "";
    return folderCatalogs[m.agent]?.models.find((x) => x.id === m.model)?.name ?? Object.values(catalogs).filter((c) => c.agent === m.agent).flatMap((c) => c.models).find((x) => x.id === m.model)?.name ?? m.model;
  }
  const answerAgent = (m: (typeof chat.messages)[number]) => (m.role === "assistant" ? (m.agent ?? agent) : null);
  /** Images finished for a chat the user left go to that chat's draft. */
  function orphan(placeId: number, atts: Att[], mentions: string[]) {
    placeInDrafts(drafts, placeId, atts, mentions);
    checkpoint();
  }
  const deleteError = (e: unknown, key: MsgKey) => {
    const s = String(e);
    showToast(t(s.includes("storage_unavailable") ? "err_storage" : s.includes("cleanup_partial") ? "err_cleanup" : key, lang), 4000);
  };
  async function removeConv(id: string) {
    await api.deleteConversation(id).catch((e) => deleteError(e, "err_delete"));
  }
  async function removeAll() {
    await api.deleteAllConversations().catch((e) => deleteError(e, "err_delete_some"));
  }
  // Background commands still running, per chat (also chats not on screen; kept across navigation).
  let backgrounds = $state<Record<string, Record<string, TaskInfo>>>({});
  function putBackground(all: Record<string, Record<string, TaskInfo>>, e: Extract<AgentEvent, { type: "task" }>) {
    const mine = { ...(all[e.conv_id] ?? {}) };
    if (e.background && e.state === "running") mine[e.id] = { id: e.id, kind: e.kind, title: e.title, background: true, state: e.state, detail: e.detail };
    else delete mine[e.id];
    return { ...all, [e.conv_id]: mine };
  }
  // Messages typed while an answer runs, per chat: one goes after each turn, in order.
  let queues = $state<Record<string, Queue>>({});
  const queueOf = (id: string): Queue => queues[id] ?? emptyQueue();
  const setQueue = (id: string, q: Queue) => { queues = { ...queues, [id]: q }; };
  let queueSeq = 0;
  /** Enter while the answer runs: the message waits for the turn to end. */
  function queueMessage(raw: string, atts: Att[]): boolean {
    const q = queueAdd(queueOf(chat.convId), "q" + ++queueSeq, raw, atts);
    if (!q) { showToast(t("queueFull", lang), 3000); return false; }
    setQueue(chat.convId, q);
    return true;
  }
  /** A turn of the chat on screen ended: the next queued message goes, unless the turn was
   *  stopped or failed (the queue then waits for the user, keeping its messages). */
  function turnEnded(convId: string, ok: boolean) {
    if (!ok) sendings.park(convId);
    const q = queueOf(convId);
    if (!q.items.length) return;
    if (!ok) { setQueue(convId, pauseQueue(q)); return; }
    queueMicrotask(() => sendFromQueue(convId));
  }
  /** A queued row is about to go: the focus leaves the list first (to the composer when it was
   *  the last row), as a removed focused control crashes WebKitGTK's accessibility layer. */
  function leaveQueue(convId: string) {
    const list = document.querySelector(".queue");
    if (!list || !list.contains(document.activeElement)) return;
    if (queueOf(convId).items.length <= 1) composer?.focusEditor();
    else (list as HTMLElement).focus({ preventScroll: true });
  }
  function sendFromQueue(convId: string, id?: string) {
    if (chat.convId !== convId || chat.running) return;
    const q = queueOf(convId);
    const item = id ? q.items.find((i) => i.id === id) : firstReady(q);
    if (!item) return;
    // Queued for another agent than the chat's now: a `/` command it does not run waits, paused.
    if (!sendableNow(item.raw, agent, catalog?.commands ?? [])) { setQueue(convId, pauseQueue(q)); showToast(t("queuedNotForAgent", lang, { agent: agentName }), 5000); return; }
    // Written into another agent's answer: it goes to this one only when the user sends it.
    if (item.agent && item.agent !== agent) { setQueue(convId, pauseQueue(q)); showToast(t("queuedForOther", lang, { agent: agentName, other: agentMeta(item.agent).name }), 6000); return; }
    leaveQueue(convId);
    setQueue(convId, queueRemove(q, item.id));
    // Refused before it left (catalog not ready, images not accepted...): it stays queued, paused.
    if (!send(item.raw, item.atts, true)) {
      const now = queueOf(convId);
      setQueue(convId, pauseQueue({ ...now, items: [item, ...now.items] }));
    }
  }
  /** Ctrl+Enter or the row's send button: into the running answer now, or a plain send when
   *  nothing runs. A message the agent could not take goes back to the front of the queue. */
  // Messages on their way into a running answer.
  const sendings = createSendings();
  const readConv = (id: string) => sendings.read(() => api.loadConversation(id).catch(() => null));
  /** A chat read from the history, with the messages still being sent into its answers. */
  const withSending = (c: api.Conversation): ChatState => keepSending(chatFromStored(c), sendings.of(c.id));
  function sendNow(raw: string, atts: Att[]): boolean {
    if (!chat.running) return send(raw, atts);
    const convId = chat.convId;
    closeCard();
    // The answer is about to be cut: controls that move to another part must not hold the focus.
    if (chatEl?.contains(document.activeElement)) editor()?.focus({ preventScroll: true });
    const id = crypto.randomUUID();
    const answer = chat.messages.at(-1);
    // A turn the agent started by itself has no id here: it is known by its agent.
    const to = { id, agent: answer?.agent ?? agent, turn: following === convId || finalizing === convId ? followedTurn : autoAnswer ? null : turns.target().id };
    chat = steerMessage(chat, raw, atts.map((a) => a.url), id);
    // This very message (not one with the same text) is taken back if the agent refuses it.
    const mine = chat.messages.at(-2);
    followEnd(3);
    const entry = mine && sendings.add(convId, mine, chat.messages.filter((m) => m.role === "assistant").length - 1);
    api.steerPrompt(convId, plainText(raw), raw, imagesInOrder(atts), { ...to, at: [mine?.at?.text ?? 0, mine?.at?.tools ?? 0] }).then(() => {
      if (entry) sendings.took(entry);
    }, (err) => {
      if (entry && !sendings.refused(entry)) return;
      if (chat.convId === convId && mine && chat.messages.includes(mine)) {
        // Its row and the answer's part after it go away: the focus leaves them first.
        if (chatEl?.contains(document.activeElement)) editor()?.focus({ preventScroll: true });
        chat = { ...chat, messages: chat.messages.filter((m) => m !== mine) };
      }
      const q = queueOf(convId);
      setQueue(convId, { ...q, items: [{ id: "q" + ++queueSeq, raw, atts, agent: to.agent }, ...q.items] });
      const unsure = String(err).includes("unconfirmed");
      if (entry?.parked || unsure) setQueue(convId, pauseQueue(queueOf(convId)));
      if (String(err).includes("no_turn")) {
        // The turn ended first: it goes as a new message, unless the user stopped that turn or it failed.
        if (!entry?.parked && chat.convId === convId && !chat.running) sendFromQueue(convId);
      }
      else showToast(t(unsure ? "steerUnconfirmed" : "steerFailed", lang), unsure ? 8000 : 4000);
    });
    return true;
  }
  function sendQueuedNow(id: string) {
    const convId = chat.convId;
    const before = queueOf(convId);
    const r = queueTake(before, id);
    if (!r.item) return;
    if (!sendableNow(r.item.raw, agent, catalog?.commands ?? [])) { showToast(t("queuedNotForAgent", lang, { agent: agentName }), 5000); return; }
    if (r.queue.items.length === 0) leaveQueue(convId);
    setQueue(convId, r.queue);
    // Not sent (images this model takes none of, an agent switch under way...): it stays, paused.
    if (!sendNow(r.item.raw, r.item.atts)) setQueue(convId, pauseQueue(before));
  }
  /** Ctrl+Enter with nothing typed: the first queued message goes now. */
  function sendFirstNow() {
    const first = queueOf(chat.convId).items[0];
    if (first) sendQueuedNow(first.id);
  }
  function editQueued(id: string) {
    const convId = chat.convId;
    const r = queueTake(queueOf(convId), id);
    if (!r.item || !composer) return;
    setQueue(convId, r.queue);
    const m = mergeDraft({ text: r.item.raw, atts: r.item.atts }, composer.draft());
    composer.setDraft(m.text, m.atts);
    if (m.dropped) showToast(t("tooManyImages", lang), 4000);
  }
  /** False when the dock refuses the send (the composer then keeps the draft). `raw` keeps the
   *  image markers: the transcript and a refused send use it, the agent gets the plain text. */
  function send(raw: string, atts: Att[] = [], fromQueue = false): boolean {
    const text = plainText(raw);
    if (!ready || switching) return false;
    // Images and skills depend on this folder's catalog (read, not failed): ask for it first.
    if (catalog?.status !== "ready" && (atts.length || (agent === "codex" && /(^|\s)\$\S/.test(text)))) {
      loadCatalog(agent);
      showToast(t("catalogLoading", lang), 3000);
      return false;
    }
    if (atts.length && !imagesAllowed(catalog, choice)) {
      showToast(t("notice_images_unsupported", lang), 4000);
      return false;
    }
    if (startCfg && autoConv === chat.convId) {
      // The first message never goes to an agent the start rule has not settled or would not pick.
      if (!startSettled) { showToast(t("startChecking", lang), 3000); return false; }
      const want = startAgent(startCfg.def, startCfg.last, known);
      if (want !== agent) { showToast(t("startElsewhere", lang, { agent: agentName, other: agentMeta(want).name }), 5000); return false; }
    }
    closeCard(); // only a send that goes ahead takes the card away
    autoConv = null;
    chat = userMessage(chat, raw, atts.map((a) => a.url), { agent, model: choice?.model ?? null });
    // Whoever sends wants to see the message and its answer, wherever they were reading.
    const readingAt = chatEl?.scrollTop ?? null;
    tick().then(() => { if (chatEl) chatEl.scrollTop = chatEl.scrollHeight; });
    // This send's own message (a refusal undoes only it) and what it was written for.
    const mine = chat.messages.findLast((m) => m.role === "user");
    const ctx = { agent, folder, choice: convChoice };
    const convId = chat.convId;
    if (unsavedId === convId) unsavedId = null;
    finalizing = null;
    closed = null;
    const skills = agent === "codex" ? skillRefs(text, catalog?.skills ?? []) : [];
    // Rust learns the chat on screen before the send (a later navigation always comes after).
    api.openConversation(convId).catch(() => {});
    const req = nextRequestId();
    const sent = api.sendPrompt(convId, agent, text, folder, { req, fresh: !saved.has(convId), raw, images: imagesInOrder(atts), skills, model: choice?.model ?? null, effort: choice?.effort ?? null });
    turns.begin(sent, req, convId);
    autoAnswer = false;
    pending.add(convId);
    queueMicrotask(checkpoint);
    sent.then(() => { saved.add(convId); pending.delete(convId); checkpoint(); }, () => {
      pending.delete(convId);
      queueMicrotask(checkpoint);
    });
    sent.catch((err) => {
      // Refused before the agent got it (every refusal is: a started turn reports by events).
      // Nothing of it is lost: this send's own message is undone and its text and images go
      // back to its chat's draft, before whatever was typed there since.
      const e = String(err);
      const why: MsgKey | "stopped" = e.includes("busy") ? "err_busy" : e.includes("slot_soon") ? "err_slot_soon" : e.includes("limit") ? "err_limit" : e.includes("bad_attachment") ? "attachmentMissing" : e.includes("history_failed") ? "err_history" : e.includes("storage_unavailable") ? "err_storage" : e.includes("catalog_unknown") || e.includes("skill_unknown") ? "catalogLoading" : e.includes("not_found") ? "err_gone" : e.includes("stopped") ? "stopped" : e.includes("use_switch") ? "err_use_switch" : "err_send";
      if (e.includes("catalog_unknown") || e.includes("skill_unknown")) loadCatalog(ctx.agent);
      const unsaved = !saved.has(convId);
      sendings.park(convId);
      setQueue(convId, pauseQueue(queueOf(convId))); // one of them may be back already
      let dropped = 0;
      if (chat.convId === convId) {
        if (mine) {
          chat = removeTurn(chat, mine);
          // The refused message is gone again: back to where the reader was (if still at the end).
          tick().then(() => {
            if (chatEl && readingAt !== null && chat.convId === convId && chatEl.scrollHeight - chatEl.scrollTop - chatEl.clientHeight < 4) chatEl.scrollTop = readingAt;
          });
        }
        if (fromQueue) {
          // A queued message refused by Rust waits at the front of its queue (paused).
          const q = queueOf(convId);
          setQueue(convId, pauseQueue({ ...q, items: [{ id: "q" + ++queueSeq, raw, atts }, ...q.items] }));
        } else if (composer) {
          const m = mergeDraft({ text: raw, atts }, composer.draft());
          composer.setDraft(m.text, m.atts);
          if (m.dropped) dropped = m.dropped;
        }
        // A first send refused: the chat is an unsent new one again.
        if (unsaved && chat.messages.length === 0) unsavedId = convId;
      } else {
        const d = drafts.get(convId);
        const m = mergeDraft({ text: raw, atts }, d);
        if (m.dropped) dropped = m.dropped;
        drafts.set(convId, unsaved ? { ...d, text: m.text, atts: m.atts, ctx: d.ctx ?? ctx } : { ...d, text: m.text, atts: m.atts });
        // An unsent new chat stays reachable: the New chat slot, or after it.
        if (unsaved) {
          if (!unsavedId) unsavedId = convId;
          else if (unsavedId !== convId && !unsent.includes(convId)) unsent.push(convId);
        }
      }
      if (why !== "stopped") showToast(t(why, lang), 4000); // the user stopped it: nothing to say
      if (dropped) showToast(t("tooManyImages", lang), 4000);
    });
    return true;
  }
  /** Rust owns the config: the page shows what Rust stored, never its own copy. */
  function applyStored(p: Promise<api.AppConfig>) {
    p.then(applyCfg).catch(() => {});
  }
  /** What Rust stored (from a command's answer or `config-updated`) is what the page shows, language included. */
  function applyCfg(c: api.AppConfig) {
    cfg = c;
    const def = c.default_agent ?? c.last_agent ?? "agy", last = c.last_agent ?? null;
    if (startCfg?.def !== def || startCfg?.last !== last) startCfg = { def, last };
    glassPreview = null;
    lang = c.language === "system" ? detectLanguage(navigator.language) : c.language;
  }
  /** The model/level becomes the agent's default and the open conversation's choice. */
  function saveChoice(c: Choice) {
    convChoice = c;
    if (chat.messages.length && saved.has(chat.convId)) {
      api.setChoice(chat.convId, { agent, model: c.model, effort: c.effort }).catch((e) => showToast(t(String(e).includes("busy") ? "err_busy" : "err_history", lang), 3000));
    }
    if (!cfg) return;
    applyStored(api.setAgentChoice(agent, c.model, c.effort));
  }
  /** Another agent continues the same chat: nothing is sent or shown now; the next message carries
   *  the earlier conversation to it (handoff, in Rust) and brings the switch line. */
  async function pickAgent(k: api.AgentKind): Promise<boolean> {
    if (k === agent) autoConv = null; // picking the agent on screen is a choice too
    if (k === agent || switching) return false; // one change at a time
    if (!canSwitchAgent(chat)) { showToast(t("err_busy", lang), 3000); return false; }
    clearDocumentCaret();
    if (chat.messages.length) {
      const c = cfg?.choices?.[k];
      const convId = chat.convId;
      // Applied only once Rust recorded it (a refused switch changes nothing); no send meanwhile.
      switching = true;
      const err = await api.switchAgent(convId, { agent: k, model: c?.model ?? null, effort: c?.effort ?? null }).then(() => null, (e) => String(e));
      switching = false;
      if (err !== null) { showToast(t(err.includes("busy") ? "err_busy" : err.includes("storage_unavailable") ? "err_storage" : "err_history", lang), 3000); return false; }
      if (chat.convId !== convId) return false;
      // No line yet: "Claude → Codex" is drawn with the next message sent (userMessage).
    }
    agent = k;
    autoConv = null;
    convChoice = null;
    // The quota card offered this very switch ("Use another agent"): it has done its job.
    if (chat.error?.code === "quota_exceeded") chat = { ...chat, error: undefined };
    if (cfg) applyStored(api.setLastAgent(k));
    return true;
  }
  function pickModel(id: string) {
    if (chat.running || switching) return;
    clearDocumentCaret();
    autoConv = null; // a model is a choice of its agent
    saveChoice({ model: id, effort: effortForModel(catalog, id, choice?.effort ?? null) });
    pickerOpen = false;
    composer?.focus();
  }
  function pickEffort(e: string) {
    if (chat.running || switching) return;
    if (choice) { autoConv = null; saveChoice({ model: choice.model, effort: e }); }
  }
  /** Edgemate's own / commands. */
  function local(cmd: string) {
    if (cmd === "model") openPicker();
    else if (cmd === "resume") { if (!historyOpen) toggleHistory(); }
    else newChat();
  }
  /** Permission requests answered and on their way to the CLI (their cards wait to go). */
  let approvalBusy = $state<Set<string>>(new Set());
  /** Requests answered here: a waiting list read before the answer never brings them back. */
  const approvalsDone = new Set<string>();
  function answerApproval(id: string, a: "once" | "always" | "deny") {
    // The pressed button is disabled next: the focus goes to the editor first (WebKitGTK).
    if (document.activeElement?.closest(".ap-card")) editor()?.focus({ preventScroll: true });
    approvalBusy = new Set([...approvalBusy, id]);
    // A request no longer waiting (Stop came first) is not an error: its card goes with the event.
    api.answerApproval(chat.convId, id, a).catch((e) => {
      // Already answered (Stop came first): its card goes with the event. Anything else: try again.
      if (!String(e).includes("not_found")) { const b = new Set(approvalBusy); b.delete(id); approvalBusy = b; }
    });
  }
  /** Which of `/usage`, `/status`, `/context` is shown, for which agent: local, never sent, stored
   *  or checkpointed. The card itself follows the data as it arrives (a quota read, the context). */
  let cardFor = $state<{ cmd: Card["cmd"]; agent: api.AgentKind } | null>(null);
  const card = $derived.by((): Card | null => {
    if (!cardFor) return null;
    const k = cardFor.agent;
    if (cardFor.cmd === "usage") return usageCard(k, quotas.find((q) => q.agent === k), nowSec, lang);
    if (cardFor.cmd === "context") return contextCard(k, ctxState, lang);
    return statusCard(k, providers.find((p) => p.agent === k), choice?.model ?? null, choice?.effort ?? null, savedFolder ?? folder ?? cfg?.default_cwd ?? "", ctxState, lang);
  });
  /** Agents whose CLI was opened in a terminal (with the folder): their sign-in and catalog are
   *  re-read when the dock is shown or gets the focus back. */
  const pendingRefresh = new Map<api.AgentKind, string | null>();
  function refreshAfterTerminal() {
    for (const [k, f] of pendingRefresh) {
      api.refreshProvider(k).then((p) => (providers = putBy(providers, p))).catch(() => {});
      api.refreshCatalog(k, f).catch(() => {});
    }
    pendingRefresh.clear();
  }
  /** Settings opens on this tab (`/login`, `/logout` go to Provider). */
  let settingsTab = $state<"general" | "provider">("general");
  /** The end of the transcript into view once it is drawn (a card waiting for the user). */
  function scrollToEnd() {
    tick().then(() => { if (chatEl) chatEl.scrollTop = chatEl.scrollHeight; });
  }
  /** Show a card: whoever asked wants to see it, wherever they were reading. */
  function showCard(cmd: Card["cmd"]) {
    cardFor = { cmd, agent };
    tick().then(() => { if (chatEl && cardFor) chatEl.scrollTop = chatEl.scrollHeight; });
  }
  function closeCard() {
    // A focused close button must not be removed under the focus (WebKitGTK): the editor first.
    if (document.activeElement?.closest(".cmdcard")) editor()?.focus({ preventScroll: true });
    cardFor = null;
  }
  $effect(() => {
    chat.convId;
    untrack(closeCard);
  });
  /** A `/` command the dock answers itself, or one only the agent's own TUI has. */
  function command(c: SlashCommand) {
    if (c.tier === "terminal") {
      const k = agent;
      const f = folder ?? null;
      api.openCliTerminal(k, chat.convId, f).then(
        () => { pendingRefresh.set(k, f); showToast(t("openedTerminal", lang, { agent: agentMeta(k).name, cmd: "/" + c.name }), 6000); },
        (e) => {
          const s = String(e);
          showToast(t(s.includes("not_found") ? "err_not_found" : s.includes("bad_folder") ? "terminalNoFolder" : "terminalFailed", lang), 4000);
          // The command goes back to the editor, unless something was typed there since.
          const d = composer?.draft();
          if (d && d.text.trim() === "" && d.atts.length === 0) composer?.setDraft("/" + c.name);
        },
      );
      return;
    }
    switch (c.name) {
      case "usage":
        showCard("usage");
        askQuota();
        return;
      case "status":
        showCard("status");
        // The sign-in state is read at start and in Settings: read it now if the dock has none yet.
        {
          const k = agent;
          const st = providers.find((p) => p.agent === k)?.auth_status;
          if (st === undefined || st === "loading") api.refreshProvider(k).then((p) => (providers = putBy(providers, p))).catch(() => {});
        }
        return;
      case "context":
        showCard("context");
        return;
      case "login":
        // Already signed in: the Provider tab shows it; a second sign-in is never started.
        if (providers.find((p) => p.agent === agent)?.auth_status !== "signed_in") startLogin(agent);
        settingsTab = "provider";
        void openSettings().then(() => { if (!settingsOpen) settingsTab = "general"; });
        return;
      case "logout":
        settingsTab = "provider";
        void openSettings().then(() => { if (settingsOpen) logoutAsk = agent; else settingsTab = "general"; });
        return;
      default:
        local(c.name);
    }
  }
  /** Collapsed to a thin rail: the content stays mounted (drafts, scroll, the running chat) and is only hidden. */
  let collapsed = $state(false);
  /** The rail is drawn a moment before the content hides, so the keyboard has somewhere visible to go. */
  let railShown = $state(false);
  /** The window is narrow: the rail may show (it fades in then). */
  let railReady = $state(false);
  let collapsing = false;
  /** Drops the second press of a double-click on a rail button: it would hit the open dock. */
  const secondPress = new SecondPressGuard();
  function guardSecondPress(e: MouseEvent) {
    if (!secondPress.drops(e, !!(e.target as Element).closest(".rail button"))) return;
    e.preventDefault();
    e.stopPropagation();
  }
  /** Collapsing and expanding work like hide and show: the window changes at once (its own
   *  animation belongs to the window manager, so nothing here moves the content around it), and
   *  what appears afterwards comes in with the same short fade as the dock does when shown. */
  async function setCollapsed(on: boolean): Promise<boolean> {
    if (collapsed === on) return true;
    if (collapsing) return false;
    collapsing = true;
    try {
      closePopovers(null);
      closeLightbox(true);
      if (on) {
        // The rail takes the keyboard before the editor hides (a hidden focused editor loses the
        // focus inside WebKit), but stays invisible until the window is narrow.
        railShown = true;
        railReady = false;
        await tick();
        dockEl.querySelector<HTMLElement>(".rail")?.focus(); // the rail itself: a button would show a focus ring
        collapsed = true;
        const ok = await api.setDockCollapsed(true).then(() => true, () => false);
        if (!ok) {
          collapsed = false;
          await tick();
          composer?.focus();
          railShown = false;
          showToast(t("saveFailed", lang), 3000);
          return false;
        }
        railReady = true; // the rail fades in (CSS) in the window that is now narrow
        return true;
      }
      const ok = await api.setDockCollapsed(false).then(() => true, () => false);
      if (!ok) { secondPress.reset(); showToast(t("saveFailed", lang), 3000); return false; }
      // The editor takes the keyboard before the rail (which may hold it) goes away.
      collapsed = false;
      await tick();
      composer?.focus();
      railShown = false;
      railReady = false;
      slideIn(); // the same entrance as a shown dock
      return true;
    } finally {
      collapsing = false;
    }
  }
  async function expandThen(action: () => void) {
    if (await setCollapsed(false)) action();
  }
  /** The picker only opens between turns (agent, model and effort are fixed while answering). */
  function openPicker() {
    if (chat.running) return;
    clearDocumentCaret();
    closePopovers("picker");
    pickerOpen = true;
    for (const a of ["agy", "codex", "claude"] as const) loadCatalog(a); // a CLI may have been installed or signed in since
  }
  function stop() {
    const convId = chat.convId;
    // A Stop is often a change of plan: what was queued waits for the user.
    setQueue(convId, pauseQueue(queueOf(convId)));
    sendings.park(convId);
    const t = turns.target();
    // Not acknowledged yet: stop the request itself (Rust never starts it, or stops its turn).
    // Not acknowledged yet: Rust stops the request (also if it has not arrived); once the turn id
    // is known it is stopped again by that id.
    if (!t.settled && t.req !== null) { api.cancelPrompt(convId, null, t.req); turns.stopRequested(); return; }
    // A turn the agent started by itself (no send of ours): stopped by the chat.
    if (autoAnswer && chat.running) { api.cancelPrompt(convId, null, null); return; }
    if (t.id !== null) { api.cancelPrompt(convId, t.id); return; }
    // A reopened chat still replying: the turn its snapshot showed (never a later one).
    if ((following === convId || finalizing === convId) && followedTurn !== null) { api.cancelPrompt(convId, followedTurn); return; }
    // A turn the agent started by itself (no send of ours): stopped by the chat.
    if (chat.running) api.cancelPrompt(convId, null, null);
  }
  async function chooseFolder() {
    if (!canChangeFolder(chat)) return;
    const seq = openSeq, id = chat.convId;
    const f = await api.pickFolder().catch(() => null);
    if (f && seq === openSeq && id === chat.convId && canChangeFolder(chat)) {
      folder = f;
      loadCatalog(agent); // project commands and skills come from the chosen folder
    }
  }
  /** The panel replaces every popover (also when the tray asks for it). */
  async function openSettings() {
    // A panel under the collapsed rail would be invisible and still take Esc: expand first.
    if (collapsed && !(await setCollapsed(false))) return;
    closePopovers(null);
    settingsOpen = true;
    const generation = layerGeneration, hidden = hideTick;
    tick().then(() => {
      if (settingsOpen && generation === layerGeneration && hidden === hideTick)
        dockEl?.querySelector<HTMLElement>(".settings")?.focus(); // the panel itself: a button would show a focus ring after a mouse click
    });
  }
  function closeSettings() {
    settingsTab = "general";
    glassPreview = null;
    settingsOpen = false;
    const generation = ++layerGeneration, hidden = hideTick;
    tick().then(() => {
      if (generation === layerGeneration && hidden === hideTick && document.activeElement === document.body)
        (available(trigger) ? trigger : editor())?.focus();
    });
  }
  async function copyHint(h: string) {
    try { await navigator.clipboard.writeText(h); showToast(t("copied", lang), 1200); } catch { showToast(t("copyFailed", lang), 2000); }
  }
  $effect(() => {
    if (chat.error?.code !== "not_found") {
      installInfo = null;
      return;
    }
    const forAgent = agent;
    let stale = false;
    installInfo = null;
    api.installHint?.(forAgent)?.then((h) => { if (!stale) installInfo = h; }).catch(() => {});
    return () => { stale = true; };
  });
</script>

<div class={["dock", dockClass(glassKind), away && "away", settingsOpen && cfg && "in-settings", collapsed && "collapsed"]} bind:this={dockEl} onpointerdowncapture={guardSecondPress} onmousedowncapture={guardSecondPress} onpointerupcapture={guardSecondPress} onmouseupcapture={guardSecondPress} onclickcapture={guardSecondPress} ondblclickcapture={guardSecondPress} style={(glassKind === "image" && bg ? `background-image:url(${bg});` : "") + `--acc:${meta.accent};--ov:${overlayAlphaFor(glassKind, glassPreview ?? cfg?.glass_opacity ?? 70).toFixed(3)}`}>
  {#if bounds && !railShown}
    <ResizeHandle {lang} {bounds} {nativeDrag} width={cfg?.dock_width ?? 420} onpreview={(w) => { api.setDockWidth(w, false).catch(() => {}); }} oncommit={(w) => { api.setDockWidth(w, true).catch(() => showToast(t("saveFailed", lang), 3000)); }} />
  {/if}
  {#if railShown}
    <!-- A double-click on the rail's empty space expands it too (the buttons keep their own action). -->
    <div class={["rail", railReady && "ready"]} tabindex="-1" role="toolbar" aria-orientation="vertical" aria-label={t("expandDock", lang)} ondblclick={(e) => { if (!(e.target as Element).closest("button")) void setCollapsed(false); }}>
      <button class="ib" type="button" title={t("expandDock", lang)} aria-label={t("expandDock", lang)} onclick={() => setCollapsed(false)}>
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M11 6l-6 6 6 6M18 6l-6 6 6 6"/></svg>
      </button>
      <button class="ib" type="button" title={t("newChat", lang)} aria-label={t("newChat", lang)} onclick={() => expandThen(newChat)}>
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M12 5v14M5 12h14"/></svg>
      </button>
      <button class="ib" type="button" title={t("history", lang)} aria-label={t("history", lang)} onclick={() => expandThen(toggleHistory)}>
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/></svg>
      </button>
      <button class="ib railagent" class:run={chat.running} type="button" title={agentName} aria-label={t("expandDock", lang)} onclick={() => setCollapsed(false)}><img class="agico" class:inv={meta.invert} src={meta.icon} alt="" /></button>
    </div>
  {/if}
  <div class="head">
    <button class="ib collapse-toggle" type="button" title={t("collapseDock", lang)} aria-label={t("collapseDock", lang)} onclick={() => setCollapsed(true)}>
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 6l6 6-6 6M13 6l6 6-6 6"/></svg>
    </button>
    {#if renaming}
      <input class="ctitle ctedit" type="text" spellcheck="false" aria-label={t("chatName", lang)} bind:this={titleInput} value={renaming?.text ?? ""} oninput={typeName} onblur={() => endRename(true)}
        onkeydown={(e) => { if (e.key === "Enter" && !e.isComposing && e.keyCode !== 229) { e.preventDefault(); endRename(true); } }} />
    {:else if chat.messages.length}
      <!-- A button, so a press never moves the caret out of the editor; a keyboard press (detail 0) edits too. -->
      <button class="ctitle ctname" type="button" title={chatTitle + "\n" + t("renameHint", lang)} ondblclick={startRename} onclick={(e) => { if (e.detail === 0) void startRename(); }}>{chatTitle}</button>
    {:else}
      <div class="ctitle">{chatTitle}</div>
    {/if}
    <button class="ib" type="button" title={t("newChat", lang)} aria-label={t("newChat", lang)} onclick={newChat}>
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M12 5v14M5 12h14"/></svg>
    </button>
    <button class="ib history-toggle" type="button" title={t("history", lang)} aria-label={t("history", lang)} aria-expanded={historyOpen} onclick={toggleHistory}>
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="8.5"/><path d="M12 7.5V12l3 2"/></svg>
    </button>
    <div class="menuwrap">
      <button class="ib" type="button" title={t("menu", lang)} aria-label={t("menu", lang)} aria-expanded={menuOpen} onclick={() => { menuOpen = !menuOpen; if (menuOpen) closePopovers("menu"); }}>
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.7 1.7 0 0 0 .3 1.8l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.8-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.8.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.8 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.8l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.8.3H9a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.8-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.8V9a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z"/></svg>
      </button>
      {#if menuOpen}
        <div class="menu" role="menu">
          <button type="button" role="menuitem" onclick={() => { menuOpen = false; api.hideDock(); }}>{t("hideDock", lang)} <small>{cfg?.hotkey_toggle ?? defHotkeys.toggle}</small></button>
          <button type="button" role="menuitem" onclick={openSettings}>{t("settings", lang)}</button>
          <button type="button" role="menuitem" onclick={() => { menuOpen = false; void quitNow(); }}>{t("quit", lang)}</button>
        </div>
      {/if}
    </div>
  </div>
  <div class="toasts">
  {#if hotkeyWarn}
    <div class="toast persist">
      <span>{t("hotkeyError", lang, { message: hotkeyWarn })}</span>
      <button type="button" class="ib sm" aria-label={t("dismiss", lang)} onclick={() => (hotkeyWarn = null)}><Icon name="x" /></button>
    </div>
  {:else if toast}<div class="toast">{toast}</div>{/if}
  {#if quitBlocked !== null}
    <div class="toast persist quitask" role="alertdialog">
      <span>{t("quit_blocked", lang, { n: String(quitBlocked) })}</span>
      <button type="button" class="qa" aria-label={t("quit_retry", lang)} onclick={() => quitAgain(false)}>{t("quit_retry", lang)}</button>
      <button type="button" class="qa" aria-label={t("quit_stay", lang)} onclick={() => (quitBlocked = null)}>{t("quit_stay", lang)}</button>
      <button type="button" class="qa" aria-label={t("quit_anyway", lang)} onclick={() => quitAgain(true)}>{t("quit_anyway", lang)}</button>
    </div>
  {/if}
  </div>
  {#if unsavedChats.includes(chat.convId)}
    <div class="toast persist unsaved" role="status">{t("history_unsaved", lang)}</div>
  {/if}
  <Recent {lang} items={convs} current={chat.convId} onopen={openConv} safe={editor} />
  <div class="chat" bind:this={chatEl}>
    {#if chat.messages.length === 0}
      <div class="empty">
        {#if welcome.length < 2}<img class="agico big" class:inv={meta.invert} src={meta.icon} alt="" /><div>{t("newChatWith", lang, { agent: agentName })}</div>{/if}
        {#if welcome.length}
          <div bind:this={welcomeEl}><Welcome {lang} agents={welcome} hints={installHints} {checking} oncheck={recheck} oncopy={copyHint} /></div>
        {:else if signedOut}
          <div class="signcard"><div>{t("notSignedIn", lang, { agent: agentName })}</div><SignIn {lang} {agent} status={providers.find((p) => p.agent === agent)} tried={loginTried === agent} onlogin={startLogin} oncancel={stopLogin} oncopy={copyHint} /></div>
        {/if}
      </div>
    {/if}
    {#each transcript(chat.messages, chat.running) as { m, key, from, live, whole } (chat.convId + ":" + key)}
      <Message role={m.role} text={m.text} agentName={m.role === "assistant" && m.agent ? agentMeta(m.agent).name : agentName} agent={answerAgent(m)} modelName={answerModel(m)} status={m.status} {lang} activity={summarizeActivity(m.tools)} tools={m.tools} startedAt={m.startedAt} elapsedMs={m.elapsedMs} thinking={m.thinking ?? false} tasks={m.tasks ?? []} plan={m.plan} agentStatus={m.agentStatus} now={nowMs} running={live} {whole} images={m.images ?? []} paths={m.imagePaths ?? []} onimage={openLightbox} {from} {folder} convId={chat.convId} />
    {/each}
    {#each chat.approvals ?? [] as ap (ap.id)}
      <ApprovalCard {lang} {agentName} kind={ap.kind} title={ap.title} always={ap.always} once={ap.once ?? true} busy={approvalBusy.has(ap.id)} {folder} onanswer={(a) => answerApproval(ap.id, a)} />
    {/each}
    {#if card}<CommandCard {card} {lang} onclose={closeCard} />{/if}
    {#if chat.error}
      <div class="err">
        <div>{t(`err_${chat.error.code}` as MsgKey, lang)}</div>
        {#if chat.error.hint}
          <div style="margin-top:6px">{t("runThis", lang)}</div>
          <button type="button" class="hintcmd" title={t("copy", lang)} onclick={() => copyHint(chat.error!.hint!)}><code>{chat.error.hint}</code></button>
        {/if}
        {#if chat.error.code === "not_found" && installInfo && installLine(installInfo, lang)}
          <div style="margin-top:6px">{t(installInfo.command ? "installVia" : "installPage", lang)}</div>
          <button type="button" class="hintcmd" title={t("copy", lang)} onclick={() => copyHint((installInfo!.command ?? installInfo!.url)!)}><code>{installInfo.command ?? installInfo.url}</code></button>
        {/if}
        {#if chat.error.code === "quota_exceeded"}
          <div class="erract"><SwitchAgent {lang} running={chat.running} onopen={openPicker} /></div>
        {:else if chat.error.code === "auth_required"}
          <div class="erract"><SignIn {lang} {agent} status={providers.find((p) => p.agent === agent)} tried={loginTried === agent} onlogin={startLogin} oncancel={stopLogin} oncopy={copyHint} /></div>
        {/if}
      </div>
    {/if}
  </div>
  <div class="dock-bottom">
    <UpdateBar install={installNow} {lang} {update} dismissed={dismissedUpdate} ondismiss={(v) => { if (document.activeElement?.closest(".uband")) editor()?.focus({ preventScroll: true }); dismissedUpdate = v; }} />
    <QuotaBanner {lang} {agent} {quotas} now={nowSec} show={cfg?.show_quota ?? true} running={chat.running} dismissed={dismissedBand} ondismiss={(k) => (dismissedBand = k)} onopen={openPicker} />
    {#snippet rings()}
      <ContextRing {lang} {agentName} model={catalog?.models.find((m) => m.id === choice?.model)?.name ?? choice?.model} state={ctxState} open={ringOpen === "ctx"} ontoggle={(o) => { if (o) closePopovers("ring"); ringOpen = o ? "ctx" : null; }} onnew={newChat} />
      <QuotaRing {lang} {agent} {quotas} {providers} now={nowSec} show={cfg?.show_quota ?? true} open={ringOpen === "quota"} ontoggle={(o) => { if (o) closePopovers("ring"); ringOpen = o ? "quota" : null; }} onrefresh={askQuota} />
    {/snippet}
    {#if Object.keys(backgrounds[chat.convId] ?? {}).length}
      {@const bgList = Object.values(backgrounds[chat.convId] ?? {})}
      <div class="bgtasks" role="status">
        <div class="bgh"><span class="pulse" aria-hidden="true"></span>{t("backgroundRunning", lang, { n: bgList.length })}</div>
        {#each bgList as b (b.id)}<div class="bgr"><span>{b.title}</span></div>{/each}
      </div>
    {/if}
    <QueueList queue={queueOf(chat.convId)} {lang} onsendnow={sendQueuedNow} onedit={editQueued} onremove={(id) => setQueue(chat.convId, queueRemove(queueOf(chat.convId), id))} onresume={() => { setQueue(chat.convId, resumeQueue(queueOf(chat.convId))); sendFromQueue(chat.convId); }} onclear={() => setQueue(chat.convId, emptyQueue())} onleave={() => composer?.focusEditor()} />
    <Composer sent={chat.messages.filter((m) => m.role === "user").map((m) => plainText(m.text))} onDraftChange={checkpoint} bind:this={composer} onqueue={queueMessage} onsendnow={sendNow} onsendfirst={sendFirstNow} {rings} {dragging} {lang} {agentName} {folderLabel} folderLocked={!canChangeFolder(chat)} running={chat.running} chip={chipLabel(catalog, choice) || agentName} chipLocked={chat.running} onchip={() => (pickerOpen ? closePicker() : openPicker())} commands={catalog?.commands ?? []} skills={agent === "codex" ? (catalog?.skills ?? []) : null} cwd={folder ?? cfg?.default_cwd ?? ""} {agent} oncommand={command} onorphan={orphan} onneed={() => { if (catalog?.status !== "ready") loadCatalog(agent); }} onsend={send} onstop={stop} onfolder={chooseFolder} onerror={(k) => showToast(t(k, lang), 3000)} onimage={openLightbox} />
    {#if pickerOpen || ringOpen}
      <!-- Keep the backdrop and popovers in the same stacking context during slide-in. -->
      <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
      <div class="pickback" data-focus="keep" onclick={() => { closePicker(); closeRing(); }}></div>
    {/if}
    {#if pickerOpen}
      <Picker {lang} {agent} catalogs={folderCatalogs} {choice} onagent={pickAgent} onmodel={pickModel} oneffort={pickEffort} {providers} tried={loginTried} onlogin={startLogin} oncancel={stopLogin} oncopy={copyHint} hints={installHints} />
    {/if}
  </div>
  {#if historyOpen}
    <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
    <div class="pickback" data-focus="keep" onclick={() => closeHistory()}></div>
    <History {lang} items={listed} current={chat.convId} query={histQuery} onquery={searchList} onopen={openConv} ondelete={removeConv} ondeleteall={removeAll} onmore={moreList} hasMore={!histEnd} />
  {/if}
  {#if settingsOpen && cfg}
    <Settings initialTab={settingsTab} {lang} {cfg} {providers} {bounds} glassAvailable={glassKind === "native" || (glassKind === "image" && bg !== null)} bind:confirming={logoutAsk} resetTick={hideTick} onrecording={(on) => (recording = on)} onglasspreview={(v) => (glassPreview = v)} onclose={closeSettings} onconfig={applyCfg} onprovider={(p) => (providers = putBy(providers, p))} onlogin={startLogin} oncancel={stopLogin} ontoast={(m) => showToast(m, 4000)} hints={installHints} />
  {/if}
  <Lightbox url={lightbox?.url ?? null} label={lightbox?.label ?? ""} {lang} onclose={() => closeLightbox()} />
</div>
