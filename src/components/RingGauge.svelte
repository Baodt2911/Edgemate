<script lang="ts">
  import type { RingLevel } from "#lib/quota";

  /** A small ring with a label in the middle; the fill follows `pct` (null: empty grey ring). */
  let { pct, level, label, title, expanded = false, onclick }: {
    pct: number | null; level: RingLevel; label: string; title: string; expanded?: boolean; onclick: () => void;
  } = $props();
  const R = 10;
  const C = 2 * Math.PI * R;
  const dash = $derived(pct === null ? 0 : (Math.min(100, Math.max(0, pct)) / 100) * C);
</script>

<button type="button" class={"ring " + level} {title} aria-label={title} aria-expanded={expanded} {onclick}>
  <svg viewBox="0 0 24 24" aria-hidden="true">
    <circle class="track" cx="12" cy="12" r={R} />
    <circle class="fill" cx="12" cy="12" r={R} stroke-dasharray={`${dash} ${C}`} transform="rotate(-90 12 12)" />
  </svg>
  <span class="rl">{label}</span>
</button>
