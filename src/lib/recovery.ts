import { removeImage, stripPlaces, syncTokens } from "./attachments";
import type { Draft } from "./conversations";

export interface StoredDraft {
  text: string;
  atts: { id: string; path: string }[];
  ctx?: Draft["ctx"];
  incomplete: boolean;
}

export interface Snapshot {
  active: string;
  saved: boolean;
  drafts: [string, StoredDraft][];
  unsent: string[];
  selection: [number, number];
  pending: boolean;
}
export interface Lease { epoch: number; snapshot: Snapshot | null }

export function packDraft(d: Draft): StoredDraft {
  const text = stripPlaces(d.text);
  return { text, atts: d.atts.map(({ id, path }) => ({ id, path })), ctx: d.ctx, incomplete: text !== d.text };
}

export async function restoreDraft(d: StoredDraft, read: (path: string) => Promise<string>) {
  const loaded = await Promise.all(d.atts.map(async a => ({ ...a, url: await read(a.path).catch(() => "") })));
  let result = syncTokens(d.text, loaded);
  let incomplete = d.incomplete;
  for (const a of loaded.reverse()) {
    if (!a.url) {
      incomplete = true;
      result = removeImage(result.text, result.atts, a.id);
    }
  }
  return { draft: { ...result, ctx: d.ctx }, incomplete };
}
