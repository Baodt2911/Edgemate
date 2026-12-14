import DOMPurify from "dompurify";
import { marked } from "marked";

marked.setOptions({ gfm: true, breaks: true });

/** Markdown → sanitized HTML; every <pre> gets a wrapper with a Copy button (data-copy). */
export function renderMarkdown(src: string): string {
  const raw = marked.parse(src, { async: false }) as string;
  const clean = DOMPurify.sanitize(raw);
  return clean.replace(/<pre>/g, '<div class="code"><button class="copy" data-copy type="button">Copy</button><pre>').replace(/<\/pre>/g, "</pre></div>");
}

/** At most one render per animation frame; the last value wins. */
export function createThrottledRenderer(render: (s: string) => void): (s: string) => void {
  let pending: string | null = null;
  let scheduled = false;
  const frame = typeof requestAnimationFrame === "function" ? requestAnimationFrame : (cb: () => void) => setTimeout(cb, 16);
  return (s: string) => {
    pending = s;
    if (scheduled) return;
    scheduled = true;
    frame(() => {
      scheduled = false;
      const v = pending;
      pending = null;
      if (v !== null) render(v);
    });
  };
}
