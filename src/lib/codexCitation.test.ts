import { expect, test } from "vitest";
import { parseCodexCitation } from "./localFile";
import { renderMarkdown } from "./markdown";

const render = (src: string) => {
  const box = document.createElement("div");
  box.innerHTML = renderMarkdown(src);
  return box;
};

test("a citation's path attribute names the file; other attributes are ignored", () => {
  expect(parseCodexCitation('path="C:/Users/me/out/a.pdf" purpose="output"')).toBe("C:\\Users\\me\\out\\a.pdf");
  expect(parseCodexCitation('purpose="output" path="C:\\Users\\me\\a.pdf"')).toBe("C:\\Users\\me\\a.pdf");
  expect(parseCodexCitation('path="C:\\\\Users\\\\me\\\\a.pdf"')).toBe("C:\\Users\\me\\a.pdf");
  expect(parseCodexCitation('path="file:///C:/Work/B%C3%A1o.pdf"')).toBe("C:\\Work\\Báo.pdf");
  expect(parseCodexCitation('path="/home/me/out/a.pdf" line_range_start=3 line_range_end=9')).toBe("/home/me/out/a.pdf");
  expect(parseCodexCitation('path="/home/me/Báo cáo \\"cuối\\".pdf"')).toBe('/home/me/Báo cáo "cuối".pdf');
  expect(parseCodexCitation(' path = "C:/a b/c.pdf" ')).toBe("C:\\a b\\c.pdf");
});

test("a citation without a usable path is not a file", () => {
  for (const attrs of ['purpose="output"', 'path=""', 'path="report.pdf"', 'path="//server/share/a.pdf"', 'path="https://example.com/a.pdf"', 'path="C:/a.pdf', 'path="C:/a.pdf" junk', 'path="C:/a.pdf"x="1"', 'path="C:/a.pdf" path="D:/b.pdf"', ""]) {
    expect(parseCodexCitation(attrs)).toBeNull();
  }
});

test("a citation on its own line renders as a local file link named after the file", () => {
  const box = render('Reading buddies, US Letter\n\n:codex-file-citation{path="C:/Users/me/.edgemate/work/output/pdf/Reading-Buddies-Letter.pdf" purpose="output"}');
  expect(box.textContent).not.toContain("codex-file-citation");
  const l = box.querySelector<HTMLElement>("button.flink")!;
  expect(l.textContent).toBe("Reading-Buddies-Letter.pdf");
  expect(l.title).toBe("C:\\Users\\me\\.edgemate\\work\\output\\pdf\\Reading-Buddies-Letter.pdf");
  expect(l.getAttribute("aria-description")).toBe(l.title);
  expect(l.dataset.path).toBe(l.title);
  expect(box.querySelector("button.fcopy")?.getAttribute("aria-label")).toBe("Copy path");
  expect(box.querySelector("a")).toBeNull();
});

test("a citation inline in a paragraph keeps the text around it", () => {
  const box = render('Done: :codex-file-citation{path="/home/me/Báo cáo.pdf"} and :codex-file-citation{path="C:\\Work\\b.docx"}, see [site](https://example.com).');
  const links = Array.from(box.querySelectorAll<HTMLElement>("button.flink"));
  expect(links.map((l) => l.textContent)).toEqual(["Báo cáo.pdf", "b.docx"]);
  expect(links.map((l) => l.dataset.path)).toEqual(["/home/me/Báo cáo.pdf", "C:\\Work\\b.docx"]);
  expect(box.textContent).toContain("Done: ");
  expect(box.textContent).toContain(", see site.");
  expect(box.querySelector("a")?.getAttribute("href")).toBe("https://example.com");
});

test("in code spans, code blocks and when malformed, a citation stays literal text", () => {
  for (const src of [
    '`:codex-file-citation{path="C:/a.pdf"}`',
    '```\n:codex-file-citation{path="C:/a.pdf"}\n```',
    ':codex-file-citation{purpose="output"}',
    ':codex-file-citation{path="C:/a.pdf"',
    ':codex-file-citation{path="report.pdf"}',
  ]) {
    const box = render(src);
    expect(box.querySelector("button")).toBeNull();
    expect(box.textContent).toContain(":codex-file-citation{");
  }
});

test("a citation's label spells out control and direction characters", () => {
  const box = render(':codex-file-citation{path="C:/a\u202Egpj.html"}');
  expect(box.querySelector(".flink")?.textContent).toBe("a\\u{202E}gpj.html");
});

test("a citation cannot smuggle markup", () => {
  const box = render(':codex-file-citation{path="C:/<img src=x onerror=alert(1)>.pdf"}');
  expect(box.querySelector("img")).toBeNull();
  expect(box.querySelector(".flink")?.textContent).toBe("<img src=x onerror=alert(1)>.pdf");
});

test("a POSIX file URI is percent-decoded like a drive one", () => {
  expect(parseCodexCitation('path="file:///home/me/B%C3%A1o%20c%C3%A1o.pdf"')).toBe("/home/me/Báo cáo.pdf");
  expect(parseCodexCitation('path="file:////server/a.pdf"')).toBeNull();
  expect(parseCodexCitation('path="file://server/a.pdf"')).toBeNull();
});

test("emphasis around a citation does not close on a * or _ inside its path", () => {
  for (const src of ['*a :codex-file-citation{path="/x*y.pdf"} b*', '_a :codex-file-citation{path="/x_y.pdf"} b_']) {
    const box = render(src);
    expect(box.querySelector("em")?.textContent).toBe(`a ${src.includes("*") ? "x*y.pdf" : "x_y.pdf"} b`);
    expect(box.querySelector("em .flink")).not.toBeNull();
  }
});

test("a citation inside a web link's text stays literal and the link stays whole", () => {
  const box = render('[see :codex-file-citation{path="/x.pdf"}](https://example.com)');
  expect(box.querySelector("button")).toBeNull();
  expect(box.querySelectorAll("a").length).toBe(1);
  expect(box.querySelector("a")?.textContent).toBe('see :codex-file-citation{path="/x.pdf"}');
});
