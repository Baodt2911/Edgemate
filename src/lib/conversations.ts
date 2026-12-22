import type { AgentKind, ConvSummary } from "./api";
import { fill, type Att } from "./attachments";
import type { Lang } from "./i18n";

/** Newest first (like Rust: then id descending). */
export const byNewest = (a: ConvSummary, b: ConvSummary): number => b.updated_at - a.updated_at || (a.id < b.id ? 1 : -1);

/** Insert or replace an entry; newest first. */
export function upsertSummary(list: ConvSummary[], s: ConvSummary): ConvSummary[] {
  return [s, ...list.filter((x) => x.id !== s.id)].sort(byNewest);
}

/** The newest entry seen of each chat, by Rust's own count (`rev`): entries, list pages and deletes
 *  may arrive in another order than they were read. */
export function createEntries() {
  const seen = new Map<string, ConvSummary>();
  const gone = new Map<string, number>();
  return {
    /** What to show for an entry that arrived: itself, the newer one already seen, or null (read
     *  before its chat was deleted). */
    newest(s: ConvSummary): ConvSummary | null {
      const rev = s.rev ?? 0;
      if (rev < (gone.get(s.id) ?? 0)) return null;
      const k = seen.get(s.id);
      if (k && rev < (k.rev ?? 0)) return k;
      seen.set(s.id, s);
      return s;
    },
    deleted(id: string, rev?: number) {
      if (id === "*") seen.clear();
      seen.delete(id);
      if (rev !== undefined) gone.set(id, rev);
    },
  };
}

/** A typed name: one line, at most 60 characters (as Rust counts and cuts them). */
export const NAME_MAX = 60;
export const cutName = (text: string): string => [...text].slice(0, NAME_MAX).join("");

/** The newest title seen of each chat. An entry read before a rename may arrive after it (its
 *  time is the same, a rename does not move the chat): it must not bring the old name back. */
export function createTitles() {
  const seen = new Map<string, { title: string; title_rev?: number }>();
  return <T extends { id: string; title?: string; title_rev?: number }>(s: T): T => {
    const k = seen.get(s.id);
    if (k && (s.title_rev ?? 0) < (k.title_rev ?? 0)) return { ...s, title: k.title, title_rev: k.title_rev };
    seen.set(s.id, { title: s.title ?? "", title_rev: s.title_rev });
    return s;
  };
}

/** Drop one entry, or all of them with "*". */
export function removeSummary(list: ConvSummary[], id: string): ConvSummary[] {
  return id === "*" ? [] : list.filter((x) => x.id !== id);
}

export interface Draft {
  text: string;
  atts: Att[];
  /** An unsent new chat keeps its agent, folder and model with its draft. */
  ctx?: { agent: AgentKind; folder: string | null; choice: { model: string; effort: string | null } | null; /** The agent was picked by the start rule, not by the user: it may still change. */ auto?: boolean };
  /** Images still being read into this draft: place id -> images it may take. */
  held?: [number, number][];
}

/** What was typed in each conversation (kept while the app runs). */
export function createDrafts() {
  const m = new Map<string, Draft>();
  return {
    entries: (): [string, Draft][] => [...m.entries()],
    get: (id: string): Draft => m.get(id) ?? { text: "", atts: [] },
    set: (id: string, d: Draft) => {
      if (d.text === "" && d.atts.length === 0 && !d.ctx) m.delete(id);
      else m.set(id, d);
    },
  };
}

/** "5 min", "yesterday", "3 h"…: how long ago, short. */
export function relativeTime(ts: number, now: number, lang: Lang): string {
  const s = Math.max(0, (now - ts) / 1000);
  const vi = lang === "vi";
  if (s < 60) return vi ? "vừa xong" : "now";
  if (s < 3600) return vi ? `${Math.floor(s / 60)} phút` : `${Math.floor(s / 60)} min`;
  if (s < 86400) return vi ? `${Math.floor(s / 3600)} giờ` : `${Math.floor(s / 3600)} h`;
  if (s < 2 * 86400) return vi ? "hôm qua" : "yesterday";
  if (s < 30 * 86400) return vi ? `${Math.floor(s / 86400)} ngày` : `${Math.floor(s / 86400)} d`;
  return new Date(ts).toLocaleDateString(vi ? "vi-VN" : "en-US", { day: "numeric", month: "short" });
}

/** Images read after the user left their chat go into the draft that holds their place.
 *  Returns that chat's id, or null when no draft has the place (it was deleted: images dropped). */
export function placeInDrafts(drafts: ReturnType<typeof createDrafts>, placeId: number, atts: Att[], mentions: string[] = []): string | null {
  for (const [id, d] of drafts.entries()) {
    const r = fill(d.text, d.atts, placeId, atts, mentions);
    if (r) {
      // That read is over: the draft no longer waits for it.
      const held = d.held?.filter(([p]) => p !== placeId);
      drafts.set(id, { ...d, text: r.text, atts: r.atts, held: held?.length ? held : undefined });
      return id;
    }
  }
  return null;
}

export type DayKey = "today" | "yesterday" | "week" | "older";
/** Rows (already newest first) under calendar-day headings; empty groups are left out. */
export function groupByDay(list: ConvSummary[], now: number): { key: DayKey; items: ConvSummary[] }[] {
  const d = new Date(now);
  const today = new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime();
  const day = 86400_000;
  const keyOf = (ts: number): DayKey => ts >= today ? "today" : ts >= today - day ? "yesterday" : ts >= today - 6 * day ? "week" : "older";
  const groups: { key: DayKey; items: ConvSummary[] }[] = [];
  for (const s of list) {
    const key = keyOf(s.updated_at);
    const last = groups[groups.length - 1];
    if (last?.key === key) last.items.push(s);
    else groups.push({ key, items: [s] });
  }
  return groups;
}
