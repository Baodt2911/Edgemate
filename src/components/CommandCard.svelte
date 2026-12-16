<script lang="ts">
  import Icon from "./Icon.svelte";
  import { agentMeta } from "$lib/agents";
  import { t, type Lang } from "$lib/i18n";
  import type { Card } from "$lib/commandCard";
  /** The answer to one of Edgemate's own `/` commands: local, never sent and never stored. */
  let { card, lang, onclose }: { card: Card; lang: Lang; onclose: () => void } = $props();
  const title = $derived(t(card.cmd === "usage" ? "cardUsage" : card.cmd === "status" ? "cardStatus" : "cardContext", lang));
</script>

<div class="cmdcard" role="status">
  <div class="cch"><span class="cct">/{card.cmd} · {title} · {agentMeta(card.agent).name}</span><button type="button" class="ib sm cx" aria-label={t("closeCard", lang)} title={t("closeCard", lang)} onclick={onclose}><Icon name="x" /></button></div>
  {#if card.empty}
    <div class="cce">{card.empty}</div>
  {:else}
    {#each card.rows as r, i (i)}
      <div class="ccr"><span class="ccl">{r.label}</span><span class="ccv">{r.value}</span>{#if r.meter !== undefined}<span class="ccm" aria-hidden="true"><i style={"width:" + Math.round(Math.min(1, Math.max(0, r.meter)) * 100) + "%"}></i></span>{/if}</div>
    {/each}
  {/if}
</div>
