/** `@path` mentions for folders and files dropped on the dock: the agent reads them itself. */

/** The mention of `path`: relative to the working folder `cwd` when inside it, else as given; a
 *  folder ends with a separator; a path with spaces is quoted (a quote inside is escaped). Works
 *  with `/` and with Windows `\` paths (a drive letter is compared without case). */
export function mentionFor(path: string, cwd: string, dir: boolean): string {
  const win = /^[A-Za-z]:[\\/]/.test(path) || path.startsWith("\\\\");
  const sep = win && path.includes("\\") ? "\\" : "/";
  const trim = (s: string) => s.replace(/[\\/]+$/, "");
  let p = trim(path) || sep;
  const base = trim(cwd);
  const same = (a: string, b: string) => (win ? a.toLowerCase() === b.toLowerCase() : a === b);
  if (base && p.length > base.length && same(p.slice(0, base.length), base) && (p[base.length] === "/" || p[base.length] === "\\")) p = p.slice(base.length + 1);
  if (dir && !/[\\/]$/.test(p)) p += sep;
  return /[\s"]/.test(p) ? `@"${p.replace(/"/g, '\\"')}"` : "@" + p;
}
