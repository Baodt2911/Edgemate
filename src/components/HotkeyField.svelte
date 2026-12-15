<script lang="ts">
  import { onDestroy } from "svelte";
  import { t, type Lang, type MsgKey } from "$lib/i18n";
  import { isValidSpec, specFromEvent } from "$lib/hotkeys";

  /** One shortcut row: click, press the combination, it is saved. Esc cancels the recording only. */
  let { lang, label, value, defaultValue, onsave, onrecording, resetTick = 0, recording }: {
    lang: Lang; label: string; value: string; defaultValue: string;
    /** Saves the spec; the answer is an error code (`invalid`, `duplicate`, `taken`) or null. */
    onsave: (spec: string) => Promise<string | null>;
    onrecording: (on: boolean) => void;
    /** A change cancels a recording in progress (the dock was hidden). */
    resetTick?: number;
    /** Set by a parent that lets one field record at a time; without it the field keeps its own state. */
    recording?: boolean;
  } = $props();

  let local = $state(false);
  const rec = $derived(recording ?? local);
  let error = $state<string | null>(null);
  const ERRORS: Record<string, MsgKey> = { invalid: "hkInvalid", duplicate: "hkDuplicate", taken: "hkTaken" };

  function setRec(on: boolean) {
    if (rec === on) return;
    local = on;
    onrecording(on);
  }
  // Leaving the page (another tab, the panel closed) while recording must not leave the dock deaf to its shortcuts.
  onDestroy(() => { if (rec) onrecording(false); });
  async function save(spec: string) {
    const code = await onsave(spec);
    error = code ? t(ERRORS[code] ?? "err_send", lang) : null;
  }
  function start() {
    error = null;
    setRec(true);
  }
  let lastTick: number | null = null;
  $effect(() => {
    const tick = resetTick;
    if (lastTick !== null && tick !== lastTick) setRec(false);
    lastTick = tick;
  });
  // While recording every key belongs to the field (capture phase: before the dock's own listeners).
  $effect(() => {
    if (!rec) return;
    const key = (e: KeyboardEvent) => {
      if (e.isComposing || e.keyCode === 229 || e.defaultPrevented) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      if (e.key === "Escape") { setRec(false); return; }
      const spec = specFromEvent(e);
      if (!spec) return;
      setRec(false);
      if (!isValidSpec(spec)) { error = t("hkInvalid", lang); return; }
      save(spec);
    };
    window.addEventListener("keydown", key, true);
    return () => window.removeEventListener("keydown", key, true);
  });
</script>

<div class="srow hk">
  <span>{label}</span>
  <span class="hkctl">
    {#if value !== defaultValue}<button type="button" class="qa hkdefault" onclick={() => save(defaultValue)}>{t("hkDefault", lang)}</button>{/if}
    <button type="button" class="hkfield" data-focus="native" class:rec onclick={start}>{rec ? t("hkRecording", lang) : value}</button>
  </span>
  {#if error}<div class="hkerr" role="alert">{error}</div>{/if}
</div>
