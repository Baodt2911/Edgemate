<script lang="ts">
  import { t, type Lang } from "$lib/i18n";
  import type { ContextState } from "$lib/api";
  import { clock, contextLeft, contextPercent, fmtTokens, ringLevel } from "$lib/quota";
  import RingGauge from "./RingGauge.svelte";

  let { lang, state: ctx, onnew, open, ontoggle }: {
    lang: Lang; state: ContextState | null; onnew: () => void;
    /** Controlled by the dock so that popovers close each other; alone, the ring keeps its own. */
    open?: boolean; ontoggle?: (open: boolean) => void;
  } = $props();

  let local = $state(false);
  const shown = $derived(open ?? local);
  const pct = $derived(contextPercent(ctx));
  const known = $derived(ctx !== null && pct !== null);
  const toggle = () => { local = !shown; ontoggle?.(local); };
</script>

<div class="rwrap">
  <RingGauge pct={known ? pct : null} level={ringLevel(known ? pct : null)} label={known ? String(pct) : "–"} title={t("ctxTitle", lang)} expanded={shown} onclick={toggle} />
  {#if shown}
    <div class="rpop" role="dialog" aria-label={t("ctxTitle", lang)}>
      {#if ctx && known}
        <div class="rmain">{t("ctxPopover", lang, { used: fmtTokens(ctx.used, lang), window: fmtTokens(ctx.window, lang) })}</div>
        <div class="rsub">{t("ctxLeft", lang, { left: fmtTokens(contextLeft(ctx), lang) })}</div>
        {#if ctx.compact_threshold}<div class="rsub">{t("ctxCompactAt", lang, { n: fmtTokens(ctx.compact_threshold, lang) })}</div>{/if}
        {#if ctx.compacted}<div class="rsub">{t("ctxCompacted", lang)}</div>{/if}
        {#if ctx.at > 0}<div class="rsub">{t("ctxUpdatedAt", lang, { time: clock(ctx.at) })}</div>{/if}
      {:else}
        <div class="rsub">{t("ctxNone", lang)}</div>
      {/if}
      <button type="button" class="rnew" onclick={() => { if (open === undefined) local = false; ontoggle?.(false); onnew(); }}>{t("newChat", lang)}</button>
    </div>
  {/if}
</div>
