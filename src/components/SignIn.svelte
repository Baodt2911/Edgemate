<script lang="ts">
  import { t, type Lang } from "$lib/i18n";
  import { agentMeta } from "$lib/agents";
  import type { AgentKind, ProviderStatus } from "$lib/api";

  /** The sign-in prompt for one agent: a button, then "waiting", then (if nothing could be opened) the command. */
  let { lang, agent, status, tried = false, onlogin, oncancel, oncopy }: {
    lang: Lang; agent: AgentKind; status?: ProviderStatus;
    /** The user pressed Sign in for this agent (so a later "signed in" is news to them). */
    tried?: boolean; onlogin: (a: AgentKind) => void; oncancel: (a: AgentKind) => void;
    /** Copies the sign-in command shown when nothing could be opened (the page decides how). */
    oncopy?: (text: string) => void;
  } = $props();
  const meta = $derived(agentMeta(agent));
</script>

<div class="signin">
  {#if status?.login === "waiting"}
    <span>{t("waitingLogin", lang)}</span>
    <button type="button" class="qa" onclick={() => oncancel(agent)}>{t("cancel", lang)}</button>
  {:else if status?.login === "manual_required"}
    <div>{t("loginManual", lang)}</div>
    {#if oncopy}
      <button type="button" class="hintcmd" title={t("copy", lang)} onclick={() => oncopy(meta.login)}><code>{meta.login}</code></button>
    {:else}
      <code>{meta.login}</code>
    {/if}
  {:else if tried && status?.auth_status === "signed_in"}
    <span>{t("signedInRetry", lang)}</span>
  {:else}
    {#if status?.login === "failed"}<div>{t("loginFailed", lang)}</div>{/if}
    <button type="button" class="qa pri" onclick={() => onlogin(agent)}>{t("signIn", lang)}</button>
  {/if}
</div>
