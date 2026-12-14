import type { Lang } from "./i18n";

export type ToolKind = "command" | "file_edit" | "other";
export interface ActivitySummary {
  commands: number;
  files: number;
}

export function summarizeActivity(items: { kind: ToolKind }[]): ActivitySummary {
  return {
    commands: items.filter((i) => i.kind === "command").length,
    files: items.filter((i) => i.kind === "file_edit").length,
  };
}

export function activityLabel(s: ActivitySummary, lang: Lang): string {
  const parts: string[] = [];
  if (lang === "vi") {
    if (s.commands) parts.push(`đã chạy ${s.commands} lệnh`);
    if (s.files) parts.push(`đã sửa ${s.files} file`);
  } else {
    if (s.commands) parts.push(`ran ${s.commands} command${s.commands === 1 ? "" : "s"}`);
    if (s.files) parts.push(`edited ${s.files} file${s.files === 1 ? "" : "s"}`);
  }
  const out = parts.join(" · ");
  return out ? out[0].toUpperCase() + out.slice(1) : "";
}
