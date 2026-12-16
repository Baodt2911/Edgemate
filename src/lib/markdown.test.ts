import { expect, test } from "vitest";
import { createFrameBatcher, renderMarkdown } from "./markdown";

const nextFrame = () => new Promise<void>((r) => requestAnimationFrame(() => r()));

test("markdown strips script and keeps code blocks", () => {
  const h = renderMarkdown("hi<script>x()</script>\n\n```bash\nls\n```");
  expect(h).not.toContain("<script");
  expect(h).toContain("<pre>");
  expect(h).toContain("ls");
});

test("markdown drops images, forms, styles, data attributes and unsafe links", () => {
  const h = renderMarkdown(
    '![x](https://evil.example/p.png)\n\n<form action="https://evil.example"><button data-copy>Copy</button></form>' +
      '<p style="position:fixed">cover</p>\n\n[bad](javascript:alert(1)) [ok](https://example.com)',
  );
  expect(h).not.toMatch(/<img|<form|<button|style=|data-copy|javascript:/);
  expect(h).toContain('href="https://example.com"');
});

test("links open outside the dock", () => {
  const h = renderMarkdown("[site](https://example.com)");
  expect(h).toContain('target="_blank"');
  expect(h).toContain('rel="noopener noreferrer"');
});

test("frame batcher applies all queued items once per frame", async () => {
  const calls: number[][] = [];
  const push = createFrameBatcher<number>((items) => calls.push(items));
  for (let i = 0; i < 1000; i++) push(i);
  await nextFrame();
  expect(calls.length).toBe(1);
  expect(calls[0].length).toBe(1000);
  expect(calls[0][999]).toBe(999);
});

test("code blocks are never inside a link", () => {
  const h = renderMarkdown('<blockquote><a href="https://example.com"><pre>sample</pre></a></blockquote>');
  const doc = new DOMParser().parseFromString(h, "text/html");
  expect(doc.querySelector("a pre")).toBeNull();
  expect(doc.querySelector("pre")?.textContent).toBe("sample");
});

test("mailto links keep no query (no attach= or body= for the mail client)", () => {
  const h = renderMarkdown("[a](mailto:me@example.com) [b](mailto:me@example.com?attach=/etc/passwd)");
  expect(h).toContain('href="mailto:me@example.com"');
  expect(h).not.toContain("attach=");
});
