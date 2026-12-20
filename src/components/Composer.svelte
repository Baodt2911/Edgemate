<script lang="ts">
  import Icon from "./Icon.svelte";
  import { mentionFor } from "#lib/mentions";
  import { tick, untrack } from "svelte";
  import { allKeys, t, type Lang, type MsgKey } from "#lib/i18n";
  import { composerHeight } from "#lib/composerSize";
  import { checkImage, fill, hasPlace, hasPlaces, removeImage, reserve, syncTokens, MAX_IMAGES, type Att } from "#lib/attachments";
  import * as api from "#lib/api";
  import { acceptAt, rank, trigger, type Trigger } from "#lib/autocomplete";
  import { TERMINAL_COMMANDS, classify, commandsFor, dockCommands, type SlashCommand } from "#lib/slashCommands";
  import UnknownCommandBar from "./UnknownCommandBar.svelte";
  import { browse, IDLE, type Browse } from "#lib/inputHistory";
  import { submitDraft } from "#lib/draft";
  import Suggest, { type SuggestItem } from "./Suggest.svelte";

  let { sent = [], onDraftChange = () => {}, onneed = () => {}, onorphan = () => {}, dragging = false, lang, agent, agentName, chip = "", chipLocked = false, onchip = () => {}, folderLabel, folderLocked = false, running = false, commands = [], skills = null, cwd = "", onsend, onstop, onfolder, onerror, onimage, oncommand, rings, onqueue = () => false, onsendnow = () => false, onsendfirst = () => {} }: {
    onDraftChange?: () => void;
    /** The messages sent in this chat, oldest first: Up and Down bring them back. */
    sent?: string[];
    dragging?: boolean; lang: Lang; agent: api.AgentKind; agentName: string; chip?: string; chipLocked?: boolean; onchip?: () => void; folderLabel: string; folderLocked?: boolean; running?: boolean;
    /** The agent's `/` commands; `skills` is null for agents without `$` (all but Codex). */
    commands?: api.CommandInfo[]; skills?: api.SkillInfo[] | null; cwd?: string;
    /** Returns false when the dock refused the send (the draft is then kept). */
    onsend: (text: string, atts: Att[]) => boolean; onstop: () => void; onfolder: () => void;
    onerror: (key: MsgKey) => void; onimage: (url: string, label: string) => void;
    /** A `/` command the dock answers or opens in a terminal (tier "dock" or "terminal"); the
     *  agent's own commands are sent like a message. */
    oncommand: (cmd: SlashCommand) => void;
    /** Images whose place is no longer in this draft (the user switched chats meanwhile). */
    /** While an answer runs: Enter queues the message, Ctrl+Enter sends it into the answer, or
     *  (with nothing typed) sends the first queued message now. */
    onqueue?: (text: string, atts: Att[]) => boolean; onsendnow?: (text: string, atts: Att[]) => boolean; onsendfirst?: () => void;
    onorphan?: (placeId: number, atts: Att[], mentions: string[]) => void;
    /** A `/` or `$` list was opened: the agent's commands and skills are wanted. */
    onneed?: () => void;
    /** The context and quota rings, drawn between the folder chip and Send. */
    rings?: import("svelte").Snippet;
  } = $props();

  // ---- / $ @ suggestions
  let trig = $state<Trigger | null>(null);
  let acItems = $state<SuggestItem[]>([]);
  let acSel = $state(0);
  let acHead = $state("");
  let acEmpty = $state("");
  let fileReq = 0;
  /** Which @ search the shown file items answer (trigger place and query): a pick needs the same. */
  let acFor = "";
  let fileTimer: ReturnType<typeof setTimeout> | undefined;

  function closeAc() { trig = null; acItems = []; fileReq++; clearTimeout(fileTimer); }

  // ---- / commands: Edgemate's, the agent's, and the TUI-only ones (opened in a terminal)
  /** Edgemate's text for a command: its own, a terminal one, or one it runs on the chat's thread
   *  (Codex's `compact`, whose catalog entry has no description). */
  const describe = (n: string) => {
    if (dockCommands(agent).includes(n)) return t(("cmd_" + n) as MsgKey, lang);
    if (TERMINAL_COMMANDS[agent].includes(n)) return t("cmd_terminal", lang, { agent: agentName });
    return (allKeys as string[]).includes("cmd_" + n) ? t(("cmd_" + n) as MsgKey, lang) : "";
  };
  const slashCommands = $derived(commandsFor(agent, commands, describe));
  /** A `/token` that is no command: shown in a bar until the user says what it is. */
  let unknown = $state<string | null>(null);
  /** The bar came from Ctrl+Enter: "Send as message" then sends into the running answer. */
  let unknownNow = false;
  /** The draft the bar was shown for: any change to it (typing, a drop, a paste) closes the bar. */
  let unknownFor = "";
  /** Close the bar; a focused bar button hands the focus to the editor first (WebKitGTK). */
  function closeUnknown() {
    if (unknown === null) return;
    if (document.activeElement?.closest(".unknowncmd")) ta?.focus({ preventScroll: true });
    unknown = null;
  }
  $effect(() => {
    void text; void atts.length;
    untrack(() => { if (unknown !== null && text !== unknownFor) closeUnknown(); });
  });
  $effect(() => {
    agent; // another agent: the token may be one of its commands
    untrack(closeUnknown);
  });
  /** Image tokens Edgemate inserted (marked: a typed "[Image #1]" is only text). */
  const IMG = /\[Image #\d+\u200b\]/g;
  /** The draft's own words, without its image tokens: what a `/` command is read from. */
  const wordsOf = (v: string) => v.replace(IMG, "").trim();
  /** Runs a command typed as the draft; the draft's images (and their tokens) stay. */
  function runCommand(cmd: SlashCommand) {
    closeUnknown();
    closeAc();
    text = (text.match(IMG) ?? []).join(" ");
    oncommand(cmd);
  }

  function updateAc() {
    fileReq++; // a pending @ search belongs to the previous trigger
    clearTimeout(fileTimer);
    const caret = ta?.selectionStart ?? text.length;
    const tr = trigger(text, caret);
    if (!tr) return closeAc();
    // Items of another trigger (or an older @ query) must never stay pickable.
    if (!trig || trig.char !== tr.char || trig.start !== tr.start || tr.char === "@") acItems = [];
    trig = tr;
    acSel = 0;
    acEmpty = t("acNone", lang);
    if ((tr.char === "/" || tr.char === "$") && neededFor !== tr.char + tr.start) {
      neededFor = tr.char + tr.start;
      onneed();
    }
    if (tr.char === "/") {
      const mark = { dock: t("mkDock", lang), agent: undefined, terminal: t("mkTerminal", lang) };
      acHead = t("acCommands", lang, { agent: agentName });
      const items = (tier: SlashCommand["tier"]) => rank(slashCommands.filter((c) => c.tier === tier).map((c) => ({ name: c.name, label: "/" + c.name, description: c.description, insert: "/" + c.name, mark: mark[c.tier], cmd: c })), tr.query);
      // Grouped by tier, each ranked on its own: many agent commands never push Edgemate's or the
      // terminal ones out of the list.
      const own = items("dock"), term = items("terminal");
      acItems = [...own, ...items("agent").slice(0, Math.max(0, 50 - own.length - term.length)), ...term];
    } else if (tr.char === "$") {
      if (!skills) {
        acHead = t("acNoDollar", lang, { agent: agentName });
        acItems = [];
        acEmpty = "";
        return;
      }
      acHead = t("acSkills", lang, { agent: agentName });
      acItems = rank(skills.map((s) => ({ name: s.name, label: "$" + s.name, description: s.description, insert: "$" + s.name })), tr.query);
    } else {
      acHead = t("acFiles", lang);
      const q = tr.query;
      const id = ++fileReq;
      clearTimeout(fileTimer);
      fileTimer = setTimeout(async () => {
        const hits = cwd ? await api.searchFiles(cwd, q).catch(() => []) : [];
        if (id !== fileReq || !trig) return;
        acFor = "@" + tr.start + ":" + q;
        acItems = hits.map((h) => ({ name: h.path, label: "@" + h.path + (h.dir ? "/" : ""), insert: "@" + h.path + (h.dir ? "/" : "") }));
      }, 120);
    }
  }

  function pickAc(i: number) {
    const it = acItems[i];
    if (!it || !trig) return;
    const caret = ta?.selectionStart ?? text.length;
    // The caret may have moved since the list was drawn: act only on the trigger under it now.
    const now = trigger(text, caret);
    if (!now || now.char !== trig.char || now.start !== trig.start) { closeAc(); return; }
    if (now.char === "@" && "@" + now.start + ":" + now.query !== acFor) { closeAc(); return; }
    if (it.cmd && it.cmd.tier !== "agent") {
      // As if typed alone and sent: the command runs, the rest of the draft stays.
      text = text.slice(0, now.start) + text.slice(caret);
      closeAc();
      closeUnknown();
      oncommand(it.cmd);
      return;
    }
    const r = acceptAt(text, caret, now.char, it.insert);
    closeAc();
    if (!r) return;
    const s = syncTokens(r.text, atts);
    text = s.text;
    atts = s.atts;
    caretTo(r.caret);
  }

  /** The chip's model name may shrink; its level (after the last " · ") always stays visible. */
  const chipParts = $derived.by(() => {
    const s = chip || agentName;
    const i = s.lastIndexOf(" · ");
    return i < 0 ? { nm: s, lv: "" } : { nm: s.slice(0, i), lv: s.slice(i + 3) };
  });

  // The open list follows the agent's commands and skills as they arrive.
  $effect(() => {
    commands;
    skills;
    untrack(() => {
      if (trig && trig.char !== "@") updateAc(); // an @ search is not about them
    });
  });
  /** The trigger the agent's lists were last asked for (asked once per opened list). */
  let neededFor = "";

  let text = $state("");
  let atts = $state<Att[]>([]);
  let ta: HTMLTextAreaElement;

  // Grow from 2 to 5 lines as the text gets longer, then scroll inside the box.
  function fit() {
    if (!ta) return;
    const cs = getComputedStyle(ta);
    ta.style.height = "auto";
    const { height, scroll } = composerHeight(ta.scrollHeight, parseFloat(cs.lineHeight), parseFloat(cs.paddingTop) + parseFloat(cs.paddingBottom), text === "");
    ta.style.height = height + "px";
    ta.style.overflowY = scroll ? "auto" : "hidden";
  }
  $effect(() => { text; fit(); });
  // Measured while the window was hidden (no width yet) the height can be wrong: re-fit on resize.
  $effect(() => {
    if (!ta) return;
    const ro = new ResizeObserver(() => fit());
    ro.observe(ta.parentElement ?? ta);
    return () => ro.disconnect();
  });

  export function selection(): [number, number] { return [ta?.selectionStart ?? 0, ta?.selectionEnd ?? 0]; }
  export function restoreSelection([a, b]: [number, number]) {
    ta?.setSelectionRange(Math.min(a, text.length), Math.min(b, text.length));
  }
  $effect(() => {
    void text; void atts; void saving;
    untrack(onDraftChange);
  });

  export function focus() { ta?.focus(); }
  /** Put a draft back (a rejected send, or a new chat that keeps what was typed). */
  /** `other`: the draft of another chat (`places`: the images still being read into it). */
  export function setDraft(v: string, images: Att[] = [], other = false, places: [number, number][] = []) {
    if (other) {
      held.clear();
      // Only reads whose own place is still in the text are waited for.
      for (const [id, n] of places) if (hasPlace(v, id)) held.set(id, n);
      saving = held.size;
    }
    closeUnknown();
    hist = IDLE; // another chat's draft: its own history
    text = v;
    atts = images;
    ta?.focus();
  }
  /** Take the keyboard (a list above the composer is going away). */
  export function focusEditor() {
    ta?.focus({ preventScroll: true });
  }
  export function draft(): { text: string; atts: Att[]; held?: [number, number][] } {
    // While a recalled message is shown, the chat's draft is still the one the user was typing.
    const t = browsing() ? hist.draft : text;
    return held.size ? { text: t, atts, held: [...held.entries()] } : { text: t, atts };
  }

  async function caretTo(pos: number) {
    await tick();
    ta?.setSelectionRange(pos, pos);
    ta?.focus();
  }

  function readDataUrl(f: File): Promise<string> {
    return new Promise((res, rej) => {
      const r = new FileReader();
      r.onload = () => res(String(r.result));
      r.onerror = () => rej(r.error);
      r.readAsDataURL(f);
    });
  }

  // An image being read (a paste or a drop) holds a place in the text from the moment of the
  // gesture, and its share of the 10 images. Sending waits until every place is filled.
  let nextPlace = 1;
  const held = new Map<number, number>(); // place id -> images it may take
  let saving = $state(0);

  /** Keep a place at the caret for up to `want` images; null when the draft is full. */
  function hold(want: number, drop = false): { id: number; n: number } | null {
    let used = atts.length;
    for (const n of held.values()) used += n;
    const n = Math.max(0, Math.min(want, MAX_IMAGES - used));
    // A drop may hold only folders and files: it keeps its place even with no room for images.
    if (n <= 0 && !drop) { onerror("tooManyImages"); return null; }
    const id = nextPlace++;
    held.set(id, n);
    saving = held.size;
    const r = reserve(text, ta?.selectionStart ?? text.length, id);
    text = r.text;
    caretTo(r.caret);
    return { id, n };
  }

  /** Put what was read in its place (not if the user deleted the place), keeping the caret. */
  function place(id: number, files: api.DroppedFile[], mentions: string[] = []) {
    held.delete(id);
    saving = held.size;
    const bad = files.find((f) => f.error || !f.path || !f.url);
    if (bad) onerror(bad.error === "too_large" ? "imageTooLarge" : "imageUnsupported");
    const ok = files.filter((f) => !f.error && f.path && f.url).map((f) => ({ id: crypto.randomUUID(), path: f.path!, url: f.url! }));
    const caret = ta?.selectionStart ?? text.length;
    const r = fill(text, atts, id, ok, mentions);
    if (!r) {
      // Its place is in another chat's draft now (filled, or removed when nothing was read).
      onorphan(id, ok, mentions);
      return;
    }
    text = r.text;
    atts = r.atts;
    // The mentions went into the place itself, so the caret that was after it ends after them.
    if (document.activeElement === ta) caretTo(caret > r.at ? Math.max(r.end, caret + r.delta) : caret);
  }
  const failed: api.DroppedFile = { path: null, url: null, error: "unsupported" };

  /** Files dropped on the window, announced by Rust before anything is copied. */
  export function dropStarted(dropId: number, count: number) {
    // Paths are written relative to this chat's folder, whatever chat is shown when the result comes.
    const base = cwd;
    const h = hold(count, true)!;
    api.importDrop(dropId, h.n).then((r) => {
      const refs = r.files.flatMap((f) => (f.reference ? [mentionFor(f.reference.path, base, f.reference.dir)] : []));
      place(h.id, r.files.filter((f) => !f.reference), refs);
      if (r.overflow > 0) onerror("tooManyImages");
    }, () => place(h.id, [failed]));
  }

  function addFiles(files: File[]) {
    for (const f of files) {
      const bad = checkImage(f.type, f.size);
      if (bad) { onerror(bad === "too_large" ? "imageTooLarge" : "imageUnsupported"); continue; }
      const h = hold(1);
      if (!h) return;
      readDataUrl(f)
        .then(async (url): Promise<api.DroppedFile> => ({ path: await api.saveAttachment(url.slice(url.indexOf(",") + 1), f.type), url, error: null }))
        .catch(() => failed)
        .then((r) => place(h.id, [r]));
    }
  }

  /** Images the page receives are used directly; WebKitGTK usually hands none over, so when the
   *  clipboard holds no text Rust reads the image from the system clipboard. */
  function paste(e: ClipboardEvent) {
    const dt = e.clipboardData;
    const fromItems = [...(dt?.items ?? [])].filter((i) => i.kind === "file" && i.type.startsWith("image/")).map((i) => i.getAsFile()).filter((f): f is File => !!f);
    const files = [...(dt?.files ?? [])].filter((f) => f.type.startsWith("image/"));
    const images = files.length ? files : fromItems;
    if (images.length) { e.preventDefault(); addFiles(images); return; }
    if (dt && dt.getData("text/plain")) return; // ordinary text paste
    e.preventDefault();
    const h = hold(1);
    if (!h) return;
    api.pasteImage().then((r) => place(h.id, r ? [r] : []), () => place(h.id, [failed]));
  }
  function drop(e: DragEvent) {
    const files = [...(e.dataTransfer?.files ?? [])];
    if (files.length) { e.preventDefault(); addFiles(files); }
  }

  /** Typing may delete or duplicate a token: re-derive the images and keep the caret in place. */
  /** Where Up/Down are in the earlier messages (typing leaves them: the text is the user's now). */
  let hist: Browse = IDLE;
  /** The text in the editor is a recalled message the user has not changed. */
  const browsing = () => hist.at >= 0 && text === hist.shown;
  function recall(dir: "up" | "down"): boolean {
    // Never with images, or while an image is still being read into the draft.
    if (atts.length || saving > 0 || hasPlaces(text)) return false;
    // Edited since it was recalled (typing, a drop): the text is the user's own now.
    if (hist.at >= 0 && text !== hist.shown) hist = IDLE;
    const r = browse(hist, dir, sent, text);
    if (!r) return false;
    hist = r.state;
    text = r.text;
    caretTo(dir === "up" ? 0 : r.text.length);
    return true;
  }
  function input() {
    if (hist.at >= 0 && text !== hist.shown) hist = IDLE;
    closeUnknown();
    queueMicrotask(updateAc);
    if (atts.length === 0) return;
    const caret = ta?.selectionStart ?? text.length;
    const r = syncTokens(text, atts);
    if (r.text === text && r.atts.length === atts.length) return;
    const pos = syncTokens(text.slice(0, caret), atts).text.length;
    text = r.text;
    atts = r.atts;
    caretTo(pos);
  }

  function remove(id: string) {
    const r = removeImage(text, atts, id);
    text = r.text;
    atts = r.atts;
    ta?.focus();
  }

  function submit(now = false, asMessage = false) {
    // An image still being read (here or while this draft waited in another chat) is never sent as a placeholder.
    if (saving > 0 || hasPlaces(text)) { onerror("imagesSaving"); return; }
    // A `/` command is classified once, here, before a send, a queue or a send into the answer.
    if (!asMessage) {
      const c = classify(wordsOf(text), slashCommands);
      if (c.kind === "command" && c.cmd.tier !== "agent") { runCommand(c.cmd); return; }
      if (c.kind === "unknown") { unknown = c.token; unknownNow = now; unknownFor = text; closeAc(); return; }
    }
    closeUnknown();
    if (running && now && !text.trim() && atts.length === 0) { onsendfirst(); return; }
    const r = submitDraft(text, atts, running ? (now ? onsendnow : onqueue) : onsend);
    if (r.text === "" && r.atts.length === 0) closeAc();
    text = r.text;
    atts = r.atts;
    // Sent: the history starts over (a refused send keeps the way back to the draft).
    if (r.text === "" && r.atts.length === 0) hist = IDLE;
  }
  /** Moving the caret with the keyboard re-reads the suggestion trigger. */
  function keyup(e: KeyboardEvent) {
    if (["ArrowLeft", "ArrowRight", "Home", "End"].includes(e.key)) updateAc();
  }
  function key(e: KeyboardEvent) {
    // Enter while an IME (e.g. Vietnamese Telex) is composing confirms the word, not the message.
    if (e.defaultPrevented || e.isComposing || e.keyCode === 229) return;
    if (unknown && e.key === "Escape") { e.preventDefault(); e.stopPropagation(); closeUnknown(); return; }
    if (trig) {
      if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); closeAc(); return; }
      if (acItems.length && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
        e.preventDefault();
        acSel = (acSel + (e.key === "ArrowDown" ? 1 : -1) + acItems.length) % acItems.length;
        return;
      }
      // Ctrl+Enter always sends (into the running answer): a suggestion is picked with Enter or Tab.
      if (acItems.length && (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey && !e.ctrlKey && !e.metaKey))) { e.preventDefault(); pickAc(acSel); return; }
    }
    if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); submit(e.ctrlKey || e.metaKey); return; }
    // The messages sent before, as the CLIs do: Up from an empty editor or the very start of the
    // text, Up/Down again while a recalled message is shown unchanged. Anywhere else (a wrapped
    // line, a multi-line draft) the arrows move the caret; a `/ $ @` trigger keeps them too.
    if ((e.key === "ArrowUp" || e.key === "ArrowDown") && !trig && !e.shiftKey && !e.altKey && !e.ctrlKey && !e.metaKey && ta) {
      const atStart = (ta.selectionStart ?? 0) === 0 && (ta.selectionEnd ?? 0) === 0;
      const may = browsing() || (e.key === "ArrowUp" && (text === "" || atStart));
      if (may && recall(e.key === "ArrowUp" ? "up" : "down")) e.preventDefault();
    }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="comp" class:dragging ondragover={(e) => e.preventDefault()} ondrop={drop}>
  {#if atts.length}
    <div class="atts has">
      {#each atts as a, i (a.id)}
        <div class="att" data-focus="keep">
          <button class="peek" type="button" aria-label={"[Image #" + (i + 1) + "]"} onclick={() => onimage(a.url, "[Image #" + (i + 1) + "]")}><img src={a.url} alt={"[Image #" + (i + 1) + "]"} /></button>
          <span class="no">#{i + 1}</span>
          <button class="rm" type="button" aria-label={t("removeImage", lang)} title={t("removeImage", lang)} onclick={() => remove(a.id)}><Icon name="x" /></button>
        </div>
      {/each}
    </div>
  {/if}
  {#if trig}
    <Suggest head={acHead} items={acItems} sel={acSel} empty={acEmpty} onpick={pickAc} />
  {/if}
  {#if unknown}
    <UnknownCommandBar onescape={() => closeUnknown()} token={unknown} {agentName} {lang} onsend={() => { ta?.focus(); if (text === unknownFor) submit(unknownNow, true); else closeUnknown(); }} onterminal={() => { const name = unknown!.slice(1); ta?.focus(); runCommand({ name, description: "", tier: "terminal" }); }} />
  {/if}
  <textarea onselect={onDraftChange} onselectionchange={onDraftChange} bind:this={ta} bind:value={text} rows="2" placeholder={t(running ? "runningPlaceholder" : "askPlaceholderImages", lang)} onkeydown={key} onkeyup={keyup} onpaste={paste} oninput={input} onclick={updateAc} onblur={() => setTimeout(closeAc, 120)}></textarea>
  <div class="crow">
    <div class="choices">
      <button class="chipbtn model-chip" type="button" title={(chip || agentName) + "\n" + t("chipTitle", lang)}
        disabled={chipLocked} onclick={(e) => { e.stopPropagation(); onchip(); }}>
        <span class="chiptext">
          <span class="nm">{chipParts.nm}</span>{#if chipParts.lv}<span class="lv"><span class="sep">{" · "}</span>{chipParts.lv}</span>{/if}
        </span>
        <svg class="chev" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg>
      </button>
      <div class="folder-slot">
        <button class="chipbtn folder-chip" type="button" aria-label={folderLabel}
          title={folderLabel + "\n" + t(folderLocked ? "folderLocked" : "chooseFolder", lang)} disabled={folderLocked} onclick={onfolder}>
          <svg class="fico" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2.2h7a2 2 0 0 1 2 2v7.8a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/></svg><span class="fname">{folderLabel}</span>
        </button>
      </div>
    </div>
    {#if rings}<div class="rings">{@render rings()}</div>{/if}
    {#if running}
      <button class="send" type="button" aria-label={t("stop", lang)} onclick={onstop}>
        <svg viewBox="0 0 24 24" fill="currentColor"><rect x="3.5" y="3.5" width="17" height="17" rx="3.6"/></svg>
      </button>
    {:else}
      <button class="send" type="button" aria-label={t("send", lang)} onclick={() => submit()}>
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 19V5M6 11l6-6 6 6"/></svg>
      </button>
    {/if}
  </div>
</div>
