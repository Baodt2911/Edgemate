import DOMPurify from "dompurify";
import { marked } from "marked";
import { fileName, parseCodexCitation, parseLocalFileLink, visiblePath } from "./localFile";

marked.setOptions({ gfm: true, breaks: true });

// Links in answers open in the system browser (the opener plugin handles target=_blank),
// never inside the dock window.
DOMPurify.addHook("afterSanitizeAttributes", (node) => {
  if (node.tagName === "A") {
    node.setAttribute("target", "_blank");
    node.setAttribute("rel", "noopener noreferrer");
  }
});

/** The render in progress (rendering is synchronous): where the link renderer files local paths. */
let collector: { nonce: string; files: string[] } | null = null;
/** A Codex citation; group 1 is the text between the braces (quoted values may hold braces). */
const CITATION = /:codex-file-citation\{((?:[^{}"\\]|\\.|"(?:[^"\\]|\\.)*")*)\}/;
marked.use({
  renderer: {
    link(this: { parser: { parseInline(t: unknown): string } }, { href, title, tokens }: { href: string; title?: string | null; tokens: unknown }) {
      const path = collector ? parseLocalFileLink(href) : null;
      if (!collector || path === null) return false; // the default renderer
      collector.files.push(path);
      const t = title ? ` title="${title.replace(/&/g, "&amp;").replace(/"/g, "&quot;")}"` : "";
      return `<a href="https://local-file.invalid/${collector.nonce}/${collector.files.length - 1}"${t}>${this.parser.parseInline(tokens)}</a>`;
    },
  },
  // Codex cites the files it made as `:codex-file-citation{path="..." ...}`: shown as the same
  // local file link, labelled with the file's name. One that does not parse stays plain text;
  // inside code spans and blocks the lexer never reaches it.
  extensions: [
    {
      name: "codexFileCitation",
      level: "inline",
      start: (src: string) => {
        const i = src.indexOf(":codex-file-citation{");
        return i < 0 ? undefined : i;
      },
      tokenizer(this: { lexer: { state: { inLink: boolean } } }, src: string) {
        // Inside a link's text it stays literal: a button cannot sit inside a link.
        if (this.lexer.state.inLink) return undefined;
        const m = new RegExp(`^${CITATION.source}`).exec(src);
        const path = m ? parseCodexCitation(m[1]) : null;
        if (!m || path === null) return undefined;
        return { type: "codexFileCitation", raw: m[0], path };
      },
      renderer(token: { raw: string; path?: string }) {
        if (!collector || !token.path) return escapeHtml(token.raw);
        collector.files.push(token.path);
        return `<a href="https://local-file.invalid/${collector.nonce}/${collector.files.length - 1}">${escapeHtml(visiblePath(fileName(token.path)))}</a>`;
      },
    },
  ],
  hooks: {
    // Emphasis looks ahead for its closing `*` or `_`; one inside a citation's path must not count.
    emStrongMask(masked: string) {
      return masked.replace(new RegExp(CITATION.source, "g"), (m, attrs: string) => (parseCodexCitation(attrs) === null ? m : "a".repeat(m.length)));
    },
  },
});

/** The rest of the word (or joined emoji) that ends `before`, with the punctuation closing it. */
function wordRest(before: string, after: string): number {
  const joined = /\u200d$/u.test(before) ? (after.match(/^[^\s]/u)?.[0].length ?? 0) : 0;
  if (joined || /^[\u200d\ufe0f\p{EMod}]/u.test(after)) return joined + after.slice(joined).match(/^(?:\u200d[^\s]|[\ufe0f\p{EMod}])*/u)![0].length;
  // A flag is two letters of its own kind.
  if (((before.match(/\p{RI}+$/u)?.[0].length ?? 0) / 2) % 2 && /^\p{RI}/u.test(after)) return 2;
  if (!/[\p{L}\p{M}\p{N}_]$/u.test(before) && !(/\p{L}['’]$/u.test(before) && /^\p{L}/u.test(after))) return 0;
  const word = after.match(/^(?:[\p{L}\p{M}\p{N}_]|['’](?=\p{L}))*/u)![0].length;
  return word + after.slice(word).match(/^[.,;:!?…)\]"'”’]*/u)![0].length;
}

type Tok = { type: string; raw: string; tokens?: Tok[]; items?: Tok[] };
let lexed: { src: string; tokens: Tok[] } | null = null;
/** Where an answer's Markdown can be cut for a message that came in at `at`: there, or, when that is
 *  inside a word, a mark, a link, a list item, a table or a code block, right after it. It asks the
 *  same lexer the renderer uses, so a cut never changes what either side shows. */
export function cutPoint(text: string, at: number): number {
  if (at <= 0) return 0;
  if (at >= text.length) return text.length;
  // The lexer reads \r\n as \n: count in its text, then back in ours.
  const src = text.replace(/\r\n|\r/g, "\n");
  let cut = at - (text.slice(0, at).match(/\r\n/g)?.length ?? 0);
  if (lexed?.src !== src) lexed = { src, tokens: marked.lexer(src) as Tok[] };
  cut = cutIn(src, lexed.tokens, 0, cut);
  // Never between the two halves of a character.
  if (/[\ud800-\udbff]/.test(src[cut - 1] ?? "") && /[\udc00-\udfff]/.test(src[cut] ?? "")) cut++;
  if (src.length === text.length) return cut;
  let i = 0;
  for (let n = 0; n < cut; n++) i += text[i] === "\r" && text[i + 1] === "\n" ? 2 : 1;
  return i;
}
function cutIn(src: string, tokens: Tok[], from: number, at: number): number {
  let pos = from;
  for (const t of tokens) {
    const end = pos + t.raw.length;
    if (at <= pos) return pos === from ? at : Math.max(at, pos);
    if (at < end) {
      if (t.type === "space" || t.type === "br") return at;
      if (t.type === "list" && t.items) return cutIn(src, t.items, pos, at);
      if (t.type === "paragraph" || (t.type === "text" && t.tokens)) {
        const inner = (t.tokens ?? []).map((x) => x.raw).join("");
        const skip = t.raw.indexOf(inner);
        if (inner && skip >= 0 && at <= pos + skip + inner.length) return cutIn(src, t.tokens!, pos + skip, at);
        return at;
      }
      if (t.type === "text") return Math.min(end, at + wordRest(src.slice(Math.max(0, at - 16), at), src.slice(at, end)));
      return end;
    }
    pos = end;
  }
  return at;
}

function escapeHtml(s: string): string {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}

const ALLOWED_TAGS = ["p", "br", "strong", "b", "em", "i", "del", "code", "pre", "blockquote", "ul", "ol", "li", "a", "h1", "h2", "h3", "h4", "h5", "h6", "hr", "table", "thead", "tbody", "tr", "th", "td"];

/** Markdown → sanitized HTML: text formatting only. No images, forms, styles, classes or data
 * attributes; links limited to http(s) and plain mailto (no query). Copy buttons are added by the UI as real DOM nodes. */
export function renderMarkdown(src: string, labels: { open: string; copy: string } = { open: "Open file", copy: "Copy path" }): string {
  // Local file links carry a path that the sanitizer would strip. Each becomes a placeholder
  // link (unguessable per render, so the answer's own HTML cannot forge one) and is replaced
  // after sanitizing by trusted DOM: the label, the resolved path, and a link-styled button and a copy icon. Nothing
  // here opens anything; the buttons only act when pressed (Message.svelte).
  const nonce = Math.random().toString(36).slice(2);
  const files: string[] = [];
  collector = { nonce, files };
  let raw: string;
  try {
    raw = marked.parse(src, { async: false }) as string;
  } finally {
    collector = null;
  }
  const frag = DOMPurify.sanitize(raw, {
    ALLOWED_TAGS,
    ALLOWED_ATTR: ["href", "title"],
    ALLOW_DATA_ATTR: false,
    // mailto: without a query (no ?attach=, ?body= handed to the mail client).
    ALLOWED_URI_REGEXP: /^(?:https?:|mailto:[^?]*$)/i,
    RETURN_DOM_FRAGMENT: true,
  }) as DocumentFragment;
  const prefix = `https://local-file.invalid/${nonce}/`;
  for (const a of Array.from(frag.querySelectorAll("a"))) {
    const href = a.getAttribute("href") ?? "";
    // Only this render's own marker (nonce) is replaced; any other link is left as it is.
    if (!href.startsWith(prefix)) continue;
    const path = files[Number(href.slice(prefix.length))];
    if (path === undefined) a.removeAttribute("href");
    else a.replaceWith(fileRef(a, path, labels));
  }
  // A link must never wrap a code block: its Copy button would sit inside the link.
  for (const a of Array.from(frag.querySelectorAll("a"))) {
    if (a.querySelector("pre")) a.replaceWith(...Array.from(a.childNodes));
  }
  const box = document.createElement("div");
  box.append(frag);
  return box.innerHTML;
}

/** The trusted replacement of a local file link: the label as a link-styled button (the resolved
 *  path in its tooltip and description) and a small Copy path icon shown on hover or focus. */
function fileRef(a: HTMLAnchorElement, path: string, labels: { open: string; copy: string }): HTMLElement {
  const box = document.createElement("span");
  box.className = "fileref";
  const shown = visiblePath(path);
  const link = document.createElement("button");
  link.type = "button";
  link.className = "flink";
  link.dataset.path = path;
  link.title = shown;
  link.setAttribute("aria-description", shown);
  link.textContent = a.textContent || shown;
  const copy = document.createElement("button");
  copy.type = "button";
  copy.className = "fcopy";
  copy.dataset.path = path;
  copy.title = labels.copy;
  copy.setAttribute("aria-label", labels.copy);
  copy.append(copyIcon());
  box.append(link, copy);
  return box;
}

/** The copy icon (two overlapping rounded squares), drawn in the text colour. */
function copyIcon(): SVGSVGElement {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  for (const [k, v] of [["viewBox", "0 0 16 16"], ["width", "13"], ["height", "13"], ["aria-hidden", "true"]]) svg.setAttribute(k, v);
  for (const xy of ["5.5", "2.5"]) {
    const r = document.createElementNS(ns, "rect");
    for (const [k, v] of [["x", xy], ["y", xy], ["width", "8"], ["height", "8"], ["rx", "1.8"], ["fill", "none"], ["stroke", "currentColor"], ["stroke-width", "1.4"]]) r.setAttribute(k, v);
    svg.append(r);
  }
  return svg;
}

/** A hidden dock draws no frames: what waits for one is then handed over after this long (ms). */
const NO_FRAME = 250;

/** Queue items and hand them to `apply` together, at most once per animation frame. */
export function createFrameBatcher<T>(apply: (items: T[]) => void): (item: T) => void {
  let queue: T[] = [];
  let scheduled = false;
  const frame = typeof requestAnimationFrame === "function" ? requestAnimationFrame : (cb: () => void) => window.setTimeout(cb, 16);
  const drop = typeof cancelAnimationFrame === "function" ? cancelAnimationFrame : clearTimeout;
  return (item: T) => {
    queue.push(item);
    if (scheduled) return;
    scheduled = true;
    const hand = () => {
      clearTimeout(timer);
      drop(drawn);
      scheduled = false;
      const items = queue;
      queue = [];
      apply(items);
    };
    const timer = setTimeout(hand, NO_FRAME);
    const drawn = frame(hand);
  };
}
