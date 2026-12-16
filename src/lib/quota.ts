import type { AgentKind, Catalog, ContextState, ProviderStatus, QuotaState, QuotaWindow } from "./api";
import { agentMeta } from "./agents";
import { t, type Lang } from "./i18n";

const AGENT_ORDER: AgentKind[] = ["agy", "codex", "claude"];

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

const isGemini = (w: QuotaWindow) => /^gemini/i.test(w.id) || /^gemini/i.test(w.bucket_name ?? "");

/** The windows that colour the ring and decide warning/exhausted (Rust's `counted_windows`): agy
 *  reports a group per model family, and when a Gemini group is there only it counts, so a full
 *  group of models the user may never pick does not mark agy as out of quota. */
export function countedWindows(q: QuotaState): QuotaWindow[] {
  return q.agent === "agy" && q.windows.some(isGemini) ? q.windows.filter(isGemini) : q.windows;
}

/** The window the ring shows: the fullest one that still counts. */
export function bestWindow(q: QuotaState): QuotaWindow | null {
  let best: QuotaWindow | null = null;
  for (const w of countedWindows(q)) {
    if (w.expired) continue;
    if (!best || (w.used_percent ?? -1) > (best.used_percent ?? -1)) best = w;
  }
  return best;
}

/** The weekly window an agent's row in the popover shows (the same window for every agent); the
 *  fullest window when there is no weekly one. */
export function weeklyWindow(q: QuotaState): QuotaWindow | null {
  const weekly = countedWindows(q).filter((w) => !w.expired && (w.kind === "seven_day" || w.window_mins === 10080));
  const main = weekly.find((w) => w.kind === "seven_day") ?? weekly[0];
  return main ?? bestWindow(q);
}

/** `exhausted` and `warning` from the windows that still count (the rule of `QuotaState::effective`),
 *  given each window's `expired` flag. */
function recompute(q: QuotaState): QuotaState {
  const counted = countedWindows(q);
  const live = counted.filter((w) => !w.expired);
  const full = live.some((w) => w.status === "rejected" || (w.used_percent ?? 0) >= 100);
  const exhausted = full || (q.exhausted && !counted.some((w) => w.expired));
  const warning = live.some((w) => w.status === "warning" || (w.used_percent ?? 0) >= 90);
  return { ...q, exhausted, warning };
}

/** Rust applies the reset time when it sends a state; the dock's clock applies it again as time
 *  passes (so a red ring does not outlive its window). */
export function settleQuota(q: QuotaState, nowSec: number): QuotaState {
  return recompute({ ...q, windows: q.windows.map((w) => ({ ...w, expired: w.resets_at !== null && w.resets_at <= nowSec })) });
}

/** A group name as short as it can be read: "Gemini Models" → "Gemini", "Claude and GPT models" → "Claude & GPT". */
export function groupName(name: string): string {
  return name.replace(/\s+models?$/i, "").replace(/\s+and\s+/gi, " & ").trim() || name;
}

export interface WindowGroup { name: string | null; windows: QuotaWindow[] }

/** Windows by group (agy's model families, Codex's named limits) in the order the CLI gave the
 *  groups, each group shortest window first. Windows without a group form one unnamed group. */
export function windowGroups(q: QuotaState): WindowGroup[] {
  const groups: WindowGroup[] = [];
  for (const w of q.windows) {
    const name = w.bucket_name ? groupName(w.bucket_name) : null;
    const g = groups.find((x) => x.name === name);
    if (g) g.windows.push(w); else groups.push({ name, windows: [w] });
  }
  for (const g of groups) g.windows.sort((a, b) => (a.window_mins ?? Infinity) - (b.window_mins ?? Infinity));
  return groups;
}

/** `group`: false for a row under its group's heading. */
export function windowLabel(w: QuotaWindow, lang: Lang, group = true): string {
  const vi = lang === "vi";
  const base = (() => {
    switch (w.kind) {
      case "five_hour": return vi ? "5 giờ" : "5 hours";
      case "seven_day": return vi ? "Tuần" : "Weekly";
      case "seven_day_opus": return vi ? "Tuần (Opus)" : "Weekly (Opus)";
      case "seven_day_sonnet": return vi ? "Tuần (Sonnet)" : "Weekly (Sonnet)";
      case "overage": return t("quotaOverage", lang);
      default: {
        const m = w.window_mins;
        if (!m) return t("quotaOther", lang);
        if (m % 1440 === 0) { const d = m / 1440; return vi ? `${d} ngày` : `${d} ${d === 1 ? "day" : "days"}`; }
        if (m < 60) return vi ? `${m} phút` : `${m} min`;
        const h = Math.max(1, Math.round(m / 60));
        return vi ? `${h} giờ` : `${h} ${h === 1 ? "hour" : "hours"}`;
      }
    }
  })();
  return group && w.bucket_name ? `${groupName(w.bucket_name)} · ${base}` : base;
}

const WEEKDAY = {
  vi: ["chủ nhật", "thứ Hai", "thứ Ba", "thứ Tư", "thứ Năm", "thứ Sáu", "thứ Bảy"],
  en: ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"],
};
const two = (n: number) => String(n).padStart(2, "0");

/** "resets in 2 hours 14 min", or a clock time and weekday when more than a day away; "" when unknown. */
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

const PLANS: Record<string, string> = { api_key: "API key", bedrock: "Bedrock", gcp: "GCP" };

/** A plan code (`team`, `api_key`, ...) or a tier name as the dock shows it. */
export const planLabel = (p: string): string => PLANS[p] ?? p.charAt(0).toUpperCase() + p.slice(1);

/** The state of a window that has no percentage (Claude may omit it): only its status is known. */
export function statusText(w: QuotaWindow, lang: Lang): string {
  return t(w.status === "rejected" ? "quotaStatusRejected" : w.status === "warning" ? "quotaStatusWarning" : "quotaStatusOk", lang);
}

/** One line about an agent for the quota popover. */
export function agentSummary(q: QuotaState, p: ProviderStatus | undefined, lang: Lang): string {
  if (p?.auth_status === "not_found") return t("notInstalledShort", lang);
  if (p?.auth_status === "signed_out") return t("signedOutShort", lang);
  const best = bestWindow(q);
  if (best && best.used_percent !== null) return `${best.used_percent}% · ${windowLabel(best, lang)}`;
  if (best) return windowLabel(best, lang);
  if (q.windows.length > 0) return t("quotaAllExpired", lang);
  return t(q.source === "unsupported" ? "quotaNoReport" : "quotaNoData", lang);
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

export type BannerLevel = "warning" | "exhausted";
export interface BannerState { level: BannerLevel; window: QuotaWindow | null }

/** The warning band: shown when the quota is gone, or Claude/Codex warn, or a window is at 90% or more.
 *  Expired windows count for nothing; with `nowSec` the reset time is applied first. */
export function bannerState(q: QuotaState, show: boolean, nowSec?: number): BannerState | null {
  if (!show) return null;
  const s = nowSec === undefined ? recompute(q) : settleQuota(q, nowSec);
  const live = countedWindows(s).filter((w) => !w.expired);
  const fullest = (ws: QuotaWindow[]) => ws.reduce<QuotaWindow | null>((a, w) => (!a || (w.used_percent ?? -1) > (a.used_percent ?? -1) ? w : a), null);
  if (s.exhausted) return { level: "exhausted", window: live.find((w) => w.status === "rejected") ?? fullest(live) };
  if (s.warning) return { level: "warning", window: fullest(live.filter((w) => w.status === "warning" || (w.used_percent ?? 0) >= 90)) };
  return null;
}

/** What a dismissed band is remembered by: it comes back for a worse level, another agent or a new period. */
export function dismissKey(agent: AgentKind, level: BannerLevel, w: QuotaWindow | null): string {
  return `${agent}|${level}|${w?.id ?? ""}|${w?.resets_at ?? ""}`;
}

/** Whether an agent needs signing in. The status read straight from the CLI wins over the catalog, which
 *  keeps saying `signed_out` until its next probe finishes after a sign-in. */
export function isSignedOut(p: ProviderStatus | undefined, catalogStatus: Catalog["status"] | undefined): boolean {
  if (p?.auth_status === "signed_in") return false;
  return p?.auth_status === "signed_out" || catalogStatus === "signed_out";
}

export interface OtherAgent { agent: AgentKind; label: string; disabled: boolean }

/** The agents a chat can move to when this one is out of quota, with their state in one line. */
export function otherAgents(current: AgentKind, quotas: QuotaState[], providers: ProviderStatus[], catalogs: Record<AgentKind, Catalog | null>, lang: Lang, nowSec = Math.floor(Date.now() / 1000)): OtherAgent[] {
  return AGENT_ORDER.filter((k) => k !== current).map((k) => {
    const q = settleQuota(quotas.find((x) => x.agent === k) ?? { agent: k, windows: [], exhausted: false, warning: false, plan: null, fetched_at: 0, source: "none" }, nowSec);
    const p = providers.find((x) => x.agent === k);
    const cs = catalogs[k]?.status;
    const missing = p?.auth_status === "not_found" || cs === "not_found";
    const out = isSignedOut(p, cs);
    const status = missing ? t("notInstalledShort", lang) : out ? t("signedOutShort", lang) : q.exhausted ? t("quotaOutShort", lang) : agentSummary(q, p, lang);
    return { agent: k, label: `${agentMeta(k).name} · ${status}`, disabled: missing || out || q.exhausted };
  });
}
