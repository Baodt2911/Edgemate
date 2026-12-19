<script lang="ts">
  import { t, type Lang } from "#lib/i18n";
  import { agentMeta } from "#lib/agents";
  import type { ConvSummary } from "#lib/api";

  let { lang, items, current, onopen }: { lang: Lang; items: ConvSummary[]; current: string; onopen: (id: string) => void } = $props();
  const shown = $derived(items.slice(0, 4));
</script>

{#if shown.length}
  <nav class="recent" aria-label={t("recentChats", lang)}>
    {#each shown as s (s.id)}
      <button class="chip" type="button" title={s.title} aria-current={s.id === current ? "true" : undefined} onclick={() => onopen(s.id)}>
        <span class="agdot" style:background={agentMeta(s.agent).accent}></span>
        <span class="chiplabel">{s.title || t("newChat", lang)}</span>
      </button>
    {/each}
  </nav>
{/if}
