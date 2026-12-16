<script lang="ts">
  /** Small line icons drawn with the text colour (no emoji, no glyph fonts). 1em square. */
  let { name }: { name: "x" | "check" | "send" | "edit" | "play" | "trash" | "queue" | "file" | "term" | "search" | "tool" | "copy" } = $props();
</script>

<svg class="icon" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
  {#if name === "x"}<path d="M6.5 6.5l11 11M17.5 6.5l-11 11"/>
  {:else if name === "check"}<path d="M5 12.5l4.5 4.5L19 7.5"/>
  {:else if name === "send"}<path d="M12 19V5M6 11l6-6 6 6"/>
  {:else if name === "edit"}<path d="M4.5 19.5l1-4.2L15.8 5a1.9 1.9 0 0 1 2.7 0l.5.5a1.9 1.9 0 0 1 0 2.7L8.7 18.5z M13.5 7.3l3.2 3.2"/>
  {:else if name === "play"}<path d="M8 5.5v13l10-6.5z"/>
  {:else if name === "trash"}<path d="M5 7h14M10 7V5h4v2M7 7l1 12h8l1-12"/>
  {:else if name === "copy"}<path d="M9 9h10v11H9z M5 15V4h10"/>
  {:else if name === "file"}<path d="M7 3.5h6.5L18 8v12.5H7z M13.5 3.5V8H18"/>
  {:else if name === "term"}<path d="M5 7.5l4.5 4.5L5 16.5 M12 17h7"/>
  {:else if name === "search"}<path d="M10.5 17a6.5 6.5 0 1 0 0-13 6.5 6.5 0 0 0 0 13z M15.5 15.5L20 20"/>
  {:else if name === "tool"}<path d="M12 4.5l2 5.5 5.5 2-5.5 2-2 5.5-2-5.5-5.5-2 5.5-2z"/>
  {:else}<path d="M5 7h14M5 12h14M5 17h9"/>{/if}
</svg>
