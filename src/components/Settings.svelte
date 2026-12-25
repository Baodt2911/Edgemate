<script lang="ts">
  import { onMount } from "svelte";
  import { t, type Lang, type MsgKey } from "#lib/i18n";
  import { AGENTS, agentMeta } from "#lib/agents";
  import HotkeyField from "./HotkeyField.svelte";
  import * as api from "#lib/api";
  import { planLabel } from "#lib/quota";
  import { checkCliCmd } from "#lib/install";
  import { isMac } from "#lib/browserChrome";
  import { MODE_LABEL, modesFor } from "#lib/permissions";
  import type { AgentKind, AppConfig, InstallHint, PermissionMode, ProviderStatus } from "#lib/api";

  /** The settings panel (over the chat). Every change is saved at once; the page shows the config Rust returns. */
  let { initialTab = "general", lang, cfg, providers, bounds, glassAvailable, confirming = $bindable(null), resetTick = 0, onrecording, onglasspreview, onclose, onconfig, onprovider, onlogin, oncancel, ontoast, hints = {} }: {
    lang: Lang; cfg: AppConfig; providers: ProviderStatus[];
    bounds: { min_width: number; max_width: number } | null; glassAvailable: boolean;
    /** The agent whose sign-out question is open (the dock's Esc closes it first). */
    /** The tab shown when the panel opens (`/login`, `/logout` open Provider). */
    initialTab?: "general" | "provider";
    confirming?: AgentKind | null;
    /** Changes when the dock is hidden: a shortcut being recorded is cancelled. */
    resetTick?: number; onrecording: (on: boolean) => void;
    /** Live preview of glass opacity while dragging the slider (null restores stored value). */
    onglasspreview?: (v: number | null) => void;
    onclose: () => void; onconfig: (c: AppConfig) => void; onprovider: (p: ProviderStatus) => void;
    onlogin: (a: AgentKind) => void; oncancel: (a: AgentKind) => void; ontoast: (msg: string) => void;
    /** How to install each CLI (shown for a missing one). */
    hints?: Partial<Record<AgentKind, InstallHint | null>>;
  } = $props();

  const LANGUAGES: { value: AppConfig["language"]; label: MsgKey }[] = [
    { value: "system", label: "langSystem" },
    { value: "vi", label: "langVi" },
    { value: "en", label: "langEn" },
  ];

  let tab = $state<"general" | "provider" | "shortcuts">("general");
  onMount(() => { if (initialTab === "provider") openProvider(); });
  // The one shortcut being recorded: starting another stops it (the dock is told while any records).
  let recordingAction = $state<string | null>(null);
  const recorder = (action: string) => (on: boolean) => {
    if (on) recordingAction = action;
    else if (recordingAction === action) recordingAction = null;
    onrecording(recordingAction !== null);
  };
  // What the controls show: the stored value, until the user changes it (then Rust's answer or the old value again).
  let autostart = $derived(cfg.autostart);
  let glass = $derived(cfg.glass_opacity);
  let dockWidth = $derived(cfg.dock_width);
  const failed = (key: MsgKey) => ontoast(t(key, lang));

  /** Save part of the page's settings; the returned config is what the page then shows. */
  function patch(p: api.ConfigPatch, onreject?: () => void) {
    api.setConfig(p).then(onconfig, () => { onreject?.(); failed("saveFailed"); });
  }
  async function pickFolder() {
    const c = await api.chooseDefaultFolder().catch(() => null);
    if (c) onconfig(c);
  }
  function toggleAutostart(on: boolean) {
    autostart = on;
    api.setAutostart(on).then(onconfig, () => { autostart = cfg.autostart; failed("autostartFailed"); });
  }
  /** The answer of the last "Check now" (shown under the button until the panel closes). */
  let updateNote = $state<string | null>(null);
  let checking = $state(false);
  function checkNow() {
    checking = true;
    updateNote = null;
    api.checkUpdate().then((s) => {
      updateNote = s.state === "available" || s.state === "ready" || s.state === "downloading"
        ? t("updateAvailable", lang, { version: s.version })
        : s.state === "up_to_date" ? t("updateUpToDate", lang) : t("updateCheckFailed", lang);
    }, () => { updateNote = t("updateCheckFailed", lang); }).finally(() => { checking = false; });
  }
  // macOS only: whether moving windows aside works (Accessibility permission), re-read when the user comes back from System Settings.
  const mac = isMac();
  let pushStatus = $state<api.MacPushStatus | null>(null);
  const readPushStatus = () => {
    api.macPushStatus().then((s) => {
      // The hint (and its button) is about to go: keep the keyboard focus on the panel, not in the void.
      if (s !== "needs_permission" && panelEl?.querySelector(".pushhint")?.contains(document.activeElement)) panelEl.focus();
      pushStatus = s;
    }, () => {});
  };
  onMount(() => {
    if (!mac) return;
    readPushStatus();
    window.addEventListener("focus", readPushStatus);
    return () => window.removeEventListener("focus", readPushStatus);
  });
  function toggleMacPush(on: boolean, input: HTMLInputElement) {
    api.setConfig({ mac_push_windows: on }).then((c) => { onconfig(c); readPushStatus(); }, () => { input.checked = cfg.mac_push_windows; failed("saveFailed"); });
  }
  const openAccessibility = () => { api.openAccessibilitySettings().catch(() => failed("macPushOpenFailed")); };
  const clampGlass = (v: number) => (Number.isFinite(v) ? Math.min(100, Math.max(0, Math.round(v))) : 100);

  const statusOf = (a: AgentKind) => providers.find((p) => p.agent === a);
  let panelEl = $state<HTMLElement | null>(null);
  /** Which branch of a provider card's lower part shows (install, sign-in, sign-out...). */
  const branchOf = (a: AgentKind) => {
    const p = statusOf(a);
    return p?.auth_status === "not_found" ? "missing" : p?.login === "waiting" || p?.login === "manual_required" ? p.login : confirming === a ? "confirm" : p?.auth_status ?? "none";
  };
  let shownBranch: Partial<Record<AgentKind, string>> = {};
  // A focused button in a card's lower part goes when that part changes: the focus moves to the
  // panel first (WebKitGTK).
  $effect.pre(() => {
    const next = Object.fromEntries(AGENTS.map((a) => [a.kind, branchOf(a.kind)])) as Record<AgentKind, string>;
    const active = document.activeElement;
    const part = active instanceof HTMLElement ? active.closest<HTMLElement>(".pcard .pstate") : null;
    const k = part?.closest<HTMLElement>(".pcard")?.dataset.agent as AgentKind | undefined;
    if (panelEl && k && shownBranch[k] !== undefined && shownBranch[k] !== next[k]) panelEl.focus();
    shownBranch = next;
  });
  function statusText(p: ProviderStatus | undefined): string {
    switch (p?.auth_status) {
      case "signed_in": return t("provSignedIn", lang) + (p.plan ? " · " + planLabel(p.plan) : "");
      case "signed_out": return t("signedOutShort", lang);
      case "not_found": return t("notInstalledShort", lang);
      case "unknown": return t("provUnknown", lang);
      default: return t("provLoading", lang);
    }
  }
  let defHotkeys = $state<api.DefaultHotkeys>({ toggle: "Ctrl+Alt+A", new_chat: "Ctrl+N", model: "Ctrl+Shift+M" });
  onMount(() => {
    api.defaultHotkeys?.()?.then((d) => { if (d) defHotkeys = d; }).catch(() => {});
  });
  const HOTKEYS = $derived([
    { action: "toggle", label: "hkToggle", field: "hotkey_toggle", def: defHotkeys.toggle },
    { action: "new_chat", label: "hkNewChat", field: "hotkey_new_chat", def: defHotkeys.new_chat },
    { action: "model", label: "hkModel", field: "hotkey_model", def: defHotkeys.model },
  ] as const);
  /** Rust checks the key (and the system may refuse it); an error code comes back, the new config on success. */
  const saveHotkey = (action: (typeof HOTKEYS)[number]["action"]) => (spec: string) =>
    api.setHotkey(action, spec).then((c) => { onconfig(c); return null; }, (e) => String(e));
  async function copy(text: string) {
    try { await navigator.clipboard.writeText(text); ontoast(t("copied", lang)); } catch { failed("copyFailed"); }
  }
  function refresh(a: AgentKind) {
    api.refreshProvider(a).then(onprovider).catch(() => {});
  }
  /** The tab shows what the CLIs say now: every agent is read when it opens. */
  function openProvider() {
    tab = "provider";
    for (const a of AGENTS) refresh(a.kind);
  }
  /** An agent's permission mode: Rust keeps it (and refuses one the CLI lacks). */
  function setMode(a: AgentKind, m: PermissionMode) {
    if (cfg.permissions?.[a] === m) return;
    api.setPermission(a, m).then(onconfig, () => ontoast(t("permSaveFailed", lang)));
  }
  async function signOut(a: AgentKind) {
    confirming = null;
    await api.logout(a).catch((e) => ontoast(t(String(e).includes("busy") ? "err_busy" : String(e).includes("not_found") ? "err_not_found" : "signOutFailed", lang)));
  }
</script>

<div class="settings" role="dialog" tabindex="-1" bind:this={panelEl} aria-label={t("settingsTitle", lang)}>
  <div class="shead">
    <button class="ib sback" type="button" title={t("settingsBack", lang)} aria-label={t("settingsBack", lang)} onclick={onclose}>
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M15 6l-6 6 6 6"/></svg>
    </button>
    <div class="stitle">{t("settingsTitle", lang)}</div>
  </div>
  <div class="stabs" role="tablist">
    <button type="button" role="tab" class={[tab === "general" && "on"]} aria-selected={tab === "general"} onclick={() => (tab = "general")}>{t("tabGeneral", lang)}</button>
    <button type="button" role="tab" class={[tab === "provider" && "on"]} aria-selected={tab === "provider"} onclick={openProvider}>{t("tabProvider", lang)}</button>
    <button type="button" role="tab" class={[tab === "shortcuts" && "on"]} aria-selected={tab === "shortcuts"} onclick={() => (tab = "shortcuts")}>{t("tabShortcuts", lang)}</button>
  </div>
  <div class="sbody">
    {#if tab === "general"}
      <div class="srow col">
        <span id="set-lang-lbl">{t("setLanguage", lang)}</span>
        <div class="seg full lang" role="radiogroup" aria-labelledby="set-lang-lbl">
          {#each LANGUAGES as item (item.value)}
            <button type="button" role="radio" class={[cfg.language === item.value && "on"]} aria-checked={cfg.language === item.value} data-value={item.value} onclick={() => { if (cfg.language !== item.value) patch({ language: item.value }); }}>
              {t(item.label, lang)}
            </button>
          {/each}
        </div>
      </div>
      <div class="srow col">
        <span id="set-agent-lbl">{t("setDefaultAgent", lang)}</span>
        <div class="seg full defagent" role="radiogroup" aria-labelledby="set-agent-lbl">
          {#each AGENTS as a (a.kind)}
            <button type="button" role="radio" class={[cfg.default_agent === a.kind && "on"]} aria-checked={cfg.default_agent === a.kind} data-value={a.kind} onclick={() => { if (cfg.default_agent !== a.kind) patch({ default_agent: a.kind }); }}>
              <img class={["agico", a.invert && "inv"]} src={a.icon} alt="" />
              <span>{a.name}</span>
            </button>
          {/each}
        </div>
      </div>
      <div class="srow col">
        <span>{t("setFolder", lang)}</span>
        <div class="sfolder"><span class="folderval" title={cfg.default_cwd}><bdi>{cfg.default_cwd}</bdi></span><button type="button" class="qa pickfolder" onclick={pickFolder}>{t("pickFolderBtn", lang)}</button></div>
      </div>
      <div class="srow col">
        <div class="srowhead"><span>{t("setGlass", lang)}</span><em class="sval">{glass}%</em></div>
        <input type="range" class="glass" min="0" max="100" step="1" value={glass} disabled={!glassAvailable}
          style:--pct={`${glass}%`}
          oninput={(e) => { glass = clampGlass(e.currentTarget.valueAsNumber); onglasspreview?.(glass); }}
          onchange={(e) => { glass = clampGlass(e.currentTarget.valueAsNumber); onglasspreview?.(null); patch({ glass_opacity: glass }, () => { glass = cfg.glass_opacity; }); }} />
        {#if !glassAvailable}<small class="snote">{t("glassNone", lang)}</small>{/if}
      </div>
      {#if bounds}
        {@const widthPct = bounds.max_width > bounds.min_width ? Math.min(100, Math.max(0, ((dockWidth - bounds.min_width) / (bounds.max_width - bounds.min_width)) * 100)) : 0}
        <div class="srow col">
          <div class="srowhead"><span>{t("setWidth", lang)}</span><em class="sval dwval">{dockWidth} px</em></div>
          <input type="range" class="dwidth" min={bounds.min_width} max={bounds.max_width} step="1" value={dockWidth}
            style:--pct={`${widthPct}%`}
            oninput={(e) => { dockWidth = e.currentTarget.valueAsNumber; api.setDockWidth(dockWidth, false).catch(() => {}); }}
            onchange={(e) => { dockWidth = e.currentTarget.valueAsNumber; api.setDockWidth(dockWidth, true).then((w) => (dockWidth = w), () => { dockWidth = cfg.dock_width; failed("saveFailed"); }); }} />
        </div>
      {/if}
      <label class="srow srow-toggle"><span>{t("setShowQuota", lang)}</span>
        <span class="swctl">
          <input type="checkbox" role="switch" class="sw showquota" checked={cfg.show_quota} onchange={(e) => patch({ show_quota: e.currentTarget.checked })} />
          <span class="swtrack" aria-hidden="true"></span>
        </span>
      </label>
      <label class="srow srow-toggle"><span>{t("setNotifications", lang)}</span>
        <span class="swctl">
          <input type="checkbox" role="switch" class="sw notifications" checked={cfg.notifications} onchange={(e) => { const sw = e.currentTarget; patch({ notifications: sw.checked }, () => { sw.checked = cfg.notifications; }); }} />
          <span class="swtrack" aria-hidden="true"></span>
        </span>
      </label>
      <label class="srow srow-toggle"><span>{t("setAutostart", lang)}</span>
        <span class="swctl">
          <input type="checkbox" role="switch" class="sw autostart" checked={autostart} onchange={(e) => toggleAutostart(e.currentTarget.checked)} />
          <span class="swtrack" aria-hidden="true"></span>
        </span>
      </label>
      <label class="srow srow-toggle"><span>{t("setAutoUpdate", lang)}</span>
        <span class="swctl">
          <input type="checkbox" role="switch" class="sw autoupdate" checked={cfg.auto_update_check} onchange={(e) => patch({ auto_update_check: e.currentTarget.checked })} />
          <span class="swtrack" aria-hidden="true"></span>
        </span>
      </label>
      {#if mac}
        <label class="srow srow-toggle"><span>{t("setMacPush", lang)}</span>
          <span class="swctl">
            <input type="checkbox" role="switch" class="sw macpush" checked={cfg.mac_push_windows} onchange={(e) => toggleMacPush(e.currentTarget.checked, e.currentTarget)} />
            <span class="swtrack" aria-hidden="true"></span>
          </span>
        </label>
        {#if pushStatus === "needs_permission"}
          <div class="srow pushhint"><span>{t("macPushNeedsPermission", lang)}</span><button type="button" class="qa openax" onclick={openAccessibility}>{t("macPushOpenSettings", lang)}</button></div>
        {/if}
      {/if}
      <div class="srow col">
        <div class="sfolder"><span class="updnote" role="status">{updateNote ?? ""}</span><button type="button" class="qa checknow" disabled={checking} onclick={checkNow}>{t("updateCheckNow", lang)}</button></div>
      </div>
    {:else if tab === "shortcuts"}
      {#each HOTKEYS as h (h.action)}
        <HotkeyField {lang} label={t(h.label, lang)} value={cfg[h.field]} defaultValue={h.def} {resetTick} recording={recordingAction === h.action} onrecording={recorder(h.action)} onsave={saveHotkey(h.action)} />
      {/each}
    {:else}
      {#each AGENTS as a (a.kind)}
        {@const p = statusOf(a.kind)}
        <div class="pcard" data-agent={a.kind}>
          <div class="phead">
            <img class={["agico", a.invert && "inv"]} src={a.icon} alt="" />
            <div class="pname">{a.name}{#if p?.version}<small>{t("versionLabel", lang, { v: p.version })}</small>{/if}</div>
            <button type="button" class="ib sm prefresh" title={t("provRefresh", lang)} aria-label={t("provRefresh", lang)} onclick={() => refresh(a.kind)}>
              <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M21 12a9 9 0 1 1-2.64-6.36"/><path d="M21 3v6h-6"/></svg>
            </button>
          </div>
          <div class={["pstatus", p?.auth_status === "signed_in" && "ok", p?.auth_status === "signed_out" && "off"]}>{statusText(p)}</div>
          <div class="perm" role="radiogroup" aria-label={t("permLabel", lang) + " · " + a.name}>
            <span class="permh">{t("permLabel", lang)} <em>{t("permNextSession", lang)}</em></span>
            <div class="seg full">
              {#each modesFor(a.kind) as m (m)}
                {@const on = (cfg.permissions?.[a.kind] ?? "full") === m}
                <button type="button" role="radio" class={[on && "on"]} aria-checked={on} data-value={m} onclick={() => setMode(a.kind, m)}>{t(MODE_LABEL[m], lang)}</button>
              {/each}
            </div>
          </div>
          <div class="pstate">
          {#if p?.auth_status === "not_found"}
            {@const checkCmd = checkCliCmd(a.cli)}
            <button type="button" class="hintcmd" title={t("copy", lang)} onclick={() => copy(checkCmd)}><code>{checkCmd}</code></button>
            {@const h = hints[a.kind]}
            {#if h && (h.command || h.url)}
              <div class="pinstall">{t(h.command ? "installVia" : "installPage", lang)}</div>
              <button type="button" class="hintcmd" title={t("copy", lang)} onclick={() => copy((h.command ?? h.url)!)}><code>{h.command ?? h.url}</code></button>
            {/if}
          {:else if p?.login === "waiting"}
            <div class="signin"><span>{t("waitingLogin", lang)}</span><button type="button" class="qa" onclick={() => oncancel(a.kind)}>{t("cancel", lang)}</button></div>
          {:else if p?.login === "manual_required"}
            <div class="signin"><div>{t("loginManual", lang)}</div><button type="button" class="hintcmd" title={t("copy", lang)} onclick={() => copy(agentMeta(a.kind).login)}><code>{a.login}</code></button></div>
          {:else if confirming === a.kind}
            <div class="pconfirm" role="alertdialog">
              <div>{t("signOutAsk", lang, { agent: a.name })}</div>
              <div class="signin"><button type="button" class="qa danger yes" onclick={() => signOut(a.kind)}>{t("signOut", lang)}</button><button type="button" class="qa no" onclick={() => (confirming = null)}>{t("cancel", lang)}</button></div>
            </div>
          {:else if p?.auth_status === "signed_in"}
            <div class="signin"><button type="button" class="qa plogout" disabled={p.login === "logging_out"} onclick={() => (confirming = a.kind)}>{t("signOut", lang)}</button></div>
          {:else if p?.auth_status === "signed_out" || p?.auth_status === "unknown"}
            <div class="signin">
              {#if p.login === "failed"}<div>{t("loginFailed", lang)}</div>{/if}
              <button type="button" class="qa pri plogin" onclick={() => onlogin(a.kind)}>{t("signIn", lang)}</button>
            </div>
          {/if}
          </div>
        </div>
      {/each}
      <div class="pfoot">{t("provFoot", lang)}</div>
    {/if}
  </div>
</div>
