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
    // An event from another menu (its element is the detail) closes this one too; none of its own.
    const close = (e: Event) => { if ((e as CustomEvent).detail !== wrap) open = false; };
    window.addEventListener("edgemate:close-menus", close);
    return () => window.removeEventListener("edgemate:close-menus", close);
  });
  /** One popover at a time: opening this menu closes the others (the dock's and any other switch menu). */
  function toggle() {
    if (!open) window.dispatchEvent(new CustomEvent("edgemate:close-menus", { detail: wrap }));
    open = !open;
  }
  const away = (e: PointerEvent) => { if (open && wrap && !wrap.contains(e.target as Node)) open = false; };
</script>

<svelte:window onpointerdown={away} />
<span class="qsw" bind:this={wrap}>
  <button type="button" class="qswitch" disabled={running} title={running ? t("stopBeforeSwitch", lang) : ""} aria-expanded={open} onclick={toggle}>{t("useOtherAgent", lang)}</button>
  {#if open && !running}
    <div class="qmenu" role="menu">
      {#each items as it (it.agent)}
        <button type="button" role="menuitem" disabled={it.disabled} onclick={() => { open = false; onswitch(it.agent); }}>{it.label}</button>
      {/each}
    </div>
  {/if}
</span>
