import { describe, it, expect } from "vitest";
import { insertImage, syncTokens, removeImage, imagesInOrder, checkImage, MAX_IMAGES, type Att } from "./attachments";

const att = (id: string): Att => ({ id, path: "/a/" + id + ".png", url: "data:" + id });

describe("attachments", () => {
  it("inserts token at caret", () => {
    const r = insertImage("look  here", 5, [], att("a"));
    expect(r.text).toBe("look [Image #1]  here");
    expect(r.caret).toBe(5 + "[Image #1] ".length);
    expect(r.atts.map((a) => a.id)).toEqual(["a"]);
  });
  it("numbers a new image by its position among the others", () => {
    let r = insertImage("", 0, [], att("a"));
    r = insertImage("x " + r.text, 0, r.atts, att("b"));
    expect(r.text).toBe("[Image #1] x [Image #2] ");
    expect(r.atts.map((a) => a.id)).toEqual(["b", "a"]);
  });
  it("deleting a token by hand drops its image and renumbers", () => {
    const atts = [att("a"), att("b")];
    const r = syncTokens("a  b [Image #2]", atts);
    expect(r.text).toBe("a  b [Image #1]");
    expect(r.atts.map((a) => a.id)).toEqual(["b"]);
  });
  it("removing image 1 removes its token and renumbers", () => {
    const r = removeImage("a [Image #1] b [Image #2]", [att("a"), att("b")], "a");
    expect(r.text).toBe("a  b [Image #1]");
    expect(r.atts.map((a) => a.id)).toEqual(["b"]);
  });
  it("a duplicated token is dropped, the first one kept", () => {
    const r = syncTokens("[Image #1] and [Image #1]", [att("a")]);
    expect(r.text).toBe("[Image #1] and ");
    expect(r.atts.map((a) => a.id)).toEqual(["a"]);
  });
  it("a typed token with no image stays plain text", () => {
    const r = syncTokens("see [Image #7]", [att("a")]);
    expect(r.text).toBe("see [Image #7]");
    expect(r.atts).toEqual([]);
  });
  it("images are sent in token order", () => {
    const r = syncTokens("[Image #2] then [Image #1]", [att("a"), att("b")]);
    expect(r.text).toBe("[Image #1] then [Image #2]");
    expect(imagesInOrder(r.atts)).toEqual(["/a/b.png", "/a/a.png"]);
  });
  it("at most 10 images", () => {
    let r = { text: "", caret: 0, atts: [] as Att[] };
    for (let i = 0; i < MAX_IMAGES + 2; i++) r = insertImage(r.text, r.caret, r.atts, att("i" + i));
    expect(r.atts.length).toBe(MAX_IMAGES);
    expect((r.text.match(/\[Image #/g) ?? []).length).toBe(MAX_IMAGES);
  });
  it("checks type and size before upload", () => {
    expect(checkImage("image/png", 1000)).toBeNull();
    expect(checkImage("image/svg+xml", 10)).toBe("unsupported");
    expect(checkImage("image/jpeg", 5 * 1024 * 1024 + 1)).toBe("too_large");
  });
});
