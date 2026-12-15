/** `/ $ @` suggestions in the composer. */
export type TriggerChar = "/" | "$" | "@";
export type Trigger = { char: TriggerChar; query: string; start: number };
export type Item = { name: string; description?: string };

/** Edgemate's own `/` commands (run locally, never sent). */
export const edgemateCommands = ["new", "model", "clear", "resume"] as const;
export type LocalCommand = (typeof edgemateCommands)[number];

/** The trigger being typed at the caret: the char starts the text or follows whitespace, and
 *  nothing but non-space characters lie between it and the caret. */
export function trigger(text: string, caret: number): Trigger | null {
  let s = caret;
  while (s > 0 && !/\s/.test(text[s - 1])) s--;
  const word = text.slice(s, caret);
  const c = word[0];
  if (c !== "/" && c !== "$" && c !== "@") return null;
  return { char: c, query: word.slice(1), start: s };
}

function subsequence(hay: string, q: string): boolean {
  let i = 0;
  for (const ch of hay) if (ch === q[i]) i++;
  return i === q.length;
}

/** Items matching the query: prefix first, then substring, then in-order letters; max 50. */
export function rank<T extends Item>(items: T[], query: string): T[] {
  const q = query.toLowerCase();
  const scored: [number, T][] = [];
  for (const it of items) {
    const n = it.name.toLowerCase();
    const score = !q || n.startsWith(q) ? 0 : n.includes(q) ? 1 : subsequence(n, q) ? 2 : -1;
    if (score >= 0) scored.push([score, it]);
  }
  scored.sort((a, b) => a[0] - b[0] || a[1].name.length - b[1].name.length || a[1].name.localeCompare(b[1].name));
  return scored.slice(0, 50).map(([, it]) => it);
}

/** Replace the trigger and its query with `insert` followed by a space. */
export function accept(text: string, caret: number, t: Trigger, insert: string): { text: string; caret: number } {
  const out = text.slice(0, t.start) + insert + " " + text.slice(caret);
  return { text: out, caret: t.start + insert.length + 1 };
}

/** Accept a suggestion only if the same trigger is still under the caret (the caret may have moved
 *  since the list was shown); null when it is not. */
export function acceptAt(text: string, caret: number, char: TriggerChar, insert: string): { text: string; caret: number } | null {
  const t = trigger(text, caret);
  if (!t || t.char !== char) return null;
  return accept(text, caret, t, insert);
}

/** Codex skills named as `$name` (at the start or after whitespace), each once, in text order. */
export function skillRefs(text: string, skills: { name: string; path: string }[]): { name: string; path: string }[] {
  const out: { name: string; path: string }[] = [];
  for (const m of text.matchAll(/(^|\s)\$([^\s$]+)/g)) {
    const s = skills.find((k) => k.name === m[2]);
    if (s && !out.some((o) => o.name === s.name)) out.push({ name: s.name, path: s.path });
  }
  return out;
}
