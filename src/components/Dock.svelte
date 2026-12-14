<script lang="ts">
  import { onMount } from "svelte";
  import Message from "./Message.svelte";
  import Composer from "./Composer.svelte";
  import { detectLanguage, t, type Lang } from "$lib/i18n";
  import * as api from "$lib/api";

  let lang = $state<Lang>(detectLanguage(navigator.language));
  let bg = $state<string | null>(null);
  let toast = $state<string | null>(null);
  let composer: Composer;
  let messages = $state<{ role: "user" | "assistant"; text: string }[]>([]);

  const agentName = "Antigravity";

  async function refreshGlass() { bg = await api.glassBackground().catch(() => null); }

  onMount(() => {
    const un: Promise<() => void>[] = [];
    api.getConfig().then((c) => { if (c.language !== "system") lang = c.language; }).catch(() => {});
    un.push(api.onDockShown(() => { refreshGlass(); composer?.focus(); }));
    un.push(api.onHotkeyError((m) => { toast = t("hotkeyError", lang, { message: m }); setTimeout(() => (toast = null), 6000); }));
    const esc = (e: KeyboardEvent) => { if (e.key === "Escape") api.hideDock().catch((err) => { toast = String(err); }); };
    window.addEventListener("keydown", esc);
    return () => { window.removeEventListener("keydown", esc); un.forEach((p) => p.then((f) => f())); };
  });

  function newChat() { messages = []; composer?.focus(); }
  function send(text: string) { messages = [...messages, { role: "user", text }]; }
</script>

<div class="dock" style={bg ? `background-image:url(${bg})` : ""}>
  <div class="head">
    <div class="ctitle">{messages[0]?.text.slice(0, 42) ?? t("newChat", lang)}</div>
    <button class="ib" type="button" title={t("newChat", lang)} aria-label={t("newChat", lang)} onclick={newChat}>
      <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"><path d="M12 5v14M5 12h14"/></svg>
    </button>
  </div>
  {#if toast}<div class="toast">{toast}</div>{/if}
  <div class="chat">
    {#if messages.length === 0}
      <div class="empty">{t("newChatWith", lang, { agent: agentName })}</div>
    {/if}
    {#each messages as m, i (i)}
      <Message role={m.role} text={m.text} {agentName} {lang} />
    {/each}
  </div>
  <Composer bind:this={composer} {lang} {agentName} folderLabel={t("folderDefault", lang)} onsend={send} onstop={() => {}} onfolder={() => {}} />
</div>
