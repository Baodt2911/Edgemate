import type { ToolKind } from "./activity";
import type { Lang } from "./i18n";
import { t } from "./i18n";
import type { MsgStatus } from "./api";

/** "7s", "1m 5s", "1h 2m": how long a turn ran or has been running. */
export function formatElapsed(ms: number): string {
  const s = Math.max(0, Math.floor(ms / 1000));
  if (s < 60) return `${s}s`;
  if (s < 3600) return `${Math.floor(s / 60)}m ${s % 60}s`;
  return `${Math.floor(s / 3600)}h ${Math.floor((s % 3600) / 60)}m`;
}

/** The line above an answer: "Working for 7s" while it runs, "Worked for 7s" after. Empty when no
 *  time is known (an answer saved before durations were kept). */
export function turnTimeLabel(m: { running: boolean; startedAt?: number; elapsedMs?: number; status: MsgStatus }, now: number, lang: Lang): string {
  if (m.running) return m.startedAt === undefined ? "" : t("workingFor", lang, { t: formatElapsed(now - m.startedAt) });
  if (m.elapsedMs === undefined) return "";
  const time = formatElapsed(m.elapsedMs);
  if (m.status === "error") return t("failedAfter", lang, { t: time });
  if (m.status === "interrupted") return t("interruptedAfter", lang, { t: time });
  return t("workedFor", lang, { t: time });
}

export type LiveActivity = { mode: "thinking" } | { mode: "tool"; kind: ToolKind; title: string } | { mode: "working" };

/** What the agent is doing right now: the call that has no result yet, else thinking, else nothing special. */
export function liveActivity(m: { thinking?: boolean; text: string; tools: { kind: ToolKind; title: string; ok?: boolean | null }[] }): LiveActivity {
  if (m.thinking) return { mode: "thinking" };
  const open = [...m.tools].reverse().find((x) => x.ok === undefined || x.ok === null);
  if (open) return { mode: "tool", kind: open.kind, title: open.title };
  return { mode: "working" };
}
