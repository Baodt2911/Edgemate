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

/** Markdown → sanitized HTML; every <pre> gets a wrapper with a Copy button (data-copy). */
export function renderMarkdown(src: string): string {
  const raw = marked.parse(src, { async: false }) as string;
  const clean = DOMPurify.sanitize(raw);
  return clean.replace(/<pre>/g, '<div class="code"><button class="copy" data-copy type="button">Copy</button><pre>').replace(/<\/pre>/g, "</pre></div>");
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
