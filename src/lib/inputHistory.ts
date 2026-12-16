/** Up/Down in the editor recall the messages sent before, as the agents' CLIs do. */

/** `at`: how far back the editor shows (-1 = the user's own draft); `draft`: that draft, kept;
 *  `list`: the messages as they were when browsing began (one sent meanwhile shifts nothing);
 *  `shown`: the text put in the editor (anything else there means the user edited it). */
export type Browse = { at: number; draft: string; list: string[]; shown: string };

export const IDLE: Browse = { at: -1, draft: "", list: [], shown: "" };

/** The messages to walk through, newest last, a message repeated in a row kept once. */
function entries(sent: string[]): string[] {
  return sent.filter((m, i) => m.trim() !== "" && m !== sent[i - 1]);
}

/** One step back ("up") or forward ("down"); null when there is nowhere to go. `current` is the
 *  editor's text now (the draft that comes back when leaving the history). */
export function browse(b: Browse, dir: "up" | "down", sent: string[], current: string): { state: Browse; text: string } | null {
  const fresh = b.at === -1;
  const list = fresh ? entries(sent) : b.list;
  if (dir === "up") {
    const at = b.at + 1;
    if (at >= list.length) return null;
    const draft = fresh ? current : b.draft;
    const text = list[list.length - 1 - at];
    return { state: { at, draft, list, shown: text }, text };
  }
  if (fresh) return null;
  const at = Math.min(b.at, list.length) - 1;
  if (at < 0) return { state: IDLE, text: b.draft };
  const text = list[list.length - 1 - at];
  return { state: { at, draft: b.draft, list, shown: text }, text };
}
