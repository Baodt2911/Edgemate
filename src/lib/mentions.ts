/** `@path` mentions for folders and files dropped on the dock: the agent reads them itself. */

/** The mention of `path`: relative to the working folder `cwd` when inside it, else absolute; a
 *  folder ends with `/`; a path with spaces is quoted. */
export function mentionFor(path: string, cwd: string, dir: boolean): string {
  let p = path.replace(/\/+$/, "") || "/";
  const base = cwd.replace(/\/+$/, "");
  if (base && p.startsWith(base + "/")) p = p.slice(base.length + 1);
  if (dir && !p.endsWith("/")) p += "/";
  return /\s/.test(p) ? `@"${p}"` : "@" + p;
}
