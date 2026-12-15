import { describe, expect, it } from "vitest";
import { mentionFor } from "./mentions";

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
