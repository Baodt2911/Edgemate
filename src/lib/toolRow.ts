import type { ToolKind } from "./activity";
import { t, type Lang } from "./i18n";

/** What a tool call did, as the folded list names it. */
export type RowVerb = "ran" | "edited" | "read" | "searched" | "tool";

/** One tool call as a single line: what it did, the thing it did it to (a file name, a command,
 *  a pattern) and where (the folder, shortened). `full` is everything the agent gave. */
export interface ToolRow {
  verb: RowVerb;
  /** The tool's own name for "tool" rows ("Skill", "WebFetch"); empty otherwise. */
  label: string;
  name: string;
  dir: string;
  /** More paths than the one named (a call that edited several files). */
  more: number;
  full: string;
}

const READ = new Set(["read", "file", "view", "open", "cat"]);
const SEARCH = new Set(["grep", "glob", "search", "find", "ls", "list"]);

/** A path as the agent gave it, readable: no `file://`, and no `/` before a Windows drive. */
export function normPath(p: string): string {
  let s = p.trim().replace(/^file:\/\//i, "");
  if (/^\/[A-Za-z]:[\\/]/.test(s)) s = s.slice(1);
  return s;
}

const looksLikePath = (s: string) => /^(?:file:\/\/)?(?:\/?[A-Za-z]:[\\/]|\/|~[\\/]|\.{1,2}[\\/])/.test(s.trim()) || (/[\\/]/.test(s) && !/\s/.test(s.trim()));

/** The folder of `path`, relative to the chat's `folder` when it is inside it, with long folders
 *  cut in the middle ("src/…/a/b"). */
export function shortDir(path: string, folder?: string | null): string {
  const p = normPath(path).replace(/\\/g, "/");
  const cut = p.lastIndexOf("/");
  let dir = cut > 0 ? p.slice(0, cut) : cut === 0 ? "/" : "";
  if (folder) {
    const f = normPath(folder).replace(/\\/g, "/").replace(/\/+$/, "");
    const same = (a: string, b: string) => (/^[A-Za-z]:/.test(b) ? a.toLowerCase() === b.toLowerCase() : a === b);
    if (f && same(dir, f)) dir = "";
    else if (f && same(dir.slice(0, f.length + 1), f + "/")) dir = dir.slice(f.length + 1);
  }
  const parts = dir.split("/");
  const lead = parts[0] === "" ? 1 : 0; // keep a leading "/" as part of the first segment
  if (parts.length - lead > 3) dir = parts.slice(0, lead + 1).join("/") + "/…/" + parts.slice(-2).join("/");
  return dir;
}

const base = (path: string) => {
  const p = normPath(path).replace(/[\\/]+$/, "");
  return p.slice(Math.max(p.lastIndexOf("/"), p.lastIndexOf("\\")) + 1) || p;
};

/** `title` is what the adapters send: a command line, the paths of an edit (one per line), or a
 *  tool with its main argument ("Read: /w/a.rs" from Claude, "File /C:/w/a.md" from agy). */
export function toolRow(c: { kind: ToolKind; title: string }, folder?: string | null): ToolRow {
  const title = c.title.trim();
  if (c.kind === "command") return { verb: "ran", label: "", name: title.split("\n")[0], dir: "", more: 0, full: title };
  if (c.kind === "file_edit") {
    const paths = title.split("\n").map((x) => x.trim()).filter(Boolean);
    if (!paths.length) return { verb: "edited", label: "", name: "", dir: "", more: 0, full: "" };
    return { verb: "edited", label: "", name: base(paths[0]), dir: shortDir(paths[0], folder), more: paths.length - 1, full: paths.map(normPath).join("\n") };
  }
  const m = /^([^:\n]{1,40}):\s+([\s\S]+)$/.exec(title) ?? /^(\S{1,40})\s+([\s\S]+)$/.exec(title);
  const label = m?.[1].trim() ?? "";
  const arg = m?.[2].trim() ?? "";
  const key = label.toLowerCase();
  if (m && READ.has(key) && (looksLikePath(arg) || !/\s/.test(arg))) return { verb: "read", label: "", name: base(arg), dir: shortDir(arg, folder), more: 0, full: normPath(arg) };
  if (m && SEARCH.has(key)) return { verb: "searched", label: "", name: arg.split("\n")[0], dir: "", more: 0, full: arg };
  // A label with a space before a non-path ("subagent spawn") is one name, not a tool and its argument.
  if (m && (title.includes(":") ? true : looksLikePath(arg)))
    return looksLikePath(arg)
      ? { verb: "tool", label, name: base(arg), dir: shortDir(arg, folder), more: 0, full: normPath(arg) }
      : { verb: "tool", label, name: arg.split("\n")[0], dir: "", more: 0, full: arg };
  return { verb: "tool", label: "", name: title.split("\n")[0], dir: "", more: 0, full: title };
}

/** The verb a row starts with ("Read", "Ran", or the tool's own name). */
export function rowVerb(r: ToolRow, lang: Lang): string {
  if (r.verb === "tool") return r.label;
  return t(r.verb === "ran" ? "rowRan" : r.verb === "edited" ? "rowEdited" : r.verb === "read" ? "rowRead" : "rowSearched", lang);
}

/** True when the line hides part of what the agent gave (a folder made relative or cut, more
 *  paths, a long name): pressing it then shows `full`. */
export function rowHidesSomething(r: ToolRow): boolean {
  const shown = r.dir ? r.dir + "/" + r.name : r.name;
  return r.more > 0 || r.name.length > 80 || r.full.replace(/\\/g, "/") !== shown;
}

/** The folded summary: one call reads as its own line ("Read SKILL.md"); several are counted by
 *  what they did ("Read 3 files · ran 2 commands"). */
export function rowsSummary(rows: ToolRow[], lang: Lang): string {
  if (rows.length === 1) {
    const r = rows[0];
    const v = rowVerb(r, lang);
    const what = r.name + (r.more ? " +" + r.more : "");
    return v ? v + " " + what : what;
  }
  const count = (v: RowVerb) => rows.filter((r) => r.verb === v).length;
  const parts = (["read", "searched", "edited", "ran", "tool"] as const)
    .map((v) => [v, count(v)] as const)
    .filter(([, n]) => n > 0)
    .map(([v, n]) => t(n === 1 ? (`sum_${v}_1` as const) : (`sum_${v}_n` as const), lang, { n }));
  const out = parts.join(" · ");
  return out ? out[0].toUpperCase() + out.slice(1) : "";
}
