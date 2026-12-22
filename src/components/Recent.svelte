<script lang="ts">
  import { t, type Lang } from "#lib/i18n";
  import { agentMeta } from "#lib/agents";
  import type { ConvSummary } from "#lib/api";

  let { lang, items, current, onopen }: { lang: Lang; items: ConvSummary[]; current: string; onopen: (id: string) => void } = $props();
  const shown = $derived(items.slice(0, 8));

  /** A plain mouse wheel only turns up and down: here it moves the row sideways. A sideways
   *  wheel or swipe (and Shift + wheel) already does, by the browser. */
  function wheel(e: WheelEvent & { currentTarget: HTMLElement }) {
    if (Math.abs(e.deltaY) > Math.abs(e.deltaX)) e.currentTarget.scrollLeft += e.deltaY;
  }
</script>

{#if shown.length}
  <nav class="recent" aria-label={t("recentChats", lang)} onwheel={wheel}>
    {#each shown as s (s.id)}
      <button class="chip" type="button" title={s.title} aria-current={s.id === current ? "true" : undefined} onclick={() => onopen(s.id)}>
        <!-- The agent's dot blinks while its chat answers; otherwise it is only decoration. -->
        <span class="agdot" class:run={s.running} style:color={agentMeta(s.agent).accent} role={s.running ? "img" : undefined} aria-label={s.running ? t("running", lang) : undefined}></span>
        <span class="chiplabel">{s.title || t("newChat", lang)}</span>
      </button>
    {/each}
  </nav>
{/if}
