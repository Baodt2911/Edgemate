<script lang="ts">
  import { t, type Lang } from "#lib/i18n";

  /** "Use another agent": opens the dock's own model picker (agents, models, levels) in one place. */
  let { lang, running, onopen }: { lang: Lang; running: boolean; onopen: () => void } = $props();
</script>

<button type="button" class="qswitch" disabled={running} title={running ? t("stopBeforeSwitch", lang) : ""} onclick={onopen}>{t("useOtherAgent", lang)}</button>
