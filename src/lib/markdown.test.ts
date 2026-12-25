import { vi, describe, expect, it, test } from "vitest";
import { createFrameBatcher, cutPoint, renderMarkdown } from "./markdown";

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

test("a hidden page, which gets no frames, still hands over what waits, once, and leaves no frame behind", () => {
  vi.useFakeTimers();
  const frames = new Map<number, () => void>();
  let last = 0;
  vi.stubGlobal("requestAnimationFrame", (f: () => void) => { frames.set(++last, f); return last; });
  vi.stubGlobal("cancelAnimationFrame", (id: number) => frames.delete(id));
  try {
    const calls: number[][] = [];
    const push = createFrameBatcher<number>((items) => calls.push(items));
    push(1);
    push(2);
    vi.advanceTimersByTime(250);
    expect(calls).toEqual([[1, 2]]);
    expect(frames.size).toBe(0);
    push(3);
    [...frames.values()][0]();
    vi.advanceTimersByTime(1000);
    expect(calls).toEqual([[1, 2], [3]]);
  } finally {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  }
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

describe("cutPoint", () => {
  const answer = [
    "Xem **chữ đậm** và `npm run build`, [tệp](https://a.b/c_(d)?q=1) hay https://example.com/x/y?z=1 nhé 👩\u200d💻.",
    ':codex-file-citation{path="/w/a b.ts"} rồi __bold too__, *nghiêng* và ``a ` b``.',
    "```ts\nconst a = 1;\n\n```js\nstill code\n```",
    "    indented\n\n    more",
    "| a | b |\n|---|---|\n| `x` | [l](https://t.u/) |",
    "1. one\n2. two\n   ```sh\n   ls\n   ```\n3. three",
    "> quoted `c`\n> ```\n> d\n> ```",
    "The end.",
  ].join("\n\n");
  /** Every link target, code, bold text and table cell shown, in order. */
  const marks = (...parts: string[]) => parts.flatMap((p) => {
    const box = document.createElement("div");
    box.innerHTML = renderMarkdown(p);
    return [...box.querySelectorAll("a, button.flink, code, strong, em, td, th, li")].map((e) => `${e.tagName}|${e.getAttribute("href") ?? (e as HTMLElement).dataset.path ?? ""}|${e.textContent}`);
  });
  it.each([["\\n", answer], ["\\r\\n", answer.replaceAll("\n", "\r\n")]])("no place in an answer (%s) breaks what it shows", (_n, text) => {
    const whole = marks(text);
    expect(whole.length).toBeGreaterThan(20);
    const broken: string[] = [];
    const fine = new Map<number, boolean>(); // many places share a cut
    const same = (cut: number) => fine.get(cut) ?? (fine.set(cut, JSON.stringify(marks(text.slice(0, cut), text.slice(cut))) === JSON.stringify(whole)), fine.get(cut)!);
    for (let at = 0; at <= text.length; at++) {
      const cut = cutPoint(text, at);
      if (cut < at || !same(cut)) broken.push(`${at}->${cut}: ${JSON.stringify(text.slice(Math.max(0, at - 12), at))}|${JSON.stringify(text.slice(at, at + 12))}`);
    }
    expect(broken).toEqual([]);
  }, 15_000);
  it("never cuts a character in half", () => expect(cutPoint("\u{1F600}Now", 1)).toBe(2));
});
