<script lang="ts">
  import { renderMarkdown } from "$lib/markdown";
  import { activityLabel, type ActivitySummary } from "$lib/activity";
  import { t, type Lang } from "$lib/i18n";

  let { role, text, agentName = "", activity = { commands: 0, files: 0 }, running = false, lang }: {
    role: "user" | "assistant"; text: string; agentName?: string; activity?: ActivitySummary; running?: boolean; lang: Lang;
  } = $props();

  const html = $derived(role === "assistant" ? renderMarkdown(text) : "");
  const act = $derived(activityLabel(activity, lang));

  function onClick(e: MouseEvent) {
    const b = (e.target as HTMLElement).closest("[data-copy]") as HTMLButtonElement | null;
    if (!b) return;
    const code = b.parentElement?.querySelector("pre")?.textContent ?? "";
    navigator.clipboard?.writeText(code);
    b.textContent = t("copied", lang);
    setTimeout(() => (b.textContent = t("copy", lang)), 1200);
  }
</script>

{#if role === "user"}
  <div class="msg me">{text}</div>
{:else}
  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
  <div class="msg ai" onclick={onClick}>
    <div class="who">{agentName}</div>
    {#if text}<div class="md">{@html html}</div>{/if}
    {#if act}<div class="act">▸ {act}</div>{/if}
    {#if running && !text}<div class="typing">{t("replying", lang)}</div>{/if}
  </div>
{/if}
