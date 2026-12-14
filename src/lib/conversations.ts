import type { ConvSummary } from "./api";
import type { Att } from "./attachments";
import type { Lang } from "./i18n";

/** Insert or replace an entry; newest first. */
export function upsertSummary(list: ConvSummary[], s: ConvSummary): ConvSummary[] {
  return [s, ...list.filter((x) => x.id !== s.id)].sort((a, b) => b.updated_at - a.updated_at);
}

/** Drop one entry, or all of them with "*". */
export function removeSummary(list: ConvSummary[], id: string): ConvSummary[] {
  return id === "*" ? [] : list.filter((x) => x.id !== id);
}

export interface Draft { text: string; atts: Att[] }

/** What was typed in each conversation (kept while the app runs). */
export function createDrafts() {
  const m = new Map<string, Draft>();
  return {
    get: (id: string): Draft => m.get(id) ?? { text: "", atts: [] },
    set: (id: string, d: Draft) => {
      if (d.text === "" && d.atts.length === 0) m.delete(id);
      else m.set(id, d);
    },
  };
}

/** "5 phút", "hôm qua", "3 h"…: how long ago, short. */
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
