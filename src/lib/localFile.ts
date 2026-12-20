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

/** The file a Codex citation (`:codex-file-citation{path="..." purpose="..."}`) names, from the
 *  text between its braces, or null when it has no usable path or does not parse. Attributes are
 *  `key="value"` or `key=value`, separated by spaces; in a quoted value `\"` and `\\` are escapes
 *  and any other backslash is kept (Windows paths). Attributes other than `path` are ignored. The
 *  path is a drive path or `file:` URI (as in a link) or an absolute POSIX path; Rust decides. */
export function parseCodexCitation(attrs: string): string | null {
  const attr = /\s*([A-Za-z_][\w-]*)\s*=\s*(?:"((?:[^"\\]|\\.)*)"|([^\s"]+))(?=\s|$)/y;
  let path: string | null = null;
  let seen = false;
  let i = 0;
  const end = attrs.trimEnd().length;
  while (i < end) {
    attr.lastIndex = i;
    const m = attr.exec(attrs);
    if (!m) return null;
    i = attr.lastIndex;
    if (m[1] !== "path") continue;
    if (seen) return null;
    seen = true;
    path = m[2] !== undefined ? m[2].replace(/\\(["\\])/g, "$1") : m[3];
  }
  if (!path) return null;
  const posix = (p: string) => (/^\/(?![\/\\])/.test(p) ? p : null);
  if (/^file:\/\/\//i.test(path)) {
    const drive = parseLocalFileLink(path);
    if (drive !== null) return drive;
    try {
      return posix(decodeURIComponent(path.slice("file://".length)));
    } catch {
      return null;
    }
  }
  return posix(path) ?? parseLocalFileLink(path);
}

/** The last component of a path, for a link's text. */
export function fileName(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).pop() ?? path;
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
