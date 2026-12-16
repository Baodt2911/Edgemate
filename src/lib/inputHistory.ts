/** Up/Down in the editor recall the messages sent before, as the agents' CLIs do. */

/** `at`: how far back the editor shows (-1 = the user's own draft); `draft`: that draft, kept. */
export type Browse = { at: number; draft: string };

/** The messages to walk through, newest last, a message repeated in a row kept once. */
function entries(sent: string[]): string[] {
  return sent.filter((m, i) => m.trim() !== "" && m !== sent[i - 1]);
}

/** One step back ("up") or forward ("down"); null when there is nowhere to go. `current` is the
 *  editor's text now (it is the draft that comes back when leaving the history). */
export function browse(b: Browse, dir: "up" | "down", sent: string[], current: string): { state: Browse; text: string } | null {
  const list = entries(sent);
  if (dir === "up") {
    const at = b.at + 1;
    if (at >= list.length) return null;
    const draft = b.at === -1 ? current : b.draft;
    return { state: { at, draft }, text: list[list.length - 1 - at] };
  }
  if (b.at === -1) return null;
  const at = b.at - 1;
  if (at === -1) return { state: { at: -1, draft: "" }, text: b.draft };
  return { state: { at, draft: b.draft }, text: list[list.length - 1 - at] };
}
