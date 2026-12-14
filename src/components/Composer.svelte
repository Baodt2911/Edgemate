<script lang="ts">
  import { tick } from "svelte";
  import { t, type Lang, type MsgKey } from "$lib/i18n";
  import { composerHeight } from "$lib/composerSize";
  import { checkImage, insertImage, markTokens, removeImage, syncTokens, MAX_IMAGES, type Att } from "$lib/attachments";
  import * as api from "$lib/api";
  import { acceptAt, edgemateCommands, rank, trigger, type Trigger } from "$lib/autocomplete";
  import { createSerial, submitDraft } from "$lib/draft";
  import Suggest, { type SuggestItem } from "./Suggest.svelte";

  let { dragging = false, lang, agentName, chip = "", chipLocked = false, onchip = () => {}, folderLabel, folderLocked = false, running = false, commands = [], skills = null, cwd = "", onsend, onstop, onfolder, onerror, onimage, onlocal }: {
    dragging?: boolean; lang: Lang; agentName: string; chip?: string; chipLocked?: boolean; onchip?: () => void; folderLabel: string; folderLocked?: boolean; running?: boolean;
    /** The agent's `/` commands; `skills` is null for agents without `$` (all but Codex). */
    commands?: api.CommandInfo[]; skills?: api.SkillInfo[] | null; cwd?: string;
    /** Returns false when the dock refused the send (the draft is then kept). */
    onsend: (text: string, atts: Att[]) => boolean; onstop: () => void; onfolder: () => void;
    onerror: (key: MsgKey) => void; onimage: (url: string, label: string) => void; onlocal: (cmd: string) => void;
  } = $props();

  // ---- / $ @ suggestions
  let trig = $state<Trigger | null>(null);
  let acItems = $state<SuggestItem[]>([]);
  let acSel = $state(0);
  let acHead = $state("");
  let acEmpty = $state("");
  let fileReq = 0;
  let fileTimer: ReturnType<typeof setTimeout> | undefined;

  function closeAc() { trig = null; acItems = []; fileReq++; clearTimeout(fileTimer); }

  function updateAc() {
    fileReq++; // a pending @ search belongs to the previous trigger
    clearTimeout(fileTimer);
    const caret = ta?.selectionStart ?? text.length;
    const tr = trigger(text, caret);
    if (!tr) return closeAc();
    trig = tr;
    acSel = 0;
    acEmpty = t("acNone", lang);
    if (tr.char === "/") {
      const local = edgemateCommands.map((n) => ({ name: n, label: "/" + n, description: t(`cmd_${n}`, lang), insert: "/" + n, local: n }));
      const own = new Set<string>(edgemateCommands);
      const agent = commands.filter((c) => !own.has(c.name)).map((c) => ({ name: c.name, label: "/" + c.name, description: c.description, insert: "/" + c.name }));
      acHead = t("acCommands", lang, { agent: agentName });
      acItems = rank([...local, ...agent], tr.query);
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
    if (!now || now.char !== trig.char) { closeAc(); return; }
    if (it.local) {
      text = text.slice(0, now.start) + text.slice(caret);
      closeAc();
      onlocal(it.local);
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

  export function focus() { ta?.focus(); }
  /** Put a draft back (a rejected send, or a new chat that keeps what was typed). */
  export function setDraft(v: string, images: Att[] = []) { text = markTokens(v, images.length); atts = images; ta?.focus(); }
  export function draft(): { text: string; atts: Att[] } { return { text, atts }; }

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

  // Image saves run one at a time, in paste order; sending waits until they are done.
  const saves = createSerial();
  let saving = $state(0);

  async function addOne(f: File) {
    if (atts.length >= MAX_IMAGES) { onerror("tooManyImages"); return; }
    const bad = checkImage(f.type, f.size);
    if (bad) { onerror(bad === "too_large" ? "imageTooLarge" : "imageUnsupported"); return; }
    let url: string, path: string;
    try {
      url = await readDataUrl(f);
      path = await api.saveAttachment(url.slice(url.indexOf(",") + 1), f.type);
    } catch {
      onerror("imageUnsupported");
      return;
    }
    const caret = ta?.selectionStart ?? text.length;
    const r = insertImage(text, caret, atts, { id: crypto.randomUUID(), path, url });
    text = r.text;
    atts = r.atts;
    await caretTo(r.caret);
  }

  /** Images the OS dropped on the dock (saved by Rust already). */
  export function addDropped(files: api.DroppedFile[]) {
    for (const f of files) {
      saving++;
      saves(async () => {
        if (f.error || !f.path || !f.url) { onerror(f.error === "too_large" ? "imageTooLarge" : "imageUnsupported"); return; }
        if (atts.length >= MAX_IMAGES) { onerror("tooManyImages"); return; }
        const caret = ta?.selectionStart ?? text.length;
        const r = insertImage(text, caret, atts, { id: crypto.randomUUID(), path: f.path, url: f.url });
        text = r.text;
        atts = r.atts;
        await caretTo(r.caret);
      }).finally(() => saving--);
    }
  }

  function addFiles(files: File[]) {
    for (const f of files) {
      saving++;
      saves(() => addOne(f)).finally(() => saving--);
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
    api.pasteImage().then((r) => { if (r) addDropped([r]); }).catch(() => onerror("imageUnsupported"));
  }
  function drop(e: DragEvent) {
    const files = [...(e.dataTransfer?.files ?? [])];
    if (files.length) { e.preventDefault(); addFiles(files); }
  }

  /** Typing may delete or duplicate a token: re-derive the images and keep the caret in place. */
  function input() {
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

  function submit() {
    if (running) return;
    if (saving > 0) { onerror("imagesSaving"); return; }
    const r = submitDraft(text, atts, onsend);
    if (r.text === "" && r.atts.length === 0) closeAc();
    text = r.text;
    atts = r.atts;
  }
  /** Moving the caret with the keyboard re-reads the suggestion trigger. */
  function keyup(e: KeyboardEvent) {
    if (["ArrowLeft", "ArrowRight", "Home", "End"].includes(e.key)) updateAc();
  }
  function key(e: KeyboardEvent) {
    // Enter while an IME (e.g. Vietnamese Telex) is composing confirms the word, not the message.
    if (e.isComposing || e.keyCode === 229) return;
    if (trig) {
      if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); closeAc(); return; }
      if (acItems.length && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
        e.preventDefault();
        acSel = (acSel + (e.key === "ArrowDown" ? 1 : -1) + acItems.length) % acItems.length;
        return;
      }
      if (acItems.length && (e.key === "Tab" || (e.key === "Enter" && !e.shiftKey))) { e.preventDefault(); pickAc(acSel); return; }
    }
    if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); submit(); }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="comp" class:dragging ondragover={(e) => e.preventDefault()} ondrop={drop}>
  {#if atts.length}
    <div class="atts has">
      {#each atts as a, i (a.id)}
        <div class="att">
          <button class="peek" type="button" aria-label={"[Image #" + (i + 1) + "]"} onclick={() => onimage(a.url, "[Image #" + (i + 1) + "]")}><img src={a.url} alt={"[Image #" + (i + 1) + "]"} /></button>
          <span class="no">#{i + 1}</span>
          <button class="rm" type="button" aria-label={t("removeImage", lang)} title={t("removeImage", lang)} onclick={() => remove(a.id)}>✕</button>
        </div>
      {/each}
    </div>
  {/if}
  {#if trig}
    <Suggest head={acHead} items={acItems} sel={acSel} empty={acEmpty} onpick={pickAc} />
  {/if}
  <textarea bind:this={ta} bind:value={text} rows="2" placeholder={t("askPlaceholderImages", lang)} onkeydown={key} onkeyup={keyup} onpaste={paste} oninput={input} onclick={updateAc} onblur={() => setTimeout(closeAc, 120)}></textarea>
  <div class="crow">
    <button class="chipbtn" type="button" title={t("chipTitle", lang)} disabled={chipLocked} onclick={(e) => { e.stopPropagation(); onchip(); }}>{chip || agentName}<svg class="chev" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="m6 9 6 6 6-6"/></svg></button>
    <button class="chipbtn" type="button" title={folderLocked ? t("folderLocked", lang) : t("chooseFolder", lang)} disabled={folderLocked} onclick={onfolder}>📁 {folderLabel}</button>
    {#if running}
      <button class="send" type="button" aria-label={t("stop", lang)} onclick={onstop}>
        <svg viewBox="0 0 24 24" fill="currentColor"><rect x="7" y="7" width="10" height="10" rx="2"/></svg>
      </button>
    {:else}
      <button class="send" type="button" aria-label={t("send", lang)} onclick={submit}>
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 19V5M6 11l6-6 6 6"/></svg>
      </button>
    {/if}
  </div>
</div>
