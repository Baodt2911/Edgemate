<script lang="ts">
  import Icon from "./Icon.svelte";
  import { t, type Lang } from "#lib/i18n";
  import { rowVerb, toolRow } from "#lib/toolRow";
  import type { ToolKind } from "#lib/activity";
  /** A permission request waiting for the user, inside the running answer (never a dialog). */
  let { lang, agentName, kind, title, always, once = true, busy, folder = null, onanswer }: {
    lang: Lang; agentName: string; kind: ToolKind; title: string; always: boolean;
    /** The CLI can allow it this time only (an agent may offer only "always"). */
    once?: boolean;
    /** The answer is on its way: the buttons wait for the card to go. */
    busy: boolean; folder?: string | null;
    onanswer: (a: "once" | "always" | "deny") => void;
  } = $props();
  const r = $derived(toolRow({ kind, title }, folder));
  /** The whole request (a long command, every path), shown on press. */
  let open = $state(false);
  const icon = $derived(r.verb === "ran" ? "term" : r.verb === "edited" ? "edit" : r.verb === "read" ? "file" : r.verb === "searched" ? "search" : "tool");
</script>

<div class="ap-card" role="group" aria-label={t("apAsk", lang, { agent: agentName })}>
  <div class="ap-head">{t("apAsk", lang, { agent: agentName })}</div>
  <button type="button" class="ap-what" aria-expanded={open} title={r.full} onclick={() => (open = !open)}>
    <span class="ap-ico"><Icon name={icon} /></span>
    {#if rowVerb(r, lang)}<span class="ap-verb">{rowVerb(r, lang)}</span>{/if}
    <span class="ap-name" class:mono={r.verb === "ran"}>{r.name || title}</span>{#if r.dir}<span class="ap-dir">{r.dir}</span>{/if}
  </button>
  {#if open}<div class="ap-full">{title}</div>{/if}
  <div class="ap-acts">
    {#if once}<button type="button" class="qa ap-once" disabled={busy} onclick={() => onanswer("once")}>{t("apOnce", lang)}</button>{/if}
    {#if always}<button type="button" class="qa ap-always" disabled={busy} onclick={() => onanswer("always")}>{t("apAlways", lang)}</button>{/if}
    <button type="button" class="qa ap-deny" disabled={busy} onclick={() => onanswer("deny")}>{t("apDeny", lang)}</button>
  </div>
</div>
