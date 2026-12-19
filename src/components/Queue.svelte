<script lang="ts">
  import Icon from "./Icon.svelte";
  import { t, type Lang } from "#lib/i18n";
  import { preview, type Queue } from "#lib/queue";

  let { queue, lang, onsendnow, onedit, onremove, onresume, onclear, onleave }: {
    queue: Queue; lang: Lang;
    /** The whole list is about to go: the focus must leave it first (to the composer). */
    onleave: () => void;
    onsendnow: (id: string) => void; onedit: (id: string) => void; onremove: (id: string) => void;
    onresume: () => void; onclear: () => void;
  } = $props();

  let list: HTMLDivElement | undefined = $state();
  /** A row about to go away while it holds the focus: the focus moves to the list first (a
   *  removed focused button crashes WebKitGTK's accessibility layer). */
  function act(f: (id: string) => void, id: string) {
    if (list && list.contains(document.activeElement)) {
      if (queue.items.length === 1) onleave();
      else list.focus({ preventScroll: true });
    }
    f(id);
  }
  function key(e: KeyboardEvent, id: string) {
    if (e.key === "Delete" || e.key === "Backspace") { e.preventDefault(); act(onremove, id); }
  }
</script>

{#if queue.items.length}
  <div class="queue" class:paused={queue.paused} bind:this={list} tabindex="-1" role="list" aria-label={t("queued", lang, { n: queue.items.length })}>
    <div class="qhead">
      <Icon name="queue" /><span>{queue.paused ? t("queuePaused", lang) : t("queued", lang, { n: queue.items.length })}</span>
      {#if queue.paused}
        <button type="button" class="ib sm" aria-label={t("queueResume", lang)} title={t("queueResume", lang)} onclick={() => { list?.focus({ preventScroll: true }); onresume(); }}><Icon name="play" /></button>
        <button type="button" class="ib sm" aria-label={t("queueClear", lang)} title={t("queueClear", lang)} onclick={() => { onleave(); onclear(); }}><Icon name="trash" /></button>
      {/if}
    </div>
    {#each queue.items as item (item.id)}
      <div class="qrow" role="listitem">
        <span class="qtext">{preview(item)}{#if item.atts.length}<span class="qimg">{t("imagesLabel", lang, { n: item.atts.length })}</span>{/if}</span>
        <span class="qacts">
          <button type="button" class="ib sm" aria-label={t("queueSendNow", lang)} title={t("queueSendNow", lang)} onkeydown={(e) => key(e, item.id)} onclick={() => act(onsendnow, item.id)}><Icon name="send" /></button>
          <button type="button" class="ib sm" aria-label={t("queueEdit", lang)} title={t("queueEdit", lang)} onkeydown={(e) => key(e, item.id)} onclick={() => act(onedit, item.id)}><Icon name="edit" /></button>
          <button type="button" class="ib sm" aria-label={t("queueRemove", lang)} title={t("queueRemove", lang)} onkeydown={(e) => key(e, item.id)} onclick={() => act(onremove, item.id)}><Icon name="x" /></button>
        </span>
      </div>
    {/each}
  </div>
{/if}
