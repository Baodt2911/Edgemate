<script lang="ts">
  import { t, type Lang } from "$lib/i18n";
  import type { AgentKind, Catalog, ProviderStatus, QuotaState } from "$lib/api";
  import { otherAgents } from "$lib/quota";

  /** "Dùng agent khác": a button with a small menu of the other agents and how each one stands. */
  let { lang, agent, quotas, providers, catalogs, now, running, onswitch }: {
    lang: Lang; agent: AgentKind; quotas: QuotaState[]; providers: ProviderStatus[]; catalogs: Record<AgentKind, Catalog | null>;
    now: number; running: boolean; onswitch: (a: AgentKind) => void;
  } = $props();

  let open = $state(false);
  let wrap: HTMLElement;
  const items = $derived(otherAgents(agent, quotas, providers, catalogs, lang, now));
  // The dock's Esc chain closes this menu through an event (it does not know who holds one).
  $effect(() => {
    const close = () => (open = false);
    window.addEventListener("edgemate:close-menus", close);
    return () => window.removeEventListener("edgemate:close-menus", close);
  });
  const away = (e: PointerEvent) => { if (open && wrap && !wrap.contains(e.target as Node)) open = false; };
</script>

<svelte:window onpointerdown={away} />
<span class="qsw" bind:this={wrap}>
  <button type="button" class="qswitch" disabled={running} title={running ? t("stopBeforeSwitch", lang) : ""} aria-expanded={open} onclick={() => (open = !open)}>{t("useOtherAgent", lang)}</button>
  {#if open && !running}
    <div class="qmenu" role="menu">
      {#each items as it (it.agent)}
        <button type="button" role="menuitem" disabled={it.disabled} onclick={() => { open = false; onswitch(it.agent); }}>{it.label}</button>
      {/each}
    </div>
  {/if}
</span>
