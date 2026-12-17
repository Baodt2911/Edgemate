<script lang="ts">
  import Icon from "./Icon.svelte";
  import { t, type Lang } from "$lib/i18n";
  import { installUpdate, type UpdateState } from "$lib/api";

  let { lang, update, dismissed, ondismiss, install = installUpdate }: {
    lang: Lang; update: UpdateState;
    /** The version the user closed (kept by the dock, so it outlives this component). */
    dismissed: string | null; ondismiss: (version: string) => void;
    /** Installs (the app quits for it). "not_saved": something could not be saved first, already said. */
    install?: () => Promise<void>;
  } = $props();

  /** The error of the last click, for the version it was about. */
  let error = $state<{ version: string; key: "updateBusy" | "updateFailed" } | null>(null);

  const offer = $derived(update.state === "available" || update.state === "ready" || update.state === "downloading" || update.state === "install_failed" ? update : null);
  /** Rust opens the release page instead of installing. */
  const manual = $derived((update.state === "available" && update.kind === "manual") || update.state === "install_failed");

  function go() {
    if (!offer) return;
    const version = offer.version;
    error = null;
    install().catch((e) => { if (e !== "not_saved") error = { version, key: e === "busy" ? "updateBusy" : "updateFailed" }; });
  }
</script>

{#if offer && offer.version !== dismissed}
  <div class="qband uband" role="status">
    <span class="qt">
      {#if offer.state === "downloading"}
        {t("updateDownloading", lang, { pct: offer.percent ?? 0 })}
      {:else}
        {t("updateAvailable", lang, { version: offer.version })}
        {#if offer.state === "install_failed"}<small class="uerr">{t("updateFailed", lang)}</small>{/if}
        {#if error && error.version === offer.version}<small class="uerr">{t(error.key, lang)}</small>{/if}
      {/if}
    </span>
    {#if offer.state !== "downloading"}
      <button type="button" class="qa pri ugo" onclick={go}>{t(manual ? "updateDownload" : "updateInstall", lang)}</button>
      <button type="button" class="ib sm ux" aria-label={t("dismiss", lang)} onclick={() => ondismiss(offer.version)}><Icon name="x" /></button>
    {/if}
  </div>
{/if}
