<script lang="ts">
  import Icon from "./Icon.svelte";
  import { renderMarkdown } from "#lib/markdown";
  import type { ActivitySummary } from "#lib/activity";
  import { rowHidesSomething, rowsSummary, rowVerb, toolRow } from "#lib/toolRow";
  import { noticeText, t, type Lang, type MsgKey } from "#lib/i18n";
  import { plainText, splitTokens } from "#lib/attachments";
  import { agentMeta } from "#lib/agents";
  import { openLocalFile, type AgentKind, type MsgStatus } from "#lib/api";
  import type { AgentStatus, Msg, PlanStep, TaskInfo, ToolCall } from "#lib/chatStore";
  import { liveActivity, planProgress, turnTimeLabel } from "#lib/turnStatus";

  let { role, text, agentName = "", agent = null, modelName = "", status = "done", activity = { commands: 0, files: 0, others: 0 }, running = false, lang, images = [], paths = [], onimage, tools = [], startedAt, elapsedMs, thinking = false, now = Date.now(), tasks = [], plan, agentStatus, from = null, folder = null, convId = "", whole }: {
    role: "user" | "assistant" | "notice"; text: string; agentName?: string; agent?: AgentKind | null; modelName?: string; status?: MsgStatus; activity?: ActivitySummary; running?: boolean; lang: Lang;
    images?: string[]; paths?: string[]; onimage?: (url: string, label: string, path?: string) => void;
    /** The answer's tool calls, shown only when its summary is pressed. */
    tools?: ToolCall[]; startedAt?: number; elapsedMs?: number; thinking?: boolean;
    /** Subagents and background commands of this answer, its plan, and a compaction or retry. */
    tasks?: TaskInfo[]; plan?: PlanStep[]; agentStatus?: AgentStatus;
    /** The clock of a running turn (the dock ticks it once a second). */
    now?: number;
    /** A switch line: the agent that answered before it (drawn as "from → to"). */
    from?: AgentKind | null;
    /** The chat's working folder: paths inside it are shown relative to it. */
    folder?: string | null;
    /** The chat this answer belongs to: Open file names it, and Rust looks up the folder. */
    convId?: string;
    /** The whole running answer when this is its last part: what still runs may be listed above. */
    whole?: Msg;
  } = $props();

  let open = $state(false);
  /** Folding the list removes the focused call: the focus moves to the summary first (a removed
   *  focused button would crash WebKitGTK's accessibility layer). */
  function toggle(e: MouseEvent) {
    if (open && document.activeElement?.closest(".calls")) (e.currentTarget as HTMLElement).focus({ preventScroll: true });
    open = !open;
  }
  /** A call has something to show when it has output, or a title longer than the folded row. */
  const rows = $derived(tools.map((c) => toolRow(c, folder)));
  const expandable = (c: ToolCall, i: number) => !!c.output || rowHidesSomething(rows[i]);
  let openCalls = $state<Record<number, boolean>>({});
  const timeLabel = $derived(turnTimeLabel({ running, startedAt, elapsedMs, status }, now, lang));
  const live = $derived(running ? liveActivity({ thinking, text, tools: whole?.tools ?? tools, tasks: whole?.tasks ?? tasks, status: agentStatus }) : null);
  const act = $derived(rowsSummary(rows, lang));
  const progress = $derived(planProgress(plan));
  const subagents = $derived(tasks.filter((x) => x.kind === "subagent"));
  const bg = $derived(tasks.filter((x) => x.kind !== "subagent"));
  const summary = $derived([act, subagents.length ? t("subagentsCount", lang, { n: subagents.length }) : "", progress ? t("planProgress", lang, progress) : ""].filter(Boolean).join(" · "));
  const stateIcon = (s: TaskInfo["state"]): "check" | "x" | null => (s === "done" ? "check" : s === "failed" || s === "stopped" ? "x" : null);
  const liveText = $derived.by(() => {
    if (!live) return "";
    if (live.mode === "thinking") return t("thinking", lang);
    if (live.mode === "compacting") return t("compacting", lang);
    if (live.mode === "retrying") return t("retrying", lang, { attempt: live.attempt ?? "?", max: live.max ?? "?" });
    if (live.mode === "subagents") return t("runningSubagents", lang, { n: live.count, title: live.title });
    if (live.mode === "tool") {
      const name = live.title || "…";
      return t(live.kind === "command" ? "runningCmd" : live.kind === "file_edit" ? "editingFile" : "usingTool", lang, { name });
    }
    return text ? "" : t("working", lang);
  });

  /** The user's text split around its image tokens (chips with a hover preview); a typed
   *  "[Image #1]" is only text. */
  const parts = $derived(role === "user" ? splitTokens(text, images.map((u) => (u.startsWith("data:") ? u : ""))) : []);

  const html = $derived(role === "assistant" ? renderMarkdown(text, { open: t("openFile", lang), copy: t("copyPath", lang) }) : "");

  /** The sent message's text (image tokens as "[Image #n]"), copied from the button beside it. */
  let copied = $state<boolean | null>(null);
  async function copyText() {
    try {
      if (!navigator.clipboard) throw new Error("no clipboard");
      await navigator.clipboard.writeText(plainText(text));
      copied = true;
    } catch {
      copied = false;
    }
    setTimeout(() => (copied = null), 1500);
  }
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

  /** The link and the copy icon of a local file link: only a press acts; rendering never opens anything. */
  async function fileAction(e: MouseEvent) {
    const btn = (e.target as Element).closest<HTMLButtonElement>("button.flink, button.fcopy");
    if (!btn) return;
    e.preventDefault();
    // One press, one open: a double click, or a held Enter, while the first is pending is ignored.
    if (btn.classList.contains("flink")) {
      if (btn.dataset.busy) return;
      btn.dataset.busy = "1";
    }
    const box = btn.closest(".fileref");
    const path = btn.dataset.path ?? "";
    if (btn.classList.contains("fcopy")) {
      // The label to come back to is kept on the button, so a second click while "Copied" shows
      // does not make "Copied" the label for good. The icon keeps its picture and changes its title.
      const icon = !!btn.closest(".fileref");
      btn.dataset.label ??= icon ? btn.getAttribute("aria-label") ?? "" : btn.textContent ?? "";
      // Only the latest copy press shows its result: an earlier write that settles later is ignored.
      const attempt = String(Number(btn.dataset.attempt ?? 0) + 1);
      btn.dataset.attempt = attempt;
      let ok = false;
      try {
        if (!navigator.clipboard) throw new Error("no clipboard");
        await navigator.clipboard.writeText(path);
        ok = true;
      } catch {
        ok = false;
      }
      if (btn.dataset.attempt !== attempt) return;
      const shown = t(ok ? "copied" : "copyFailed", lang);
      if (icon) {
        btn.title = shown;
        btn.setAttribute("aria-label", shown);
        btn.classList.toggle("done", ok);
        btn.classList.toggle("fail", !ok);
      } else btn.textContent = shown;
      clearTimeout(Number(btn.dataset.timer));
      btn.dataset.timer = String(setTimeout(() => {
        const label = btn.dataset.label ?? "";
        if (icon) {
          btn.title = label;
          btn.setAttribute("aria-label", label);
          btn.classList.remove("done", "fail");
        } else btn.textContent = label;
      }, 1500));
      return;
    }
    // A new open replaces the last refusal (copying the path leaves it on screen).
    const oldErr = box?.nextElementSibling?.classList.contains("ferr") ? box.nextElementSibling : null;
    if (oldErr) {
      oldErr.remove(); // the note holds no focusable element
      box?.classList.remove("haserr");
    }
    try {
      await openLocalFile(convId, path);
    } catch (err) {
      const code = String(err);
      const known = ["unknown_chat", "not_found", "unsupported_type", "invalid_path", "open_failed"].find((c) => code.includes(c));
      const note = document.createElement("span");
      note.className = "ferr";
      const msg = document.createElement("span");
      msg.setAttribute("role", "status");
      msg.textContent = t(("fileErr_" + (known ?? "open_failed")) as MsgKey, lang) + " ";
      note.append(msg);
      box?.classList.add("haserr"); // the copy icon stays visible next to the error
      box?.after(note);
    } finally {
      // Held down, Enter repeats faster than the open settles; keep the button quiet briefly.
      setTimeout(() => delete btn.dataset.busy, 800);
    }
  }
  /** A held Enter on a button repeats click: the repeats are dropped, the first press counts. */
  function fileKey(e: KeyboardEvent) {
    if (e.repeat && (e.target as Element).closest("button.flink, button.fcopy")) e.preventDefault();
  }
  /** A new render replaces the buttons: a focused one hands focus to the text block first (a
   *  removed focused button would crash WebKitGTK's accessibility layer). */
  let mdEl = $state<HTMLElement | null>(null);
  $effect.pre(() => {
    html;
    if (mdEl && document.activeElement && document.activeElement !== mdEl && mdEl.contains(document.activeElement)) mdEl.focus({ preventScroll: true });
  });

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
  <div class="merow">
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
  <button type="button" class="mecopy" title={t(copied === null ? "copy" : copied ? "copied" : "copyFailed", lang)} aria-label={t("copy", lang)} onclick={copyText}><Icon name={copied ? "check" : "copy"} /></button>
  </div>
{:else if role === "notice"}
  {#if text.startsWith("switched:")}
    {@const label = noticeText(text, lang, (a) => agentMeta(a as AgentKind).name)}
    {@const to = agentMeta(text.slice("switched:".length) as AgentKind)}
    {#if from && from !== to.kind}
      {@const f = agentMeta(from)}
      <div class="switchline" role="separator" aria-label={label}>
        <span class="sw"><img class="agico" class:inv={f.invert} src={f.icon} alt="" />{f.name}</span>
        <span class="arrow" aria-hidden="true">→</span>
        <span class="sw to"><img class="agico" class:inv={to.invert} src={to.icon} alt="" />{to.name}</span>
      </div>
    {:else}
      <div class="switchline" role="separator">{label}</div>
    {/if}
  {:else}
    <div class="notice">{noticeText(text, lang, (a) => agentMeta(a as AgentKind).name)}</div>
  {/if}
{:else}
  <div class="msg ai">
    <div class="who">
      {#if agent}{@const a = agentMeta(agent)}<img class="agico" class:inv={a.invert} src={a.icon} alt="" />{/if}
      <span>{agentName}</span>{#if modelName}{" "}<span class="mdl">· {modelName}</span>{/if}
    </div>
    {#if timeLabel}<div class="turn">{#if running && !liveText}<span class="pulse" aria-hidden="true"></span>{/if}{timeLabel}{#if progress}<span class="prog">{" · " + t("planProgress", lang, progress)}</span>{/if}</div>{/if}
    {#if liveText}<div class="live" aria-live="polite"><span class="pulse" aria-hidden="true"></span>{liveText}</div>{/if}
    {#if text}<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions --><div class="md" tabindex="-1" bind:this={mdEl} use:codeButtons={html} onclick={fileAction} onkeydown={fileKey}>{@html html}</div>{/if}
    {#if summary}
      <button type="button" class="act" aria-expanded={open} onclick={toggle}><span class="chev" aria-hidden="true">{open ? "▾" : "▸"}</span><span class="at">{summary}</span></button>
      {#if open}
        {#if plan?.length}
          <div class="sect">{t("sectionPlan", lang)}</div>
          <ul class="plan">{#each plan as p, i (i)}<li class={p.state}><span class="pm">{#if p.state === "done"}<Icon name="check" />{:else if p.state === "active"}<span class="pulse" aria-hidden="true"></span>{:else}<span class="dotp" aria-hidden="true"></span>{/if}</span>{p.text}</li>{/each}</ul>
        {/if}
        {#each [[subagents, "sectionSubagents"], [bg, "sectionBackground"]] as const as [list, key] (key)}
          {#if list.length}
            <div class="sect">{t(key, lang)}</div>
            <div class="calls">
              {#each list as x (x.id)}
                <div class="call task" class:bad={x.state === "failed"}>
                  <div class="ch"><span class="ct">{x.title}{#if x.detail}<span class="td">{x.detail}</span>{/if}</span><span class="cs">{#if x.state === "running"}<span class="pulse" aria-hidden="true"></span>{:else}<Icon name={stateIcon(x.state) ?? "check"} />{/if}</span></div>
                </div>
              {/each}
            </div>
          {/if}
        {/each}
        {#if tools.length && (subagents.length || bg.length || plan?.length)}<div class="sect">{t("sectionCalls", lang)}</div>{/if}
        <div class="calls">
          {#each tools as c, i (i)}
            {@const r = rows[i]}
            <div class="call" class:bad={c.ok === false}>
              <button type="button" class="ch" aria-expanded={!!openCalls[i]} disabled={!expandable(c, i)} title={r.full} onclick={() => (openCalls[i] = !openCalls[i])}>
                <span class="ci"><Icon name={r.verb === "ran" ? "term" : r.verb === "edited" ? "edit" : r.verb === "read" ? "file" : r.verb === "searched" ? "search" : "tool"} /></span>
                {#if rowVerb(r, lang)}<span class="cv">{rowVerb(r, lang)}</span>{/if}
                <span class="ct" class:mono={r.verb === "ran"}><span class="cn">{r.name || c.kind}{#if r.more}<span class="cm">{" +" + r.more}</span>{/if}</span>{#if r.dir}<span class="cd">{r.dir}</span>{/if}</span>
                <span class="cs">{#if c.ok === false}<Icon name="x" />{#if c.exitCode != null}{" " + c.exitCode}{/if}{:else if c.ok}<Icon name="check" />{:else}…{/if}</span>
              </button>
              {#if openCalls[i]}
                {#if r.full && rowHidesSomething(r)}<div class="cf">{r.full}</div>{/if}
                {#if c.output}<pre>{c.output}</pre>{#if c.cut}<div class="cut">{t("outputCut", lang)}</div>{/if}{/if}
              {/if}
            </div>
          {/each}
        </div>
      {/if}
    {/if}
    {#if status === "interrupted"}<div class="note">{t("interrupted", lang)}</div>{:else if status === "error"}<div class="note">{t("answerFailed", lang)}</div>{/if}
  </div>
{/if}
