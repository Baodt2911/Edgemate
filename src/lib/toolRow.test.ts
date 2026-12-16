import { describe, expect, it } from "vitest";
import { normPath, rowHidesSomething, rowsSummary, shortDir, toolRow } from "./toolRow";

describe("toolRow", () => {
  it("drops the slash agy puts before a Windows drive and names a read by its file", () => {
    expect(normPath("/C:/Users/u/a.md")).toBe("C:/Users/u/a.md");
    expect(normPath("file:///home/u/a.md")).toBe("/home/u/a.md");
    const r = toolRow({ kind: "other", title: "File /C:/Users/u/.gemini/config/plugins/superpowers/skills/using-superpowers/SKILL.md" });
    expect(r).toMatchObject({ verb: "read", name: "SKILL.md", dir: "C:/…/skills/using-superpowers", full: "C:/Users/u/.gemini/config/plugins/superpowers/skills/using-superpowers/SKILL.md" });
  });
  it("reads Claude's titles: a read, a search, a tool with its argument", () => {
    expect(toolRow({ kind: "other", title: "Read: /w/src/a.rs" }, "/w")).toMatchObject({ verb: "read", name: "a.rs", dir: "src" });
    expect(toolRow({ kind: "other", title: "Grep: foo bar" })).toMatchObject({ verb: "searched", name: "foo bar" });
    expect(toolRow({ kind: "other", title: "Skill: superpowers:brainstorming" })).toMatchObject({ verb: "tool", label: "Skill", name: "superpowers:brainstorming" });
  });
  it("keeps a command whole and a plain tool name as it is", () => {
    expect(toolRow({ kind: "command", title: "npm test -- a" })).toMatchObject({ verb: "ran", name: "npm test -- a", dir: "" });
    expect(toolRow({ kind: "other", title: "webSearch" })).toMatchObject({ verb: "tool", label: "", name: "webSearch" });
    expect(toolRow({ kind: "other", title: "subagent spawn" })).toMatchObject({ verb: "tool", label: "", name: "subagent spawn" });
  });
  it("names an edit by its first file and counts the others", () => {
    const r = toolRow({ kind: "file_edit", title: "D:\\p\\src\\a.ts\nD:\\p\\src\\b.ts" }, "D:\\p");
    expect(r).toMatchObject({ verb: "edited", name: "a.ts", dir: "src", more: 1 });
    expect(rowHidesSomething(r)).toBe(true);
  });
  it("shows paths relative to the chat's folder and nothing for a file right in it", () => {
    expect(shortDir("/w/a.rs", "/w")).toBe("");
    expect(shortDir("C:/W/x/a.rs", "c:\\w")).toBe("x");
    expect(shortDir("/other/a.rs", "/w")).toBe("/other");
    expect(shortDir("/a/b/c/d/e/f.rs")).toBe("/a/…/d/e");
  });
  it("lets a line open only when it hides something", () => {
    expect(rowHidesSomething(toolRow({ kind: "command", title: "ls" }))).toBe(false);
    expect(rowHidesSomething(toolRow({ kind: "other", title: "Read: src/a.rs" }))).toBe(false);
    expect(rowHidesSomething(toolRow({ kind: "other", title: "Read: /w/src/a.rs" }, "/w"))).toBe(true);
  });
});

describe("rowsSummary", () => {
  it("is the call itself when there is one", () => {
    expect(rowsSummary([toolRow({ kind: "other", title: "File /C:/u/SKILL.md" })], "vi")).toBe("Đọc SKILL.md");
    expect(rowsSummary([toolRow({ kind: "other", title: "Skill: x" })], "en")).toBe("Skill x");
  });
  it("counts several by what they did", () => {
    const rows = [
      toolRow({ kind: "other", title: "Read: a.rs" }),
      toolRow({ kind: "other", title: "Read: b.rs" }),
      toolRow({ kind: "command", title: "npm test" }),
      toolRow({ kind: "file_edit", title: "a.rs" }),
    ];
    expect(rowsSummary(rows, "en")).toBe("Read 2 files · edited 1 file · ran 1 command");
    expect(rowsSummary(rows, "vi")).toBe("Đọc 2 file · sửa 1 file · chạy 1 lệnh");
    expect(rowsSummary([], "en")).toBe("");
  });
});
