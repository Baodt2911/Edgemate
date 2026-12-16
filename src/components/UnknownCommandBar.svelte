<script lang="ts">
  import { t, type Lang } from "$lib/i18n";
  /** A `/token` that is no command of the agent: never sent by itself; the user says what it is. */
  let { token, agentName, lang, onsend, onterminal }: { token: string; agentName: string; lang: Lang; onsend: () => void; onterminal: () => void } = $props();
</script>

<div class="unknowncmd" role="status" data-focus="keep">
  <span class="ut">{t("unknownCmd", lang, { token, agent: agentName })}</span>
  <button type="button" class="qa uc-send" onclick={onsend}>{t("sendAsMessage", lang)}</button>
  <button type="button" class="qa uc-term" onclick={onterminal}>{t("openInTerminal", lang)}</button>
</div>
