import { syncTokens, type Att } from "./attachments";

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
