import { MAX_IMAGES, shiftTokens, syncTokens, type Att } from "./attachments";

/** Send what the composer holds, with its image markers (the dock makes the plain text for the
 *  agent and keeps this one for the transcript and a retry). Tokens are re-synced first (a deleted
 *  token drops its image); the composer is cleared only if the send was accepted. */
export function submitDraft(text: string, atts: Att[], send: (text: string, atts: Att[]) => boolean): { text: string; atts: Att[] } {
  const s = syncTokens(text, atts);
  const v = s.text.trim();
  if (!v && s.atts.length === 0) return { text, atts };
  return send(v, s.atts) ? { text: "", atts: [] } : { text, atts };
}

/** A refused send comes back to the composer only if nothing was typed there since. */
export function handBack(current: { text: string; atts: Att[] }): boolean {
  return current.text.trim() === "" && current.atts.length === 0;
}

/** A refused send back in its chat's draft: first, then what was typed there since (nothing of
 *  either text is lost; each image keeps its own token). At most ten images: the refused send's
 *  come first; tokens of images past the limit become plain text (`dropped` says how many). */
export function mergeDraft(refused: { text: string; atts: Att[] }, current: { text: string; atts: Att[] }): { text: string; atts: Att[]; dropped: number } {
  if (handBack(current)) return { text: refused.text, atts: refused.atts, dropped: 0 };
  const all = [...refused.atts, ...current.atts];
  const r = syncTokens(refused.text + "\n\n" + shiftTokens(current.text, refused.atts.length), all.slice(0, MAX_IMAGES));
  return { ...r, dropped: Math.max(0, all.length - MAX_IMAGES) };
}
