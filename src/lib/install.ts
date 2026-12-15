import { t, type Lang } from "./i18n";
import type { InstallHint } from "./api";

/** One-line install instruction for a missing CLI (null when nothing is known). */
export function installLine(h: InstallHint, lang: Lang): string | null {
  if (h.command) return `${t("installVia", lang)} ${h.command}`;
  if (h.url) return `${t("installPage", lang)} ${h.url}`;
  return null;
}
