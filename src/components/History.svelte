<script lang="ts">
  import { t, type Lang } from "$lib/i18n";
  import { agentMeta } from "$lib/agents";
  import { relativeTime } from "$lib/conversations";
  import type { ConvSummary } from "$lib/api";

  let { lang, items, current, query, onquery, onopen, ondelete, ondeleteall, onmore }: {
    lang: Lang; items: ConvSummary[]; current: string; query: string;
    onquery: (q: string) => void; onopen: (id: string) => void; ondelete: (id: string) => void; ondeleteall: () => void; onmore: () => void;
  } = $props();

  // Deleting asks once more, in place (no system dialog).
  let confirmId = $state<string | null>(null);
  let confirmAll = $state(false);
  const now = Date.now();
  let searchEl: HTMLInputElement;
  $effect(() => { searchEl?.focus(); });

  function scrolled(e: Event) {
    const el = e.currentTarget as HTMLElement;
    if (el.scrollTop + el.clientHeight >= el.scrollHeight - 40) onmore();
  }
</script>

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="hist" role="dialog" tabindex="-1" aria-label={t("history", lang)} onclick={(e) => e.stopPropagation()}>
  <input bind:this={searchEl} type="search" placeholder={t("searchHistory", lang)} value={query} oninput={(e) => onquery(e.currentTarget.value)} />
  <div class="rows" onscroll={scrolled}>
    {#each items as s (s.id)}
      {@const a = agentMeta(s.agent)}
      <div class="row" class:cur={s.id === current}>
        <button class="open" type="button" onclick={() => onopen(s.id)}>
          <img class="agico" class:inv={a.invert} src={a.icon} alt="" />
          <span class="title">{s.title || t("newChat", lang)}</span>
          {#if s.running}<span class="dot run" title={t("running", lang)}></span>{:else if s.unread}<span class="dot unread" title={t("unreadReply", lang)}></span>{/if}
          <span class="time">{relativeTime(s.updated_at, now, lang)}</span>
        </button>
        {#if confirmId === s.id}
          <button class="del confirm" type="button" onclick={() => { confirmId = null; ondelete(s.id); }}>{t("deleteChat", lang)}</button>
        {:else}
          <button class="del" type="button" aria-label={t("deleteChat", lang)} title={t("deleteChat", lang)} onclick={() => (confirmId = s.id)}>✕</button>
        {/if}
      </div>
    {:else}
      <div class="pnote">{query ? t("noMatches", lang) : t("noChats", lang)}</div>
    {/each}
  </div>
  {#if items.length && !query}
    <div class="foot">
      {#if confirmAll}
        <span>{t("deleteAllConfirm", lang)}</span>
        <button type="button" class="danger" onclick={() => { confirmAll = false; ondeleteall(); }}>{t("deleteAll", lang)}</button>
        <button type="button" class="ib sm" aria-label={t("dismiss", lang)} onclick={() => (confirmAll = false)}>✕</button>
      {:else}
        <button type="button" class="link" onclick={() => (confirmAll = true)}>{t("deleteAll", lang)}</button>
      {/if}
    </div>
  {/if}
</div>
