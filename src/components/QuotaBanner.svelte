<script lang="ts">
  import { t, type Lang } from "$lib/i18n";
  import { agentMeta } from "$lib/agents";
  import type { AgentKind, Catalog, ProviderStatus, QuotaState } from "$lib/api";
  import { bannerState, dismissKey, resetText, windowLabel } from "$lib/quota";
  import SwitchAgent from "./SwitchAgent.svelte";

  let { lang, agent, quotas, now, providers, catalogs, show, running, dismissed, ondismiss, onswitch }: {
    lang: Lang; agent: AgentKind; quotas: QuotaState[]; now: number; providers: ProviderStatus[]; catalogs: Record<AgentKind, Catalog | null>;
    show: boolean; running: boolean;
    /** The key of the band the user closed (kept by the dock, so it outlives this component). */
    dismissed: string | null; ondismiss: (key: string) => void; onswitch: (a: AgentKind) => void;
  } = $props();

  const q = $derived(quotas.find((x) => x.agent === agent));
  const band = $derived(q ? bannerState(q, show, now) : null);
  const key = $derived(band ? dismissKey(agent, band.level, band.window) : null);
  const text = $derived.by(() => {
    if (!band) return "";
    const name = agentMeta(agent).name;
    const w = band.window;
    const reset = w ? resetText(w, now, lang) : "";
    // "(…)" is left out when no reset time is known.
    const tidy = (s: string) => s.replace(" ()", "");
    if (band.level === "exhausted") return tidy(t("bannerOut", lang, { agent: name, reset }));
    if (w && w.used_percent !== null && w.used_percent >= 90) return tidy(t("bannerWarn", lang, { agent: name, pct: w.used_percent, window: windowLabel(w, lang), reset }));
    return t("bannerSoon", lang, { agent: name, window: w ? windowLabel(w, lang) : "" });
  });
</script>

{#if band && key !== dismissed}
  <div class={"qband " + band.level} role="status">
    <span class="qt">{text}</span>
    <SwitchAgent {lang} {agent} {quotas} {providers} {catalogs} {now} {running} {onswitch} />
    <button type="button" class="ib sm qx" aria-label={t("dismiss", lang)} onclick={() => ondismiss(key!)}>✕</button>
  </div>
{/if}
