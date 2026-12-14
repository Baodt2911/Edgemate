import { expect, test } from "vitest";
import { createFrameBatcher, renderMarkdown } from "./markdown";

const nextFrame = () => new Promise<void>((r) => requestAnimationFrame(() => r()));

test("markdown strips script and wraps code", () => {
  const h = renderMarkdown("hi<script>x()</script>\n\n```bash\nls\n```");
  expect(h).not.toContain("<script");
  expect(h).toContain("data-copy");
  expect(h).toContain("ls");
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
