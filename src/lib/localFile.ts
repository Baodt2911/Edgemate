/** Local file references in assistant Markdown links (Windows drive paths and `file:` URIs). */

const DRIVE = /^[A-Za-z]:[\\/]/;

/** The local path a link destination names, or null when it is not a local file reference.
 *  Accepts `C:/x`, `C:\x` and `file:///C:/x` (percent-decoded); `file://host/...` (a network
 *  share) is not local. Nothing here checks that the file exists or may be opened: Rust does. */
export function parseLocalFileLink(href: string): string | null {
  const s = href.trim();
  if (DRIVE.test(s)) return normalizeDrivePath(s);
  if (!/^file:/i.test(s)) return null;
  const m = /^file:(?:\/\/\/?|\/)(.*)$/i.exec(s);
  if (!m || /^file:\/\/[^/]/i.test(s)) return null;
  let rest: string;
  try {
    rest = decodeURIComponent(m[1]);
  } catch {
    return null;
  }
  if (/^[A-Za-z]:[\\/]/.test(rest)) return normalizeDrivePath(rest);
  if (/^\/[A-Za-z]:[\\/]/.test(rest)) return normalizeDrivePath(rest.slice(1));
  return null;
}

/** `C:/Work/a.html` and `C:\Work\a.html` shown (and sent) the same way: backslashes. */
function normalizeDrivePath(p: string): string {
  return p[0].toUpperCase() + p.slice(1).replace(/\//g, "\\");
}

/** The path as shown: control and direction-changing characters are spelled out (`\\u{202E}`),
 *  so a name cannot display in a different order than it is. */
export function visiblePath(p: string): string {
  return p.replace(/[\u0000-\u001f\u007f-\u009f\u061c\u200e\u200f\u202a-\u202e\u2066-\u2069]/g, (c) => `\\u{${c.codePointAt(0)!.toString(16).toUpperCase()}}`);
}
