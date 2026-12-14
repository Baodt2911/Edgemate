<script lang="ts">
  import { t, type Lang } from "$lib/i18n";
  import { composerHeight } from "$lib/composerSize";

  let { lang, agentName, folderLabel, folderLocked = false, running = false, onsend, onstop, onfolder }: {
    lang: Lang; agentName: string; folderLabel: string; folderLocked?: boolean; running?: boolean;
    onsend: (text: string) => void; onstop: () => void; onfolder: () => void;
  } = $props();

  let text = $state("");
  let ta: HTMLTextAreaElement;

  // Grow from 2 to 5 lines as the text gets longer, then scroll inside the box.
  function fit() {
    if (!ta) return;
    const cs = getComputedStyle(ta);
    ta.style.height = "auto";
    const { height, scroll } = composerHeight(ta.scrollHeight, parseFloat(cs.lineHeight), parseFloat(cs.paddingTop) + parseFloat(cs.paddingBottom));
    ta.style.height = height + "px";
    ta.style.overflowY = scroll ? "auto" : "hidden";
  }
  $effect(() => { text; fit(); });

  export function focus() { ta?.focus(); }
  export function setText(v: string) { text = v; ta?.focus(); }

  function submit() {
    const v = text.trim();
    if (!v || running) return;
    onsend(v);
    text = "";
  }
  function key(e: KeyboardEvent) {
    // Enter while an IME (e.g. Vietnamese Telex) is composing confirms the word, not the message.
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); submit(); }
  }
</script>

<div class="comp">
  <textarea bind:this={ta} bind:value={text} rows="2" placeholder={t("askPlaceholder", lang)} onkeydown={key}></textarea>
  <div class="crow">
    <button class="chipbtn" type="button" disabled>{agentName}</button>
    <button class="chipbtn" type="button" title={folderLocked ? t("folderLocked", lang) : t("chooseFolder", lang)} disabled={folderLocked} onclick={onfolder}>📁 {folderLabel}</button>
    {#if running}
      <button class="send" type="button" aria-label={t("stop", lang)} onclick={onstop}>
        <svg viewBox="0 0 24 24" fill="currentColor"><rect x="7" y="7" width="10" height="10" rx="2"/></svg>
      </button>
    {:else}
      <button class="send" type="button" aria-label={t("send", lang)} onclick={submit}>
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 19V5M6 11l6-6 6 6"/></svg>
      </button>
    {/if}
  </div>
</div>
