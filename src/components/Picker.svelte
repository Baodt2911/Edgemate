<script lang="ts">
  import Icon from "./Icon.svelte";
  import { t, type Lang } from "#lib/i18n";
  import { AGENTS, agentMeta } from "#lib/agents";
  import { effortsFor, type Choice } from "#lib/picker";
  import { checkCliCmd } from "#lib/install";
  import type { AgentKind, Catalog, InstallHint, ProviderStatus } from "#lib/api";
  import SignIn from "./SignIn.svelte";

  let { lang, agent, catalogs, choice, onagent, onmodel, oneffort, providers = [], tried = null, onlogin = () => {}, oncancel = () => {}, oncopy, hints = {} }: {
    lang: Lang; agent: AgentKind; catalogs: Record<AgentKind, Catalog | null>; choice: Choice | null;
    onagent: (k: AgentKind) => void; onmodel: (id: string) => void; oneffort: (e: string) => void;
    /** Sign-in state of the agents; `tried`: the agent the user pressed Sign in for. */
    providers?: ProviderStatus[]; tried?: AgentKind | null; onlogin?: (a: AgentKind) => void; oncancel?: (a: AgentKind) => void;
    oncopy?: (text: string) => void;
    /** How to install each CLI (shown for a missing one). */
    hints?: Partial<Record<AgentKind, InstallHint | null>>;
  } = $props();

  const cat = $derived(catalogs[agent]);
  let pickerEl = $state<HTMLElement | null>(null);
  // The note (install command, Sign in) is replaced when the agent or its catalog state changes:
  // a focused button in it moves to the picker first (WebKitGTK).
  $effect.pre(() => {
    void agent; void cat?.status;
    const active = document.activeElement;
    if (pickerEl && active instanceof HTMLElement && active.closest(".pnote") && pickerEl.contains(active)) pickerEl.focus();
  });
  const meta = $derived(agentMeta(agent));
  const efforts = $derived(choice ? effortsFor(cat, choice.model) : []);
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="picker open" tabindex="-1" bind:this={pickerEl} onclick={(e) => e.stopPropagation()}>
  <div class="agents" role="tablist">
    {#each AGENTS as a (a.kind)}
      <button type="button" role="tab" class={"ag" + (a.kind === agent ? " on" : "")} aria-selected={a.kind === agent}
        disabled={catalogs[a.kind]?.status === "not_found"} title={catalogs[a.kind]?.status === "not_found" ? t("pickNotFound", lang, { cli: a.cli }) + " " + checkCliCmd(a.cli) : a.name}
        onclick={() => onagent(a.kind)}><img class="agico" class:inv={a.invert} src={a.icon} alt="" />{a.name}</button>
    {/each}
  </div>
  {#if !cat || cat.status === "loading"}
    <div class="pnote">{t("pickLoading", lang)}</div>
  {:else if cat.status === "not_found"}
    {@const h = hints[agent]}
    <div class="pnote">{t("pickNotFound", lang, { cli: meta.cli })} <code>{checkCliCmd(meta.cli)}</code>
      {#if h && (h.command || h.url)}
        <div class="pinstall">{t(h.command ? "installVia" : "installPage", lang)}</div>
        {#if oncopy}<button type="button" class="hintcmd" title={t("copy", lang)} onclick={() => oncopy((h.command ?? h.url)!)}><code>{h.command ?? h.url}</code></button>{:else}<code>{h.command ?? h.url}</code>{/if}
      {/if}
    </div>
  {:else if cat.status === "signed_out"}
    <div class="pnote">{t("pickSignedOut", lang, { agent: meta.name })}<SignIn {lang} {agent} status={providers.find((p) => p.agent === agent)} tried={tried === agent} {onlogin} {oncancel} {oncopy} /></div>
  {:else if cat.status === "failed" && cat.models.length === 0}
    <div class="pnote">{t("pickFailed", lang, { agent: meta.name })}</div>
  {:else}
    <div class="models" role="listbox">
      {#each cat.models as m (m.id)}
        <div class={"mo" + (choice?.model === m.id ? " on" : "")} role="option" tabindex="0" aria-selected={choice?.model === m.id}
          onclick={() => onmodel(m.id)} onkeydown={(e) => { if (e.key === "Enter" || e.key === " ") { e.preventDefault(); onmodel(m.id); } }}>
          <div class="n">{m.name}</div><span class="ck"><Icon name="check" /></span>
        </div>
      {/each}
    </div>
    {#if efforts.length}
      <div class="eff"><span>{t("thinkingLevel", lang)}</span>
        <div class="seg">
          {#each efforts as e (e)}
            <button type="button" class={choice?.effort === e ? "on" : ""} onclick={() => oneffort(e)}>{e}</button>
          {/each}
        </div>
      </div>
    {/if}
  {/if}
</div>
