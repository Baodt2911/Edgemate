<script lang="ts">
  /** Small line icons drawn with the text colour (no emoji, no glyph fonts). 1em square. */
  let { name }: { name: "x" | "check" } = $props();
</script>

<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
  {#if name === "x"}<path d="M6.5 6.5l11 11M17.5 6.5l-11 11"/>{:else}<path d="M5 12.5l4.5 4.5L19 7.5"/>{/if}
</svg>
