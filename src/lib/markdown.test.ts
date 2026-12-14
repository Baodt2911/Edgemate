import { expect, test } from "vitest";
import { createThrottledRenderer, renderMarkdown } from "./markdown";

const nextFrame = () => new Promise<void>((r) => requestAnimationFrame(() => r()));

test("markdown strips script and wraps code", () => {
  const h = renderMarkdown("hi<script>x()</script>\n\n```bash\nls\n```");
  expect(h).not.toContain("<script");
  expect(h).toContain("data-copy");
  expect(h).toContain("ls");
});

test("throttle renders once per frame with last value", async () => {
  const seen: string[] = [];
  const r = createThrottledRenderer((s) => seen.push(s));
  for (let i = 0; i < 1000; i++) r("x".repeat(i));
  await nextFrame();
  expect(seen).toEqual(["x".repeat(999)]);
});
