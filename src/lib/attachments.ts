/** Images in the composer: each is referenced by an `[Image #n]` token in the text. Numbers follow
 *  the order of the tokens, so the image list is always re-derived from the text. */
export type Att = { id: string; path: string; url: string };

export const MAX_IMAGES = 10;
export const MAX_BYTES = 5 * 1024 * 1024;
export const IMAGE_TYPES = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/** An invisible marker inside the tokens Edgemate inserts, so "[Image #1]" typed by hand is only
 *  text and can never take an image. It is removed before sending (plainText). */
const MARK = "\u{200b}";
const TOKEN = new RegExp(String.raw`\[Image #(\d+)${MARK}\]`, "g");
export const token = (n: number) => `[Image #${n}${MARK}]`;

/** The text as the agent should get it: image tokens lose their marker; nothing else changes. */
export function plainText(text: string): string {
  return text.replace(TOKEN, (_m, k) => "[Image #" + k + "]");
}

/** A sent message split around its image tokens (only marked ones: a typed "[Image #1]" stays text). */
export function splitTokens(text: string, images: string[]): { text: string; img?: string }[] {
  const out: { text: string; img?: string }[] = [];
  let last = 0;
  for (const m of text.matchAll(TOKEN)) {
    out.push({ text: text.slice(last, m.index) });
    const label = "[Image #" + m[1] + "]";
    const url = images[Number(m[1]) - 1];
    out.push(url ? { text: label, img: url } : { text: label });
    last = m.index! + m[0].length;
  }
  out.push({ text: text.slice(last) });
  return out;
}

/** A place kept for images still being read (a paste or a drop), shown as "[Image …]". The id is
 *  written in invisible characters so each result finds its own place, whatever order they end. */
const ZERO = "\u{200c}";
const ONE = "\u{200d}";
const SLOT = new RegExp(String.raw`\[Image …${MARK}([${ZERO}${ONE}]+)\]`, "g");
export const stripPlaces = (text: string) => text.replace(SLOT, "");
const slot = (id: number) => "[Image …" + MARK + id.toString(2).replaceAll("0", ZERO).replaceAll("1", ONE) + "]";

/** Whether the text still holds a place an image is being read into. */
export function hasPlaces(text: string): boolean {
  return new RegExp(SLOT.source).test(text);
}

/** Whether the text still holds place `id` (an image is being read into exactly that place). */
export function hasPlace(text: string, id: number): boolean {
  return text.includes(slot(id));
}

/** Keep a place for images at the caret, at the moment of the paste or drop. */
export function reserve(text: string, caret: number, id: number): { text: string; caret: number } {
  const s = slot(id) + " ";
  return { text: text.slice(0, caret) + s + text.slice(caret), caret: caret + s.length };
}

/** Put the images of reservation "id" in its place (none: the place goes away). Null when the user
 *  deleted the place or the draft was replaced: the images are then not used. "at" is where the
 *  place was and "delta" how much the text grew, to keep the caret where it was. */
export function fill(text: string, atts: Att[], id: number, added: Att[], mentions: string[] = []): { text: string; atts: Att[]; at: number; delta: number; end: number } | null {
  const m = [...text.matchAll(SLOT)].find((x) => parseInt(x[1].replaceAll(ZERO, "0").replaceAll(ONE, "1"), 2) === id);
  if (!m) return null;
  const at = m.index!;
  let end = at + m[0].length;
  const take = added.slice(0, Math.max(0, MAX_IMAGES - atts.length));
  const pieces = [...take.map((_, i) => token(atts.length + i + 1)), ...mentions];
  if (!pieces.length && text[end] === " ") end++;
  // A mention is apart from the word before it; an image token sits right against it (as before).
  const lead = take.length === 0 && mentions.length > 0 && at > 0 && !/\s/.test(text[at - 1]) ? " " : "";
  const insert = lead + pieces.join(" ");
  const r = syncTokens(text.slice(0, at) + insert + text.slice(end), [...atts, ...take]);
  // Where the caret goes: after what replaced the slot and the space that follows it.
  const rest = text.slice(end);
  const before = syncTokens(text.slice(0, at) + insert, [...atts, ...take]).text.length;
  return { text: r.text, atts: r.atts, at, delta: r.text.length - text.length, end: before + (pieces.length && rest.startsWith(" ") ? 1 : 0) };
}

/** Tokens renumbered by `by` (to put the text after `by` other images). */
export function shiftTokens(text: string, by: number): string {
  return text.replace(TOKEN, (_m, k) => token(Number(k) + by));
}

/** Re-derive the images from the text: a token #k refers to atts[k-1]; images whose token is gone
 *  are dropped, a repeated token is removed, tokens are renumbered 1..n in text order. A token
 *  that refers to no image becomes plain text. */
export function syncTokens(text: string, atts: Att[]): { text: string; atts: Att[] } {
  const used = new Set<number>();
  const kept: Att[] = [];
  let out = "";
  let last = 0;
  for (const m of text.matchAll(TOKEN)) {
    const k = Number(m[1]);
    const a = atts[k - 1];
    out += text.slice(last, m.index);
    last = m.index! + m[0].length;
    if (!a) {
      out += "[Image #" + m[1] + "]"; // its image is gone: plain text from now on
      continue;
    }
    if (used.has(k)) continue;
    used.add(k);
    kept.push(a);
    out += token(kept.length);
  }
  return { text: out + text.slice(last), atts: kept };
}

/** Insert a new image's token at the caret (followed by a space). Ignored past MAX_IMAGES. */
export function insertImage(text: string, caret: number, atts: Att[], att: Att): { text: string; caret: number; atts: Att[] } {
  if (atts.length >= MAX_IMAGES) return { text, caret, atts };
  const before = text.slice(0, caret);
  const placeholder = token(atts.length + 1);
  const r = syncTokens(before + placeholder + " " + text.slice(caret), [...atts, att]);
  const prefix = syncTokens(before, atts);
  return { text: r.text, atts: r.atts, caret: prefix.text.length + token(prefix.atts.length + 1).length + 1 };
}

/** Remove an image (✕) together with its token. */
export function removeImage(text: string, atts: Att[], id: string): { text: string; atts: Att[] } {
  const k = atts.findIndex((a) => a.id === id) + 1;
  if (k === 0) return syncTokens(text, atts);
  const m = [...text.matchAll(TOKEN)].find((x) => Number(x[1]) === k);
  const stripped = m ? text.slice(0, m.index) + text.slice(m.index! + m[0].length) : text;
  return syncTokens(stripped, atts);
}

/** Paths to send, in token order (atts as returned by syncTokens). */
export function imagesInOrder(atts: Att[]): string[] {
  return atts.map((a) => a.path);
}

/** Why an image cannot be attached, or null. */
export function checkImage(type: string, size: number): "unsupported" | "too_large" | null {
  if (!IMAGE_TYPES.includes(type)) return "unsupported";
  if (size > MAX_BYTES) return "too_large";
  return null;
}
