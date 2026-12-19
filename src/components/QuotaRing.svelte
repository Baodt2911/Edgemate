<script lang="ts">
  import { t, type Lang } from "#lib/i18n";
  import { AGENTS, agentMeta } from "#lib/agents";
  import type { AgentKind, ProviderStatus, QuotaState } from "#lib/api";
  import { agentSummary, bestWindow, clock, weeklyWindow, planLabel, resetText, ringLevel, settleQuota, statusText, windowGroups, windowLabel } from "#lib/quota";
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
  const meta = $derived(agentMeta(agent));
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

{#if show}
  <div class="rwrap">
    <RingGauge {pct} {level} label={mine?.exhausted ? "!" : pct === null ? "–" : String(pct)} title={[t("quotaTitle", lang), best && windowLabel(best, lang), pct !== null && pct + "%"].filter(Boolean).join(" · ")} expanded={shown} onclick={toggle} />
    {#if shown}
      <div class="rpop" role="dialog" aria-label={t("quotaTitle", lang)}>
        <div class="rp-h">
          <img class="agico" class:inv={meta.invert} src={meta.icon} alt="" />
          <div>
            <strong>{meta.name}</strong>{#if mine?.plan} · <span class="rplan">{planLabel(mine.plan)}</span>{/if}
            <div class="rsub">{t("quotaAccount", lang)}</div>
          </div>
        </div>
        {#if mine && mine.windows.length}
          {#each windowGroups(mine) as g (g.name ?? "")}
            {#if g.name}<div class="rgrp" role="heading" aria-level="3">{g.name}</div>{/if}
            {#each g.windows as w (w.id)}
            {@const reset = w.expired ? t("quotaExpired", lang) : resetText(w, now, lang)}
            {@const pct = !w.expired && w.used_percent !== null ? w.used_percent : null}
            <!-- Window and reset on one line, the share on the right, a full-width bar under it:
                 every bar is as long as the others, empty when there is no number. -->
            <div class="rwin">
              <span class="rwl"><span class="rwn">{windowLabel(w, lang, !g.name)}</span>{#if reset}<span class="rwr"> · {reset}</span>{/if}</span>
              <span class="rwp">{w.expired ? "" : w.used_percent === null ? statusText(w, lang) : w.used_percent + "%"}</span>
              <div class="rbar"><i class={ringLevel(pct)} style:width={(pct ?? 0) + "%"}></i></div>
            </div>
            {/each}
          {/each}
          {#if mine.windows.every((w) => w.expired)}<div class="rsub allold">{t("quotaAllExpired", lang)}</div>{/if}
          {#if mine.fetched_at > 0}<div class="rsub">{t("ctxUpdatedAt", lang, { time: clock(mine.fetched_at * 1000) })}</div>{/if}
        {:else}
          <div class="rsub">{mine?.source === "unsupported" ? t("quotaNoReport", lang) : agent === "claude" ? t("quotaNone", lang) : t("quotaNoData", lang)}</div>
        {/if}
        <div class="rothers" role="group" aria-label={t("quotaOthers", lang)}>
          {#each others as a (a.kind)}
            {@const state = otherState(a.kind)}
            {@const provider = providers.find((p) => p.agent === a.kind)}
            {@const w = weeklyWindow(state)}
            <div class="rother" style:--acc={a.accent}>
              <img class="agico" class:inv={a.invert} src={a.icon} alt="" />
              <span class="rname">{a.name}</span>
              {#if provider?.auth_status !== "not_found" && provider?.auth_status !== "signed_out" && w}
                <!-- The weekly window for every agent, named without its group (agy's is Gemini); without
                     a number, its status and an empty bar (never another window's figures). -->
                <span class="rwn" title={windowLabel(w, lang)}>{windowLabel(w, lang, false)}</span>
                <div class="rbar"><i class={ringLevel(w.used_percent)} style:width={(w.used_percent ?? 0) + "%"}></i></div>
                <span class="rwp">{w.used_percent === null ? statusText(w, lang) : w.used_percent + "%"}</span>
              {:else}
                <span class="rwr">{agentSummary(state, provider, lang)}</span>
              {/if}
            </div>
          {/each}
        </div>
      </div>
    {/if}
  </div>
{/if}
