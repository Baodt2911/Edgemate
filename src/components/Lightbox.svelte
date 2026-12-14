<script lang="ts">
  import { t, type Lang } from "$lib/i18n";
  let { url, label = "", lang, onclose }: { url: string | null; label?: string; lang: Lang; onclose: () => void } = $props();

  // Esc closes the image, not the dock: handled in the capture phase before the dock's own Esc.
  $effect(() => {
    if (!url) return;
    const esc = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      e.preventDefault();
      e.stopImmediatePropagation();
      onclose();
    };
    window.addEventListener("keydown", esc, true);
    return () => window.removeEventListener("keydown", esc, true);
  });
</script>

{#if url}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="lb" onclick={(e) => { if (e.target === e.currentTarget) onclose(); }}>
    <button class="x" type="button" aria-label={t("closeImage", lang)} onclick={onclose}>✕</button>
    <img src={url} alt={label} />
    {#if label}<div class="cap">{label}</div>{/if}
  </div>
{/if}
