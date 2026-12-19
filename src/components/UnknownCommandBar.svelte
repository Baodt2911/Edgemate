<script lang="ts">
  import { t, type Lang } from "#lib/i18n";
  /** A `/token` that is no command of the agent: never sent by itself; the user says what it is. */
  let { token, agentName, lang, onsend, onterminal, onescape }: { token: string; agentName: string; lang: Lang; onsend: () => void; onterminal: () => void; onescape: () => void } = $props();
  /** A very long token is shortened (its whole text stays in the editor). */
  const shown = $derived(token.length > 40 ? token.slice(0, 39) + "…" : token);
  /** Esc on a focused button closes the bar here: it must not reach the dock (which would hide). */
  function key(e: KeyboardEvent) {
    if (e.key !== "Escape") return;
    e.preventDefault();
    e.stopPropagation();
    onescape();
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions -->
<div class="unknowncmd" role="status" data-focus="keep" onkeydown={key}>
  <span class="ut">{t("unknownCmd", lang, { token: shown, agent: agentName })}</span>
  <button type="button" class="qa uc-send" onclick={onsend}>{t("sendAsMessage", lang)}</button>
  <button type="button" class="qa uc-term" onclick={onterminal}>{t("openInTerminal", lang)}</button>
</div>
