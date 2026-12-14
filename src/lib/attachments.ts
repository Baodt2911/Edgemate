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

/** The reverse of plainText for a draft handed back: plain tokens #1..#count become image tokens. */
export function markTokens(text: string, count: number): string {
  return text.replace(/\[Image #(\d+)\]/g, (m, k) => (Number(k) >= 1 && Number(k) <= count ? token(Number(k)) : m));
}

/** The text as the agent should get it: plain [Image #n] tokens. */
export function plainText(text: string): string {
  return text.replaceAll(MARK, "");
}

/** Re-derive the images from the text: a token #k refers to atts[k-1]; images whose token is gone
 *  are dropped, a repeated token is removed, tokens are renumbered 1..n in text order. A token
 *  that refers to no image stays as plain text. */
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
      out += m[0];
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
