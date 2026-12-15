<script lang="ts">
  import { onMount } from "svelte";
  import * as api from "$lib/api";
  import { widthFromDrag, DEFAULT_DOCK_WIDTH, type WidthBounds } from "$lib/dockWidth";
  import type { Lang } from "$lib/i18n";

  /** A 10 px strip on the dock's left edge: drag it to change the width (preview while dragging, commit on release). */
  let { lang, bounds, nativeDrag = null, width, onpreview, oncommit }: {
    nativeDrag?: [number, number] | null; lang: Lang; bounds: WidthBounds; width: number; onpreview: (w: number) => void; oncommit: (w: number) => void;
  } = $props();

  /** Moves under this many px are a click, not a drag. */
  const SLOP = 3;
  let down: { x: number; w: number } | null = null;
  let dragging = $state(false);
  let cur = $state(0);
  let labelY = $state(0);

  function start(e: PointerEvent) {
    if (e.button > 0) return;
    down = { x: e.screenX, w: (e.currentTarget as HTMLElement).parentElement?.offsetWidth || width };
    (e.currentTarget as HTMLElement).setPointerCapture?.(e.pointerId);
    e.preventDefault();
  }
  function move(e: PointerEvent) {
    if (!down) return;
    if (!dragging && Math.abs(e.screenX - down.x) < SLOP) return;
    dragging = true;
    labelY = e.clientY;
    const next = widthFromDrag(down.w, down.x, e.screenX, bounds);
    if (cur === next) return;
    cur = next;
    onpreview(cur);
  }
  /** Release, cancel, lost capture and hiding the dock all end a drag the same way (once). */
  function release(e: PointerEvent) {
    if (!down) return;
    if (dragging || Math.abs(e.screenX - down.x) >= SLOP) {
      dragging = true;
      cur = widthFromDrag(down.w, down.x, e.screenX, bounds);
    }
    end();
  }
  function end() {
    const was = dragging;
    down = null;
    dragging = false;
    if (was) oncommit(cur);
    cur = 0;
  }
  onMount(() => {
    const un = api.onDockHidden(end);
    return () => { un.then((f) => f()); };
  });
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div class="rhandle" class:active={dragging || nativeDrag !== null} onpointerdown={start} onpointermove={move} onpointerup={release} onpointercancel={end} onlostpointercapture={end} ondblclick={() => oncommit(Math.min(bounds.max_width, Math.max(bounds.min_width, DEFAULT_DOCK_WIDTH)))}></div>
{#if dragging || nativeDrag}
  <div class="rlabel" style="top:clamp(8px, {(nativeDrag?.[1] ?? labelY) - 12}px, 100% - 34px)">{nativeDrag?.[0] ?? cur} px</div>
{/if}
