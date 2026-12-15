import { t, type Lang } from "./i18n";
import type { InstallHint } from "./api";

/** One-line install instruction for a missing CLI (null when nothing is known). */
export function installLine(h: InstallHint, lang: Lang): string | null {
  if (h.command) return `${t("installVia", lang)} ${h.command}`;
  if (h.url) return `${t("installPage", lang)} ${h.url}`;
  return null;
}

/** Command the user runs in a terminal to check whether `cli` is on PATH (`where` on Windows, `which` elsewhere). */
export function checkCliCmd(cli: string, userAgent = typeof navigator !== "undefined" ? navigator.userAgent : ""): string {
  return `${/Windows/i.test(userAgent) ? "where" : "which"} ${cli}`;
}
