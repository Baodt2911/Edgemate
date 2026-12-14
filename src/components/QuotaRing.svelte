<script lang="ts">
  import { t, type Lang } from "$lib/i18n";
  import { AGENTS } from "$lib/agents";
  import type { AgentKind, ProviderStatus, QuotaState } from "$lib/api";
  import { agentSummary, bestWindow, clock, planLabel, resetText, ringLevel, settleQuota, statusText, windowLabel } from "$lib/quota";
  import RingGauge from "./RingGauge.svelte";

  let { lang, agent, quotas, providers, now, show, onrefresh, open, ontoggle }: {
    lang: Lang; agent: AgentKind; quotas: QuotaState[]; providers: ProviderStatus[]; now: number; show: boolean; onrefresh: () => void;
    open?: boolean; ontoggle?: (open: boolean) => void;
  } = $props();

  const ORDER: AgentKind[] = ["agy", "codex", "claude"];
  let local = $state(false);
  const shown = $derived(open ?? local);
  // The reset time is applied here with the dock's clock, so an old red state clears by itself.
  const settled = $derived(quotas.map((q) => settleQuota(q, now)));
  const mine = $derived(settled.find((q) => q.agent === agent) ?? null);
  const best = $derived(mine ? bestWindow(mine) : null);
  const pct = $derived(mine?.exhausted ? 100 : best?.used_percent ?? null);
  const level = $derived(ringLevel(pct));
  const others = $derived(([...AGENTS].sort((a, b) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind))).filter((a) => a.kind !== agent));
  const toggle = () => {
    const next = !shown;
    local = next;
    ontoggle?.(next);
    if (next) onrefresh();
  };
  const otherState = (k: AgentKind): QuotaState => settled.find((q) => q.agent === k) ?? { agent: k, windows: [], exhausted: false, warning: false, plan: null, fetched_at: 0, source: "none" };
</script>

{#if show && agent !== "agy"}
  <div class="rwrap">
    <RingGauge {pct} {level} label={mine?.exhausted ? "!" : pct === null ? "–" : String(pct)} title={t("quotaTitle", lang)} expanded={shown} onclick={toggle} />
    {#if shown}
      <div class="rpop" role="dialog" aria-label={t("quotaTitle", lang)}>
        {#if mine?.plan}<div class="rmain rplan">{planLabel(mine.plan)}</div>{/if}
        {#if mine && mine.windows.length}
          {#each mine.windows as w (w.id)}
            <div class={"rwin" + (w.expired ? " old" : "")}>
              <span class="rwn">{windowLabel(w, lang)}</span>
              <span class="rwp">{w.expired ? "" : w.used_percent === null ? statusText(w, lang) : w.used_percent + "%"}</span>
              <span class="rwr">{w.expired ? t("quotaExpired", lang) : resetText(w, now, lang)}</span>
            </div>
            {#if !w.expired && w.used_percent !== null}
              <div class="rbar"><i class={ringLevel(w.used_percent)} style:width={w.used_percent + "%"}></i></div>
            {/if}
          {/each}
          {#if mine.windows.every((w) => w.expired)}<div class="rsub allold">{t("quotaAllExpired", lang)}</div>{/if}
          {#if mine.fetched_at > 0}<div class="rsub">{t("ctxUpdatedAt", lang, { time: clock(mine.fetched_at * 1000) })}</div>{/if}
        {:else}
          <div class="rsub">{agent === "claude" ? t("quotaNone", lang) : t("quotaNoData", lang)}</div>
        {/if}
        <div class="rhead">{t("quotaOthers", lang)}</div>
        {#each others as a (a.kind)}
          <div class="rother"><span class="rwn">{a.name}</span><span class="rwr">{agentSummary(otherState(a.kind), providers.find((p) => p.agent === a.kind), lang)}</span></div>
        {/each}
      </div>
    {/if}
  </div>
{/if}
