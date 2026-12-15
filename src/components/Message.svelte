<script lang="ts">
  import { renderMarkdown } from "$lib/markdown";
  import { activityLabel, type ActivitySummary } from "$lib/activity";
  import { noticeText, t, type Lang } from "$lib/i18n";
  import { splitTokens } from "$lib/attachments";
  import { agentMeta } from "$lib/agents";
  import type { AgentKind, MsgStatus } from "$lib/api";

  let { role, text, agentName = "", agent = null, modelName = "", status = "done", activity = { commands: 0, files: 0 }, running = false, lang, images = [], paths = [], onimage }: {
    role: "user" | "assistant" | "notice"; text: string; agentName?: string; agent?: AgentKind | null; modelName?: string; status?: MsgStatus; activity?: ActivitySummary; running?: boolean; lang: Lang;
    images?: string[]; paths?: string[]; onimage?: (url: string, label: string, path?: string) => void;
  } = $props();

  /** The user's text split around its image tokens (chips with a hover preview); a typed
   *  "[Image #1]" is only text. */
  const parts = $derived(role === "user" ? splitTokens(text, images.map((u) => (u.startsWith("data:") ? u : ""))) : []);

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
  <div class="msg me">
    {#if images.length}
      <div class="imgs">
        {#each images as url, i (i)}
          {#if url === "pending"}
            <span class="imgwait" aria-hidden="true"></span>
          {:else if url}
            <button type="button" class="imgbtn" onclick={() => onimage?.(url, "[Image #" + (i + 1) + "]", paths[i])}><img src={url} alt={"[Image #" + (i + 1) + "]"} /></button>
          {:else}
            <span class="imgmissing">{t("imageMissing", lang)}</span>
          {/if}
        {/each}
      </div>
    {/if}
    {#each parts as p, i (i)}{#if p.img}<button type="button" class="itok" onclick={() => onimage?.(p.img!, p.text)}>{p.text}<img class="peekimg" src={p.img} alt="" /></button>{:else}{p.text}{/if}{/each}
  </div>
{:else if role === "notice"}
  {#if text.startsWith("switched:")}
    <div class="switchline" role="separator">{noticeText(text, lang, (a) => agentMeta(a as AgentKind).name)}</div>
  {:else}
    <div class="notice">{noticeText(text, lang, (a) => agentMeta(a as AgentKind).name)}</div>
  {/if}
{:else}
  <div class="msg ai">
    <div class="who">
      {#if agent}{@const a = agentMeta(agent)}<img class="agico" class:inv={a.invert} src={a.icon} alt="" />{/if}
      <span>{agentName}</span>{#if modelName}{" "}<span class="mdl">· {modelName}</span>{/if}
    </div>
    {#if text}<div class="md" use:codeButtons={html}>{@html html}</div>{/if}
    {#if act}<div class="act">{act}</div>{/if}
    {#if status === "interrupted"}<div class="act">{t("interrupted", lang)}</div>{:else if status === "error"}<div class="act">{t("answerFailed", lang)}</div>{/if}
    {#if running && !text}<div class="typing">{t("replying", lang)}</div>{/if}
  </div>
{/if}
