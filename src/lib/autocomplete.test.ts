import { describe, it, expect } from "vitest";
import { trigger, rank, accept, skillRefs, acceptAt } from "./autocomplete";

describe("autocomplete", () => {
  it("trigger only at start or after space", () => {
    expect(trigger("/rev", 4)).toEqual({ char: "/", query: "rev", start: 0 });
    expect(trigger("hi @src/do", 10)).toEqual({ char: "@", query: "src/do", start: 3 });
    expect(trigger("use $dep", 8)).toEqual({ char: "$", query: "dep", start: 4 });
    expect(trigger("a\n/x", 4)).toEqual({ char: "/", query: "x", start: 2 });
  });
  it("no trigger inside a word (email@host)", () => {
    expect(trigger("email@host", 10)).toBeNull();
    expect(trigger("path/to", 7)).toBeNull();
    expect(trigger("/done now", 9)).toBeNull();
  });
  it("trigger reads up to the caret only", () => {
    expect(trigger("/review later", 3)).toEqual({ char: "/", query: "re", start: 0 });
  });
  it("rank puts prefix matches first", () => {
    const items = [{ name: "preview" }, { name: "review" }, { name: "ref-view" }, { name: "deploy" }];
    expect(rank(items, "rev").map((i) => i.name)).toEqual(["review", "preview", "ref-view"]);
    expect(rank(items, "").length).toBe(4);
  });
  it("accept replaces the query and adds a space", () => {
    const t = trigger("hi /rev there", 7)!;
    expect(accept("hi /rev there", 7, t, "/review")).toEqual({ text: "hi /review  there", caret: 11 });
  });
  it("skills found in text map to refs", () => {
    const skills = [{ name: "deploy", description: "", path: "/s/d" }, { name: "lint", description: "", path: "/s/l" }];
    expect(skillRefs("run $deploy then $deploy and a$lint", skills)).toEqual([{ name: "deploy", path: "/s/d" }]);
  });
  it("accepting re-reads the trigger at the caret", () => {
    // The caret moved away from "/re" to the end of the text: nothing may be replaced.
    expect(acceptAt("/re and more text", 17, "/", "/review")).toBeNull();
    expect(acceptAt("/re and more", 3, "/", "/review")).toEqual({ text: "/review  and more", caret: 8 });
    expect(acceptAt("hi $de", 6, "/", "/review")).toBeNull();
  });
});

import { edgemateCommands } from "./autocomplete";
describe("edgemate commands", () => {
  it("offers resume next to new, model and clear", () => {
    expect([...edgemateCommands]).toEqual(["new", "model", "clear", "resume"]);
  });
});
