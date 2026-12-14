<script lang="ts">
  import { tick } from "svelte";
  import { t, type Lang, type MsgKey } from "$lib/i18n";
  import { composerHeight } from "$lib/composerSize";
  import { checkImage, insertImage, removeImage, syncTokens, MAX_IMAGES, type Att } from "$lib/attachments";
  import * as api from "$lib/api";

  let { lang, agentName, folderLabel, folderLocked = false, running = false, onsend, onstop, onfolder, onerror, onimage }: {
    lang: Lang; agentName: string; folderLabel: string; folderLocked?: boolean; running?: boolean;
    onsend: (text: string, atts: Att[]) => void; onstop: () => void; onfolder: () => void;
    onerror: (key: MsgKey) => void; onimage: (url: string, label: string) => void;
  } = $props();

  let text = $state("");
  let atts = $state<Att[]>([]);
  let ta: HTMLTextAreaElement;

  // Grow from 2 to 5 lines as the text gets longer, then scroll inside the box.
  function fit() {
    if (!ta) return;
    const cs = getComputedStyle(ta);
    ta.style.height = "auto";
    const { height, scroll } = composerHeight(ta.scrollHeight, parseFloat(cs.lineHeight), parseFloat(cs.paddingTop) + parseFloat(cs.paddingBottom));
    ta.style.height = height + "px";
    ta.style.overflowY = scroll ? "auto" : "hidden";
  }
  $effect(() => { text; fit(); });

  export function focus() { ta?.focus(); }
  /** Put a draft back (a rejected send, or a new chat that keeps what was typed). */
  export function setDraft(v: string, images: Att[] = []) { text = v; atts = images; ta?.focus(); }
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

  async function addFiles(files: File[]) {
    for (const f of files) {
      if (atts.length >= MAX_IMAGES) { onerror("tooManyImages"); return; }
      const bad = checkImage(f.type, f.size);
      if (bad) { onerror(bad === "too_large" ? "imageTooLarge" : "imageUnsupported"); continue; }
      let url: string, path: string;
      try {
        url = await readDataUrl(f);
        path = await api.saveAttachment(url.slice(url.indexOf(",") + 1), f.type);
      } catch {
        onerror("imageUnsupported");
        continue;
      }
      const caret = ta?.selectionStart ?? text.length;
      const r = insertImage(text, caret, atts, { id: crypto.randomUUID(), path, url });
      text = r.text;
      atts = r.atts;
      await caretTo(r.caret);
    }
  }

  function paste(e: ClipboardEvent) {
    const files = [...(e.clipboardData?.files ?? [])].filter((f) => f.type.startsWith("image/"));
    if (files.length) { e.preventDefault(); addFiles(files); }
  }
  function drop(e: DragEvent) {
    const files = [...(e.dataTransfer?.files ?? [])];
    if (files.length) { e.preventDefault(); addFiles(files); }
  }

  /** Typing may delete or duplicate a token: re-derive the images and keep the caret in place. */
  function input() {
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
    const v = text.trim();
    if ((!v && atts.length === 0) || running) return;
    onsend(v, atts);
    text = "";
    atts = [];
  }
  function key(e: KeyboardEvent) {
    // Enter while an IME (e.g. Vietnamese Telex) is composing confirms the word, not the message.
    if (e.isComposing || e.keyCode === 229) return;
    if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); submit(); }
  }
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="comp" ondragover={(e) => e.preventDefault()} ondrop={drop}>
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
  <textarea bind:this={ta} bind:value={text} rows="2" placeholder={t("askPlaceholderImages", lang)} onkeydown={key} onpaste={paste} oninput={input}></textarea>
  <div class="crow">
    <button class="chipbtn" type="button" disabled>{agentName}</button>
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
