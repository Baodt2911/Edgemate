import DOMPurify from "dompurify";
import { marked } from "marked";

marked.setOptions({ gfm: true, breaks: true });

// Links in answers open in the system browser (the opener plugin handles target=_blank),
// never inside the dock window.
DOMPurify.addHook("afterSanitizeAttributes", (node) => {
  if (node.tagName === "A") {
    node.setAttribute("target", "_blank");
    node.setAttribute("rel", "noopener noreferrer");
  }
});

const ALLOWED_TAGS = ["p", "br", "strong", "b", "em", "i", "del", "code", "pre", "blockquote", "ul", "ol", "li", "a", "h1", "h2", "h3", "h4", "h5", "h6", "hr", "table", "thead", "tbody", "tr", "th", "td"];

/** Markdown → sanitized HTML: text formatting only. No images, forms, styles, classes or data
 * attributes; links limited to http(s) and plain mailto (no query). Copy buttons are added by the UI as real DOM nodes. */
export function renderMarkdown(src: string): string {
  const raw = marked.parse(src, { async: false }) as string;
  const frag = DOMPurify.sanitize(raw, {
    ALLOWED_TAGS,
    ALLOWED_ATTR: ["href", "title"],
    ALLOW_DATA_ATTR: false,
    // mailto: without a query (no ?attach=, ?body= handed to the mail client).
    ALLOWED_URI_REGEXP: /^(?:https?:|mailto:[^?]*$)/i,
    RETURN_DOM_FRAGMENT: true,
  }) as DocumentFragment;
  // A link must never wrap a code block: its Copy button would sit inside the link.
  for (const a of Array.from(frag.querySelectorAll("a"))) {
    if (a.querySelector("pre")) a.replaceWith(...Array.from(a.childNodes));
  }
  const box = document.createElement("div");
  box.append(frag);
  return box.innerHTML;
}

/** Queue items and hand them to `apply` together, at most once per animation frame. */
export function createFrameBatcher<T>(apply: (items: T[]) => void): (item: T) => void {
  let queue: T[] = [];
  let scheduled = false;
  const frame = typeof requestAnimationFrame === "function" ? requestAnimationFrame : (cb: () => void) => setTimeout(cb, 16);
  return (item: T) => {
    queue.push(item);
    if (scheduled) return;
    scheduled = true;
    frame(() => {
      scheduled = false;
      const items = queue;
      queue = [];
      apply(items);
    });
  };
}
