import type { ContextState, ProviderStatus, QuotaState, QuotaWindow } from "./api";
import { t, type Lang } from "./i18n";

export type RingLevel = "none" | "ok" | "warn" | "bad";

/** Colour step of a ring: grey without a number, then calm, yellow from 70, red from 85. */
export function ringLevel(pct: number | null): RingLevel {
  if (pct === null) return "none";
  return pct >= 85 ? "bad" : pct >= 70 ? "warn" : "ok";
}

/** Percent of the context window in use (null: nothing known). */
export function contextPercent(s: ContextState | null): number | null {
  if (!s || s.window <= 0) return null;
  if (s.used <= 0) return 0;
  return Math.min(100, Math.floor((s.used / s.window) * 100));
}

export const contextLeft = (s: ContextState): number => Math.max(0, s.window - s.used);

/** The window the ring shows: the fullest one that still counts. */
export function bestWindow(q: QuotaState): QuotaWindow | null {
  let best: QuotaWindow | null = null;
  for (const w of q.windows) {
    if (w.expired) continue;
    if (!best || (w.used_percent ?? -1) > (best.used_percent ?? -1)) best = w;
  }
  return best;
}

/** Rust applies the reset time when it sends a state; the dock's clock applies it again as time
 *  passes (so a red ring does not outlive its window). Same rule as `QuotaState::effective`. */
export function settleQuota(q: QuotaState, nowSec: number): QuotaState {
  const windows = q.windows.map((w) => ({ ...w, expired: w.resets_at !== null && w.resets_at <= nowSec }));
  const live = windows.filter((w) => !w.expired);
  const exhausted = live.some((w) => w.status === "rejected") || (q.exhausted && (live.length > 0 || windows.length === 0));
  const warning = live.some((w) => w.status === "warning" || (w.used_percent ?? 0) >= 90);
  return { ...q, windows, exhausted, warning };
}

export function windowLabel(w: QuotaWindow, lang: Lang): string {
  const vi = lang === "vi";
  const base = (() => {
    switch (w.kind) {
      case "five_hour": return vi ? "5 giờ" : "5 hours";
      case "seven_day": return vi ? "Tuần" : "Weekly";
      case "seven_day_opus": return vi ? "Tuần (Opus)" : "Weekly (Opus)";
      case "seven_day_sonnet": return vi ? "Tuần (Sonnet)" : "Weekly (Sonnet)";
      default: {
        const m = w.window_mins;
        if (!m) return t("quotaOther", lang);
        if (m % 1440 === 0) { const d = m / 1440; return vi ? `${d} ngày` : `${d} ${d === 1 ? "day" : "days"}`; }
        const h = Math.max(1, Math.round(m / 60));
        return vi ? `${h} giờ` : `${h} ${h === 1 ? "hour" : "hours"}`;
      }
    }
  })();
  return w.bucket_name ? `${w.bucket_name} · ${base}` : base;
}

const WEEKDAY = {
  vi: ["chủ nhật", "thứ Hai", "thứ Ba", "thứ Tư", "thứ Năm", "thứ Sáu", "thứ Bảy"],
  en: ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"],
};
const two = (n: number) => String(n).padStart(2, "0");

/** "đặt lại sau 2 giờ 14 phút", or a clock time and weekday when more than a day away; "" when unknown. */
export function resetText(w: QuotaWindow, nowSec: number, lang: Lang): string {
  if (w.resets_at === null) return "";
  const diff = w.resets_at - nowSec;
  if (diff <= 0) return t("quotaExpired", lang);
  if (diff > 86400) {
    const d = new Date(w.resets_at * 1000);
    return t("quotaResetAt", lang, { t: `${two(d.getHours())}:${two(d.getMinutes())} ${WEEKDAY[lang][d.getDay()]}` });
  }
  const mins = Math.max(1, Math.ceil(diff / 60));
  const h = Math.floor(mins / 60);
  const m = mins % 60;
  const parts: string[] = [];
  if (lang === "vi") { if (h) parts.push(`${h} giờ`); if (m) parts.push(`${m} phút`); }
  else { if (h) parts.push(`${h} h`); if (m) parts.push(`${m} min`); }
  return t("quotaResetIn", lang, { t: parts.join(" ") });
}

/** One line about an agent for the quota popover. */
export function agentSummary(q: QuotaState, p: ProviderStatus | undefined, lang: Lang): string {
  if (q.agent === "agy") return t("quotaNoReport", lang);
  if (p?.auth_status === "not_found") return t("notInstalledShort", lang);
  if (p?.auth_status === "signed_out") return t("signedOutShort", lang);
  const best = bestWindow(q);
  if (best && best.used_percent !== null) return `${best.used_percent}% · ${windowLabel(best, lang)}`;
  if (best) return windowLabel(best, lang);
  if (q.windows.length > 0) return t("quotaAllExpired", lang);
  return t("quotaNoData", lang);
}

/** 1299 → "1.299" (vi) or "1,299" (en). */
export function fmtTokens(n: number, lang: Lang): string {
  return String(Math.round(n)).replace(/\B(?=(\d{3})+(?!\d))/g, lang === "vi" ? "." : ",");
}

/** "14:05" from unix milliseconds, local time. */
export function clock(ms: number): string {
  const d = new Date(ms);
  return `${two(d.getHours())}:${two(d.getMinutes())}`;
}
