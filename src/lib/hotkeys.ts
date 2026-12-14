/** Keyboard shortcuts as the global-shortcut plugin spells them ("Ctrl+Alt+A"). */
type KeyEventLike = { code: string; ctrlKey: boolean; altKey: boolean; metaKey: boolean; shiftKey: boolean };

const MODIFIER_CODES = /^(Control|Shift|Alt|Meta|OS|AltGraph|CapsLock|NumLock|ScrollLock|Fn)(Left|Right)?$/;
const MODS = ["Ctrl", "Alt", "Shift", "Super"] as const;
type Mod = (typeof MODS)[number];
const MOD_NAMES: Record<string, Mod> = {
  ctrl: "Ctrl", control: "Ctrl", alt: "Alt", option: "Alt", shift: "Shift", super: "Super", meta: "Super", cmd: "Super", command: "Super", win: "Super",
};

/** The key part of `e.code` (not `e.key`: Shift and Vietnamese input methods change what a key types). */
function keyName(code: string): string {
  const m = /^Key([A-Z])$/.exec(code) ?? /^Digit(\d)$/.exec(code);
  return m ? m[1] : code;
}

/** The shortcut an event spells, modifiers in the order Ctrl+Alt+Shift+Super; null while only a modifier is held. */
export function specFromEvent(e: KeyEventLike): string | null {
  if (!e.code || MODIFIER_CODES.test(e.code)) return null;
  const mods: Mod[] = [];
  if (e.ctrlKey) mods.push("Ctrl");
  if (e.altKey) mods.push("Alt");
  if (e.shiftKey) mods.push("Shift");
  if (e.metaKey) mods.push("Super");
  return [...mods, keyName(e.code)].join("+");
}

/** A spec taken apart: its modifiers and its key (null: it does not read as a shortcut). */
function parse(spec: string): { mods: Set<Mod>; key: string } | null {
  const parts = spec.split("+").map((p) => p.trim());
  const key = parts.pop();
  if (!key) return null;
  const mods = new Set<Mod>();
  for (const p of parts) {
    const m = MOD_NAMES[p.toLowerCase()];
    if (!m) return null;
    mods.add(m);
  }
  if (MOD_NAMES[key.toLowerCase()]) return null; // only modifiers
  return { mods, key: key.length === 1 ? key.toUpperCase() : key };
}

const isFunctionKey = (key: string) => {
  const m = /^F(\d{1,2})$/i.exec(key);
  return !!m && +m[1] >= 1 && +m[1] <= 24;
};

/** Mirror of the rule Rust enforces: outside F1–F24 a shortcut needs Ctrl, Alt or Super (Shift alone would swallow capitals). */
export function isValidSpec(spec: string): boolean {
  const p = parse(spec);
  if (!p) return false;
  return isFunctionKey(p.key) || p.mods.has("Ctrl") || p.mods.has("Alt") || p.mods.has("Super");
}

/** Whether the key event is this shortcut. */
export function matchesEvent(spec: string, e: KeyEventLike): boolean {
  const p = parse(spec);
  const got = specFromEvent(e);
  if (!p || !got) return false;
  const want = [...MODS.filter((m) => p.mods.has(m)), p.key].join("+");
  return want.toLowerCase() === got.toLowerCase();
}
