import { describe, it, expect } from "vitest";
import { insertImage, syncTokens, removeImage, imagesInOrder, checkImage, plainText, token, reserve, fill, splitTokens, MAX_IMAGES, type Att } from "./attachments";

const ZW = String.fromCharCode(0x200b);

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
  it("a draft handed back keeps a typed [Image #1] as text and the real token as the image", () => {
    // The raw draft (with its markers) is what comes back after Busy: nothing is re-marked.
    const raw = "[Image #1] then " + T(1);
    const back = syncTokens(raw, [att("a")]);
    expect(back.text).toBe(raw);
    expect(back.atts.map((a) => a.id)).toEqual(["a"]);
    expect(plainText(back.text)).toBe("[Image #1] then [Image #1]");
  });
  it("zero-width characters the user typed are sent as they are", () => {
    expect(plainText("a" + ZW + "b " + T(1))).toBe("a" + ZW + "b [Image #1]");
  });
  it("a marked token whose image is gone becomes plain text and cannot take a later image", () => {
    const r = syncTokens("see " + T(2), [att("a")]);
    expect(r.text).toBe("see [Image #2]");
    const later = insertImage(r.text, r.text.length, r.atts, att("b"));
    expect(later.atts.map((a) => a.id)).toEqual(["b"]);
    expect(later.text).toBe("see [Image #2]" + T(1) + " ");
    expect(syncTokens(later.text, later.atts).atts.map((a) => a.id)).toEqual(["b"]);
  });
  it("only marked tokens show as image previews", () => {
    const parts = splitTokens("[Image #1] and " + T(1), ["u1"]);
    expect(parts).toEqual([{ text: "[Image #1] and " }, { text: "[Image #1]", img: "u1" }, { text: "" }]);
  });
  it("a reserved slot takes its images where the gesture happened, whatever order they arrive", () => {
    let s = reserve("ab", 1, 1);           // paste A at 1
    s = reserve(s.text, s.text.length, 2); // drop B at the end
    let st = { text: s.text, atts: [] as Att[] };
    const b = fill(st.text, st.atts, 2, [att("b1"), att("b2")])!; // B finishes first
    st = { text: b.text, atts: b.atts };
    const a = fill(st.text, st.atts, 1, [att("a")])!;
    expect(a.atts.map((x) => x.id)).toEqual(["a", "b1", "b2"]);
    expect(a.text).toBe("a" + T(1) + " b" + T(2) + " " + T(3) + " ");
  });
  it("a slot the user deleted takes nothing", () => {
    const s = reserve("", 0, 7);
    expect(fill("typed over", [], 7, [att("a")])).toBeNull();
    expect(fill(s.text, [], 7, [])!.text).toBe("");
  });
  it("mentions take the slot after the images, apart from the words around it", () => {
    const s = reserve("see now", 3, 4); // "see" + slot + " now"
    const f = fill(s.text, [], 4, [att("a")], ["@src/", "@a.txt"])!;
    expect(f.text).toBe("see" + T(1) + " @src/ @a.txt  now");
    const g = fill(reserve("see", 3, 5).text, [], 5, [], ["@x"])!;
    expect(g.text).toBe("see @x ");
    expect(g.end).toBe(7);
  });
  it("a slot of mentions only (no image room) still works and keeps the caret after them", () => {
    const s = reserve("a", 1, 9);
    const f = fill(s.text, [], 9, [], ["@d/"])!;
    expect(f.text).toBe("a @d/ ");
    expect(f.end).toBe(6);
  });
  it("the caret after a slot moves with what replaced it", () => {
    const s = reserve("xy", 1, 3);
    const f = fill(s.text, [], 3, [att("a")])!;
    expect(f.at).toBe(1);
    expect(f.delta).toBe(f.text.length - s.text.length);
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
