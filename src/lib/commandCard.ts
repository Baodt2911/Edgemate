/** What the dock's own `/usage`, `/status` and `/context` show: built from data the dock already
 *  holds, shown in a local card (never sent, never stored). */
import type { AgentKind, ContextState, ProviderStatus, QuotaState } from "./api";
import { agentMeta } from "./agents";
import { t, type Lang } from "./i18n";
import { contextPercent, fmtTokens, planLabel, resetText, settleQuota, statusText, windowLabel } from "./quota";

export type CardRow = { label: string; value: string; meter?: number };
export type Card = { cmd: "usage" | "status" | "context"; agent: AgentKind; rows: CardRow[]; empty?: string };

export function usageCard(agent: AgentKind, q: QuotaState | undefined, now: number, lang: Lang): Card {
  // Settled against the dock's clock: a window whose reset has come since it was read is gone.
  const rows = (q ? settleQuota(q, now).windows : [])
    .filter((w) => !w.expired)
    .map((w) => {
      const pct = w.used_percent === null ? statusText(w, lang) : `${w.used_percent}%`;
      const reset = resetText(w, now, lang);
      return { label: windowLabel(w, lang), value: reset ? `${pct} · ${reset}` : pct, meter: w.used_percent === null ? undefined : w.used_percent / 100 };
    });
  return rows.length ? { cmd: "usage", agent, rows } : { cmd: "usage", agent, rows, empty: t(q?.source === "unsupported" ? "quotaNoReport" : "notKnownYet", lang) };
}

function signIn(p: ProviderStatus | undefined, lang: Lang): string {
  switch (p?.auth_status) {
    case "signed_in": return t("provSignedIn", lang) + (p.plan ? " · " + planLabel(p.plan) : "");
    case "signed_out": return t("signedOutShort", lang);
    case "not_found": return t("notInstalledShort", lang);
    case "unknown": return t("provUnknown", lang);
    default: return t("provLoading", lang);
  }
}

/** No session id: the dock never receives one (CHAT-17). */
export function statusCard(agent: AgentKind, p: ProviderStatus | undefined, model: string | null, effort: string | null, folder: string, ctx: ContextState | null, lang: Lang): Card {
  const pct = contextPercent(ctx);
  return {
    cmd: "status",
    agent,
    rows: [
      { label: t("stAgent", lang), value: agentMeta(agent).name },
      { label: t("stVersion", lang), value: p?.version ?? "–" },
      { label: t("stAccount", lang), value: signIn(p, lang) },
      { label: t("stModel", lang), value: [model ?? t("stDefault", lang), effort].filter(Boolean).join(" · ") },
      { label: t("stFolder", lang), value: folder || "–" },
      { label: t("stContext", lang), value: pct === null ? "–" : `${pct}%` },
    ],
  };
}

export function contextCard(agent: AgentKind, ctx: ContextState | null, lang: Lang): Card {
  const pct = contextPercent(ctx);
  if (!ctx || pct === null) return { cmd: "context", agent, rows: [], empty: t("notKnownYet", lang) };
  return {
    cmd: "context",
    agent,
    rows: [
      { label: t("stContext", lang), value: `${fmtTokens(ctx.used, lang)} / ${fmtTokens(ctx.window, lang)} · ${pct}%`, meter: pct / 100 },
      ...(ctx.compact_threshold ? [{ label: t("stCompaction", lang), value: t("ctxCompactAt", lang, { n: fmtTokens(ctx.compact_threshold, lang) }) }] : []),
      ...(ctx.compacted ? [{ label: t("stCompaction", lang), value: t("ctxCompacted", lang) }] : []),
    ],
  };
}
