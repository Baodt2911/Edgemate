<script lang="ts">
  import { t, type Lang } from "#lib/i18n";
  import { agentMeta } from "#lib/agents";
  import type { AgentKind, InstallHint } from "#lib/api";

  /** The empty chat's install card: every agent on a first launch with no CLI (`agents` holds all
   *  three), or the chosen agent when only its CLI is missing. */
  let { lang, agents, hints, checking, oncheck, oncopy }: {
    lang: Lang; agents: AgentKind[]; hints: Partial<Record<AgentKind, InstallHint | null>>;
    checking: boolean; oncheck: () => void; oncopy: (text: string) => void;
  } = $props();
  const first = $derived(agents.length > 1);
</script>

<div class="welcome" role="region" aria-label={first ? t("welcomeTitle", lang) : t("missingTitle", lang, { agent: agentMeta(agents[0]).name })}>
  <h2>{first ? t("welcomeTitle", lang) : t("missingTitle", lang, { agent: agentMeta(agents[0]).name })}</h2>
  <p>{first ? t("welcomeIntro", lang) : t("missingIntro", lang)}</p>
  {#each agents as k (k)}
    {@const a = agentMeta(k)}
    {@const h = hints[k]}
    <div class="wl-agent" data-agent={k}>
      {#if first}<div class="wl-name"><img class="agico" class:inv={a.invert} src={a.icon} alt="" />{a.name}</div>{/if}
      {#if h && (h.command || h.url)}
        <div class="wl-how">{t(h.command ? "installVia" : "installPage", lang)}</div>
        <button type="button" class="hintcmd" title={t("copy", lang)} onclick={() => oncopy((h.command ?? h.url)!)}><code>{h.command ?? h.url}</code></button>
      {/if}
    </div>
  {/each}
  <p class="wl-after">{t("welcomeAfter", lang)}</p>
  <!-- Never disabled while checking: it may hold the focus (WebKitGTK), and a second press is ignored. -->
  <button type="button" class="qa wl-check" aria-busy={checking} onclick={() => { if (!checking) oncheck(); }}>{checking ? t("rechecking", lang) : t("recheck", lang)}</button>
</div>
