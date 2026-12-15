import { describe, expect, it } from "vitest";
import { insertMentions, mentionFor } from "./mentions";

describe("mentionFor", () => {
  it("is relative inside the working folder and absolute outside", () => {
    expect(mentionFor("/w/src/a.rs", "/w", false)).toBe("@src/a.rs");
    expect(mentionFor("/w/src", "/w", true)).toBe("@src/");
    expect(mentionFor("/etc/hosts", "/w", false)).toBe("@/etc/hosts");
    expect(mentionFor("/work/x", "/w", false)).toBe("@/work/x");
  });
  it("is the whole path when no folder is known, and keeps one slash on folders", () => {
    expect(mentionFor("/a/b", "", true)).toBe("@/a/b/");
    expect(mentionFor("/a/b/", "/a", true)).toBe("@b/");
  });
  it("quotes a path with spaces", () => {
    expect(mentionFor("/w/my notes/a b.txt", "/w", false)).toBe('@"my notes/a b.txt"');
  });
});

describe("insertMentions", () => {
  it("puts them at the caret, apart from the words around", () => {
    expect(insertMentions("see  now", 4, ["@a", "@b/"])).toEqual({ text: "see @a @b/  now", caret: 11 });
  });
  it("adds a space before when the caret follows a word, and none at the start", () => {
    expect(insertMentions("see", 3, ["@a"])).toEqual({ text: "see @a ", caret: 7 });
    expect(insertMentions("", 0, ["@a"])).toEqual({ text: "@a ", caret: 3 });
  });
  it("does nothing without mentions", () => {
    expect(insertMentions("x", 1, [])).toEqual({ text: "x", caret: 1 });
  });
});
