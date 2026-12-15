<script lang="ts">
  import Icon from "./Icon.svelte";
  import { canDismiss } from "$lib/focusReturn";
  import { t, type Lang } from "$lib/i18n";
  let { url, label = "", lang, onclose }: { url: string | null; label?: string; lang: Lang; onclose: () => void } = $props();

  // Esc closes the image, not the dock: handled in the capture phase before the dock's own Esc.
  $effect(() => {
    if (!url) return;
    // Mouse previews retain the editor caret. Do not type into the covered
    // draft or submit it with Enter while the image is open.
    const key = (e: KeyboardEvent) => {
      if (e.isComposing || e.keyCode === 229 || e.defaultPrevented) return;
      if (e.target instanceof HTMLTextAreaElement && e.key !== "Tab" && e.key !== "Escape") {
        e.preventDefault();
        e.stopImmediatePropagation();
        return;
      }
      if (!canDismiss(e)) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      onclose();
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  });
</script>

{#if url}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="lb" data-focus="keep" onclick={(e) => { if (e.target === e.currentTarget) onclose(); }}>
    <button class="x" type="button" aria-label={t("closeImage", lang)} onclick={onclose}><Icon name="x" /></button>
    <img src={url} alt={label} />
    {#if label}<div class="cap">{label}</div>{/if}
  </div>
{/if}
