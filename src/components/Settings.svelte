<script lang="ts">
  import { onMount } from "svelte";
  import { t, type Lang, type MsgKey } from "$lib/i18n";
  import { AGENTS, agentMeta } from "$lib/agents";
  import HotkeyField from "./HotkeyField.svelte";
  import * as api from "$lib/api";
  import { planLabel } from "$lib/quota";
  import { checkCliCmd } from "$lib/install";
  import type { AgentKind, AppConfig, ProviderStatus } from "$lib/api";

  /** The settings panel (over the chat). Every change is saved at once; the page shows the config Rust returns. */
  let { lang, cfg, providers, bounds, glassAvailable, confirming = $bindable(null), resetTick = 0, onrecording, onclose, onconfig, onprovider, onlogin, oncancel, ontoast }: {
    lang: Lang; cfg: AppConfig; providers: ProviderStatus[];
    bounds: { min_width: number; max_width: number } | null; glassAvailable: boolean;
    /** The agent whose sign-out question is open (the dock's Esc closes it first). */
    confirming?: AgentKind | null;
    /** Changes when the dock is hidden: a shortcut being recorded is cancelled. */
    resetTick?: number; onrecording: (on: boolean) => void;
    onclose: () => void; onconfig: (c: AppConfig) => void; onprovider: (p: ProviderStatus) => void;
    onlogin: (a: AgentKind) => void; oncancel: (a: AgentKind) => void; ontoast: (msg: string) => void;
  } = $props();

  let tab = $state<"general" | "provider" | "shortcuts">("general");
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
  function patch(p: api.ConfigPatch) {
    api.setConfig(p).then(onconfig).catch(() => failed("saveFailed"));
  }
  async function pickFolder() {
    const c = await api.chooseDefaultFolder().catch(() => null);
    if (c) onconfig(c);
  }
  function toggleAutostart(on: boolean) {
    autostart = on;
    api.setAutostart(on).then(onconfig, () => { autostart = cfg.autostart; failed("autostartFailed"); });
  }
  const clampGlass = (v: number) => (Number.isFinite(v) ? Math.min(100, Math.max(0, Math.round(v))) : 100);

  const statusOf = (a: AgentKind) => providers.find((p) => p.agent === a);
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
  async function signOut(a: AgentKind) {
    confirming = null;
    await api.logout(a).catch((e) => ontoast(t(String(e).includes("busy") ? "err_busy" : String(e).includes("not_found") ? "err_not_found" : "signOutFailed", lang)));
  }
</script>

<div class="settings" role="dialog" aria-label={t("settingsTitle", lang)}>
  <div class="shead">
    <button class="ib sback" type="button" title={t("settingsBack", lang)} aria-label={t("settingsBack", lang)} onclick={onclose}>
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M15 6l-6 6 6 6"/></svg>
    </button>
    <div class="stitle">{t("settingsTitle", lang)}</div>
  </div>
  <div class="stabs" role="tablist">
    <button type="button" role="tab" class:on={tab === "general"} aria-selected={tab === "general"} onclick={() => (tab = "general")}>{t("tabGeneral", lang)}</button>
    <button type="button" role="tab" class:on={tab === "provider"} aria-selected={tab === "provider"} onclick={openProvider}>{t("tabProvider", lang)}</button>
    <button type="button" role="tab" class:on={tab === "shortcuts"} aria-selected={tab === "shortcuts"} onclick={() => (tab = "shortcuts")}>{t("tabShortcuts", lang)}</button>
  </div>
  <div class="sbody">
    {#if tab === "general"}
      <label class="srow"><span>{t("setLanguage", lang)}</span>
        <select class="lang" value={cfg.language} onchange={(e) => patch({ language: e.currentTarget.value as AppConfig["language"] })}>
          <option value="system">{t("langSystem", lang)}</option>
          <option value="vi">{t("langVi", lang)}</option>
          <option value="en">{t("langEn", lang)}</option>
        </select>
      </label>
      <label class="srow"><span>{t("setDefaultAgent", lang)}</span>
        <select class="defagent" value={cfg.default_agent} onchange={(e) => patch({ default_agent: e.currentTarget.value as AgentKind })}>
          {#each AGENTS as a (a.kind)}<option value={a.kind}>{a.name}</option>{/each}
        </select>
      </label>
      <div class="srow col"><span>{t("setFolder", lang)}</span>
        <div class="sfolder"><span class="folderval" title={cfg.default_cwd}>{cfg.default_cwd}</span><button type="button" class="qa pickfolder" onclick={pickFolder}>{t("pickFolderBtn", lang)}</button></div>
      </div>
      <div class="srow col"><span>{t("setGlass", lang)}<em class="sval">{glass}</em></span>
        <input type="range" class="glass" min="0" max="100" step="1" value={glass} disabled={!glassAvailable}
          oninput={(e) => (glass = clampGlass(e.currentTarget.valueAsNumber))}
          onchange={(e) => { glass = clampGlass(e.currentTarget.valueAsNumber); patch({ glass_opacity: glass }); }} />
        {#if !glassAvailable}<small class="snote">{t("glassNone", lang)}</small>{/if}
      </div>
      {#if bounds}
        <div class="srow col"><span>{t("setWidth", lang)}<em class="sval dwval">{dockWidth} px</em></span>
          <input type="range" class="dwidth" min={bounds.min_width} max={bounds.max_width} step="1" value={dockWidth}
            oninput={(e) => { dockWidth = e.currentTarget.valueAsNumber; api.setDockWidth(dockWidth, false).catch(() => {}); }}
            onchange={(e) => { dockWidth = e.currentTarget.valueAsNumber; api.setDockWidth(dockWidth, true).then((w) => (dockWidth = w), () => { dockWidth = cfg.dock_width; failed("saveFailed"); }); }} />
        </div>
      {/if}
      <label class="srow"><span>{t("setShowQuota", lang)}</span>
        <input type="checkbox" class="showquota" checked={cfg.show_quota} onchange={(e) => patch({ show_quota: e.currentTarget.checked })} />
      </label>
      <label class="srow"><span>{t("setAutostart", lang)}</span>
        <input type="checkbox" class="autostart" checked={autostart} onchange={(e) => toggleAutostart(e.currentTarget.checked)} />
      </label>
    {:else if tab === "shortcuts"}
      {#each HOTKEYS as h (h.action)}
        <HotkeyField {lang} label={t(h.label, lang)} value={cfg[h.field]} defaultValue={h.def} {resetTick} recording={recordingAction === h.action} onrecording={recorder(h.action)} onsave={saveHotkey(h.action)} />
      {/each}
    {:else}
      {#each AGENTS as a (a.kind)}
        {@const p = statusOf(a.kind)}
        <div class="pcard" data-agent={a.kind}>
          <div class="phead">
            <img class="agico" class:inv={a.invert} src={a.icon} alt="" />
            <div class="pname">{a.name}<small>{p?.version ? t("versionLabel", lang, { v: p.version }) : p?.auth_status === "not_found" ? t("notInstalledShort", lang) : ""}</small></div>
            <button type="button" class="ib sm prefresh" title={t("provRefresh", lang)} aria-label={t("provRefresh", lang)} onclick={() => refresh(a.kind)}>↻</button>
          </div>
          <div class="pstatus">{statusText(p)}</div>
          {#if p?.auth_status === "not_found"}
            {@const checkCmd = checkCliCmd(a.cli)}
            <button type="button" class="hintcmd" title={t("copy", lang)} onclick={() => copy(checkCmd)}><code>{checkCmd}</code></button>
          {:else if p?.login === "waiting"}
            <div class="signin"><span>{t("waitingLogin", lang)}</span><button type="button" class="qa" onclick={() => oncancel(a.kind)}>{t("cancel", lang)}</button></div>
          {:else if p?.login === "manual_required"}
            <div class="signin"><div>{t("loginManual", lang)}</div><button type="button" class="hintcmd" title={t("copy", lang)} onclick={() => copy(agentMeta(a.kind).login)}><code>{a.login}</code></button></div>
          {:else if confirming === a.kind}
            <div class="pconfirm" role="alertdialog">
              <div>{t("signOutAsk", lang, { agent: a.name })}</div>
              <div class="signin"><button type="button" class="qa yes" onclick={() => signOut(a.kind)}>{t("signOut", lang)}</button><button type="button" class="qa no" onclick={() => (confirming = null)}>{t("cancel", lang)}</button></div>
            </div>
          {:else if p?.auth_status === "signed_in"}
            <div class="signin"><button type="button" class="qa plogout" disabled={p.login === "logging_out"} onclick={() => (confirming = a.kind)}>{t("signOut", lang)}</button></div>
          {:else if p?.auth_status === "signed_out" || p?.auth_status === "unknown"}
            <div class="signin">
              {#if p.login === "failed"}<div>{t("loginFailed", lang)}</div>{/if}
              <button type="button" class="qa plogin" onclick={() => onlogin(a.kind)}>{t("signIn", lang)}</button>
            </div>
          {/if}
        </div>
      {/each}
    {/if}
  </div>
</div>
