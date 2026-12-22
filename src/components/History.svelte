<script lang="ts">
  import { tick, untrack } from "svelte";
  import Icon from "./Icon.svelte";
  import { t, type Lang } from "#lib/i18n";
  import { agentMeta } from "#lib/agents";
  import { relativeTime, groupByDay } from "#lib/conversations";
  import { AGENTS } from "#lib/agents";
  import { holdFocus } from "#lib/holdFocus";
  import type { ConvSummary } from "#lib/api";

  let { lang, items, current, query, onquery, onopen, ondelete, ondeleteall, onmore, hasMore = false }: {
    lang: Lang; items: ConvSummary[]; current: string; query: string; hasMore?: boolean;
    onquery: (q: string) => void; onopen: (id: string) => void; ondelete: (id: string) => void; ondeleteall: () => void; onmore: () => void;
  } = $props();

  // Deleting asks once more, in place (no system dialog).
  let confirmId = $state<string | null>(null);
  let confirmAll = $state(false);
  const now = Date.now();
  let searchEl: HTMLInputElement;
  $effect(() => { searchEl?.focus(); });

  let agentFilter = $state<ConvSummary["agent"] | null>(null);
  const visible = $derived(agentFilter ? items.filter((s) => s.agent === agentFilter) : items);
  const groups = $derived(groupByDay(visible, now));
  const dayLabel = { today: "dayToday", yesterday: "dayYesterday", week: "dayWeek", older: "dayOlder" } as const;
  let rowsEl: HTMLElement;
  const order = $derived(groups.map((g) => g.key + ": " + g.items.map((s) => s.id).join(" ")).join("; "));
  // Before rows are moved (also to another day) or removed: the search field holds the focus meanwhile.
  $effect.pre(() => {
    void order;
    const back = untrack(() => holdFocus(rowsEl, () => searchEl));
    if (back) void tick().then(() => back()?.scrollIntoView({ block: "nearest" }));
  });
  // A filter can leave too few rows to scroll, so the next page would never be asked for.
  $effect(() => {
    void visible.length;
    if (agentFilter && hasMore && rowsEl && rowsEl.scrollHeight <= rowsEl.clientHeight) onmore();
  });

  function scrolled(e: Event) {
    const el = e.currentTarget as HTMLElement;
    if (el.scrollTop + el.clientHeight >= el.scrollHeight - 40) onmore();
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="hist" role="dialog" tabindex="-1" aria-label={t("history", lang)} onclick={(e) => e.stopPropagation()}>
  <input bind:this={searchEl} type="search" placeholder={t("searchHistory", lang)} value={query} oninput={(e) => onquery(e.currentTarget.value)} />
  <div class="filters" role="group" aria-label={t("agentFilter", lang)}>
    <button type="button" aria-pressed={agentFilter === null} onclick={() => (agentFilter = null)}>{t("allAgents", lang)}</button>
    {#each AGENTS as a (a.kind)}
      <button type="button" aria-pressed={agentFilter === a.kind} onclick={() => (agentFilter = a.kind)}>{a.name}</button>
    {/each}
  </div>
  <div class="rows" bind:this={rowsEl} onscroll={scrolled}>
    {#each groups as g (g.key)}
      <div class="grp">{t(dayLabel[g.key], lang)}</div>
    {#each g.items as s (s.id)}
      {@const a = agentMeta(s.agent)}
      <div class="row" class:cur={s.id === current} data-chat={s.id}>
        <button class="open" type="button" onclick={() => onopen(s.id)}>
          <img class="agico" class:inv={a.invert} src={a.icon} alt="" />
          <span class="title">{s.title || t("newChat", lang)}</span>
          {#if s.running}<span class="dot run" role="img" aria-label={t("running", lang)} title={t("running", lang)}></span>{:else if s.unread}<span class="dot unread" role="img" aria-label={t("unreadReply", lang)} title={t("unreadReply", lang)}></span>{/if}
          <span class="time">{relativeTime(s.updated_at, now, lang)}</span>
        </button>
        {#if confirmId === s.id}
          <button class="del confirm" type="button" onclick={() => { confirmId = null; ondelete(s.id); }}>{t("deleteChat", lang)}</button>
        {:else}
          <button class="del" type="button" aria-label={t("deleteChat", lang)} title={t("deleteChat", lang)} onclick={() => (confirmId = s.id)}><Icon name="x" /></button>
        {/if}
      </div>
    {/each}
    {:else}
      <div class="pnote">{query || agentFilter ? t("noMatches", lang) : t("noChats", lang)}</div>
    {/each}
  </div>
  {#if items.length && !query}
    <div class="foot">
      {#if confirmAll}
        <span>{t("deleteAllConfirm", lang)}</span>
        <button type="button" class="danger" onclick={() => { confirmAll = false; ondeleteall(); }}>{t("deleteAll", lang)}</button>
        <button type="button" class="ib sm" aria-label={t("dismiss", lang)} onclick={() => (confirmAll = false)}><Icon name="x" /></button>
      {:else}
        <button type="button" class="link" onclick={() => (confirmAll = true)}>{t("deleteAll", lang)}</button>
      {/if}
    </div>
  {/if}
</div>
