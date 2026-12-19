import { expect, test } from "vitest";
import { parseLocalFileLink, visiblePath } from "./localFile";
import { renderMarkdown } from "./markdown";

test("drive paths with either slash style resolve to one form", () => {
  expect(parseLocalFileLink("C:/Work/report.html")).toBe("C:\\Work\\report.html");
  expect(parseLocalFileLink("C:\\Work\\report.html")).toBe("C:\\Work\\report.html");
  expect(parseLocalFileLink("d:/x/a.pdf")).toBe("D:\\x\\a.pdf");
});

test("file URIs are percent-decoded", () => {
  expect(parseLocalFileLink("file:///C:/Work/B%C3%A1o%20c%C3%A1o.html")).toBe("C:\\Work\\Báo cáo.html");
  expect(parseLocalFileLink("file:///C:/a%2Fb.html")).toBe("C:\\a\\b.html");
});

test("web, mail, relative and network targets are not local files", () => {
  for (const h of ["https://example.com/a.html", "mailto:a@b.c", "report.html", "/etc/passwd", "file://server/share/a.html", "file:///C:/%zz", "javascript:alert(1)", "C:report.html"]) {
    expect(parseLocalFileLink(h)).toBeNull();
  }
});

test("a local link renders as Open file and Copy path with the resolved path", () => {
  for (const src of ["[Open report](C:/Work/report.html)", "[Open report](C:\\Work\\report.html)", "[Open report](file:///C:/Work/report.html)"]) {
    const box = document.createElement("div");
    box.innerHTML = renderMarkdown(src);
    expect(box.querySelector("a")).toBeNull();
    expect(box.querySelector(".fname")?.textContent).toBe("Open report");
    expect(box.querySelector(".fpath")?.textContent).toBe("C:\\Work\\report.html");
    expect(box.querySelector<HTMLElement>(".fopen")?.dataset.path).toBe("C:\\Work\\report.html");
    expect(box.querySelector(".fcopy")).not.toBeNull();
  }
});

test("spaces and Vietnamese characters survive, labels are configurable", () => {
  const box = document.createElement("div");
  box.innerHTML = renderMarkdown("[View](<C:/Work/Báo cáo.html>)", { open: "Mở tệp", copy: "Copy đường dẫn" });
  expect(box.querySelector(".fpath")?.textContent).toBe("C:\\Work\\Báo cáo.html");
  expect(box.querySelector(".fopen")?.textContent).toBe("Mở tệp");
});

test("web and mail links stay as before, and no web host is reserved", () => {
  const h = renderMarkdown("[a](https://example.com) [m](mailto:a@b.c) [f](https://local-file.invalid/x/0) [j](javascript:alert(1))");
  expect(h).toContain('href="https://example.com"');
  expect(h).toContain('href="mailto:a@b.c"');
  expect(h).toContain('href="https://local-file.invalid/x/0"'); // an ordinary web link, not a marker
  expect(h).not.toMatch(/javascript:|fopen/);
});

test("control and direction characters in a shown path are spelled out", () => {
  expect(visiblePath("C:\\a\u202Egpj.html")).toBe("C:\\a\\u{202E}gpj.html");
  const box = document.createElement("div");
  box.innerHTML = renderMarkdown("[x](<C:/a\u202Egpj.html>)");
  expect(box.querySelector(".fpath")?.textContent).toBe("C:\\a\\u{202E}gpj.html");
});

test("rendering never carries a path outside the buttons' data", () => {
  const h = renderMarkdown('<a href="C:/Work/x.html" onclick="x()">raw</a>');
  expect(h).not.toMatch(/C:|onclick|fopen/);
});
