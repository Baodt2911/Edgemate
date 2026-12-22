<script lang="ts">
  import { tick, untrack } from "svelte";
  import { t, type Lang } from "#lib/i18n";
  import { agentMeta } from "#lib/agents";
  import { holdFocus } from "#lib/holdFocus";
  import type { ConvSummary } from "#lib/api";

  /** `safe`: where the focus goes when its chip moves or leaves the row (the editor). */
  let { lang, items, current, onopen, safe }: { lang: Lang; items: ConvSummary[]; current: string; onopen: (id: string) => void; safe: () => HTMLElement | null } = $props();
  const shown = $derived(items.slice(0, 8));
  const order = $derived(shown.map((s) => s.id).join(" "));
  /** What decides where each chip stands. */
  const layout = $derived(JSON.stringify(shown.map((s) => [s.id, s.title])));
  let row = $state<HTMLElement>();

  // Before the chips are moved.
  $effect.pre(() => {
    void order;
    const back = untrack(() => holdFocus(row, safe));
    if (back) void tick().then(() => reveal(back()));
  });

  // After they are drawn: a new title before the focused chip pushes it along.
  $effect(() => {
    void layout;
    untrack(() => reveal(document.activeElement));
  });

  /** The focused chip clear of the row's start and of the fade at its end (the row's
   *  `scroll-padding`, which WebKit does not follow for the Tab key). Only the row scrolls. */
  function reveal(chip: Element | null) {
    if (!chip || !row?.contains(chip) || chip !== document.activeElement) return;
    const r = row.getBoundingClientRect(), c = chip.getBoundingClientRect();
    const past = c.right - (r.right - 24), before = r.left + 14 - c.left;
    if (past > 0) row.scrollLeft += past;
    else if (before > 0) row.scrollLeft -= before;
  }

  /** A plain mouse wheel only turns up and down: here it moves the row sideways. A sideways
   *  wheel or swipe (and Shift + wheel) already does, by the browser; Ctrl + wheel is a zoom. */
  function wheel(e: WheelEvent & { currentTarget: HTMLElement }) {
    if (e.ctrlKey || Math.abs(e.deltaY) <= Math.abs(e.deltaX)) return;
    e.preventDefault(); // a slanted one would also move the row by its sideways part
    const el = e.currentTarget;
    el.scrollLeft += e.deltaY * (e.deltaMode === WheelEvent.DOM_DELTA_LINE ? 16 : e.deltaMode === WheelEvent.DOM_DELTA_PAGE ? el.clientWidth : 1);
  }
</script>

{#if shown.length}
  <!-- The browser scrolls to a focused chip after the event: it is corrected in the next frame. -->
  <nav class="recent" aria-label={t("recentChats", lang)} bind:this={row} onwheel={wheel} onfocusin={(e) => { const chip = e.target as Element; requestAnimationFrame(() => reveal(chip)); }}>
    {#each shown as s (s.id)}
      <button class="chip" type="button" title={s.title} data-chat={s.id} aria-current={s.id === current ? "true" : undefined} onclick={() => onopen(s.id)}>
        <!-- The agent's dot blinks while its chat answers; otherwise it is only decoration. -->
        <span class="agdot" class:run={s.running} style:color={agentMeta(s.agent).accent} role={s.running ? "img" : undefined} aria-label={s.running ? t("running", lang) : undefined}></span>
        <span class="chiplabel">{s.title || t("newChat", lang)}</span>
      </button>
    {/each}
  </nav>
{/if}
