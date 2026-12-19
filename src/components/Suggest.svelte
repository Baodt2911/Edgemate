<script lang="ts">
  export type SuggestItem = { name: string; label: string; description?: string; insert: string; mark?: string; cmd?: import("#lib/slashCommands").SlashCommand };
  let { head, items, sel, empty = "", onpick }: { head: string; items: SuggestItem[]; sel: number; empty?: string; onpick: (i: number) => void } = $props();
  let list: HTMLDivElement;
  $effect(() => {
    sel;
    list?.querySelector(".aci.sel")?.scrollIntoView({ block: "nearest" });
  });
</script>

<div class="ac glass open" role="listbox" bind:this={list}>
  <div class="ach">{head}</div>
  {#if items.length === 0 && empty}<div class="ach">{empty}</div>{/if}
  {#each items as it, i (it.insert + i)}
    <!-- svelte-ignore a11y_click_events_have_key_events -->
    <div class={"aci" + (i === sel ? " sel" : "")} role="option" tabindex="-1" aria-selected={i === sel} onmousedown={(e) => { e.preventDefault(); onpick(i); }}>
      <span class="k">{it.label}</span>{#if it.description}<span class="d">{it.description}</span>{/if}{#if it.mark}<span class="mk">{it.mark}</span>{/if}
    </div>
  {/each}
</div>
