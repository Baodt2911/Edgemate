import { describe, it, expect } from "vitest";
import { insertImage, syncTokens, removeImage, imagesInOrder, checkImage, plainText, markTokens, token, MAX_IMAGES, type Att } from "./attachments";

const att = (id: string): Att => ({ id, path: "/a/" + id + ".png", url: "data:" + id });
const T = token;

describe("attachments", () => {
  it("inserts token at caret", () => {
    const r = insertImage("look  here", 5, [], att("a"));
    expect(r.text).toBe("look " + T(1) + "  here");
    expect(r.caret).toBe(5 + T(1).length + 1);
    expect(r.atts.map((a) => a.id)).toEqual(["a"]);
  });
  it("numbers a new image by its position among the others", () => {
    let r = insertImage("", 0, [], att("a"));
    r = insertImage("x " + r.text, 0, r.atts, att("b"));
    expect(r.text).toBe(T(1) + " x " + T(2) + " ");
    expect(r.atts.map((a) => a.id)).toEqual(["b", "a"]);
  });
  it("deleting a token by hand drops its image and renumbers", () => {
    const r = syncTokens("a  b " + T(2), [att("a"), att("b")]);
    expect(r.text).toBe("a  b " + T(1));
    expect(r.atts.map((a) => a.id)).toEqual(["b"]);
  });
  it("removing image 1 removes its token and renumbers", () => {
    const r = removeImage("a " + T(1) + " b " + T(2), [att("a"), att("b")], "a");
    expect(r.text).toBe("a  b " + T(1));
    expect(r.atts.map((a) => a.id)).toEqual(["b"]);
  });
  it("a duplicated token is dropped, the first one kept", () => {
    const r = syncTokens(T(1) + " and " + T(1), [att("a")]);
    expect(r.text).toBe(T(1) + " and ");
    expect(r.atts.map((a) => a.id)).toEqual(["a"]);
  });
  it("a typed [Image #n] is plain text and never takes an image", () => {
    const r = syncTokens("see [Image #1]", [att("a")]);
    expect(r.text).toBe("see [Image #1]");
    expect(r.atts).toEqual([]);
  });
  it("a typed [Image #1] does not capture a later paste", () => {
    const r = insertImage("[Image #1] ", 11, [], att("a"));
    expect(r.atts.map((a) => a.id)).toEqual(["a"]);
    const again = syncTokens(r.text, r.atts);
    expect(again.atts.map((a) => a.id)).toEqual(["a"]);
    expect(plainText(again.text)).toBe("[Image #1] [Image #1] ");
  });
  it("images are sent in token order", () => {
    const r = syncTokens(T(2) + " then " + T(1), [att("a"), att("b")]);
    expect(r.text).toBe(T(1) + " then " + T(2));
    expect(imagesInOrder(r.atts)).toEqual(["/a/b.png", "/a/a.png"]);
  });
  it("the text sent to the agent has no hidden markers", () => {
    expect(plainText("a " + T(1))).toBe("a [Image #1]");
  });
  it("a draft handed back after a refused send gets its images again", () => {
    const back = markTokens("see [Image #1] and [Image #3]", 2);
    expect(back).toBe("see " + token(1) + " and [Image #3]");
    expect(syncTokens(back, [att("a"), att("b")]).atts.map((a) => a.id)).toEqual(["a"]);
  });
  it("at most 10 images", () => {
    let r = { text: "", caret: 0, atts: [] as Att[] };
    for (let i = 0; i < MAX_IMAGES + 2; i++) r = insertImage(r.text, r.caret, r.atts, att("i" + i));
    expect(r.atts.length).toBe(MAX_IMAGES);
    expect((plainText(r.text).match(/\[Image #/g) ?? []).length).toBe(MAX_IMAGES);
  });
  it("checks type and size before upload", () => {
    expect(checkImage("image/png", 1000)).toBeNull();
    expect(checkImage("image/svg+xml", 10)).toBe("unsupported");
    expect(checkImage("image/jpeg", 5 * 1024 * 1024 + 1)).toBe("too_large");
  });
});
