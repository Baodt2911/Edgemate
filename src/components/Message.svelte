<script lang="ts">
  import { renderMarkdown } from "$lib/markdown";
  import { activityLabel, type ActivitySummary } from "$lib/activity";
  import { t, type Lang } from "$lib/i18n";

  let { role, text, agentName = "", activity = { commands: 0, files: 0 }, running = false, lang }: {
    role: "user" | "assistant" | "notice"; text: string; agentName?: string; activity?: ActivitySummary; running?: boolean; lang: Lang;
  } = $props();

  const html = $derived(role === "assistant" ? renderMarkdown(text) : "");
  const act = $derived(activityLabel(activity, lang));

  async function copy(btn: HTMLButtonElement, code: string) {
    try {
      if (!navigator.clipboard) throw new Error("no clipboard");
      await navigator.clipboard.writeText(code);
      btn.textContent = t("copied", lang);
    } catch {
      btn.textContent = t("copyFailed", lang);
    }
    setTimeout(() => (btn.textContent = t("copy", lang)), 1500);
  }

  /** Add trusted Copy buttons to code blocks after each render (never parsed from markdown). */
  function codeButtons(node: HTMLElement, _html: string) {
    const apply = () => {
      for (const pre of node.querySelectorAll("pre")) {
        if (pre.parentElement?.classList.contains("code")) continue;
        const wrap = document.createElement("div");
        wrap.className = "code";
        const btn = document.createElement("button");
        btn.type = "button";
        btn.className = "copy";
        btn.textContent = t("copy", lang);
        btn.addEventListener("click", (e) => {
          e.preventDefault();
          e.stopPropagation();
          copy(btn, pre.textContent ?? "");
        });
        pre.replaceWith(wrap);
        wrap.append(btn, pre);
      }
    };
    apply();
    return { update: apply };
  }
</script>

{#if role === "user"}
  <div class="msg me">{text}</div>
{:else if role === "notice"}
  <div class="notice">{t("contextLost", lang)}</div>
{:else}
  <div class="msg ai">
    <div class="who">{agentName}</div>
    {#if text}<div class="md" use:codeButtons={html}>{@html html}</div>{/if}
    {#if act}<div class="act">{act}</div>{/if}
    {#if running && !text}<div class="typing">{t("replying", lang)}</div>{/if}
  </div>
{/if}
