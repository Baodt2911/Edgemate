import { describe, it, expect, vi } from "vitest";
import { submitDraft, handBack, mergeDraft } from "./draft";
import { token, type Att } from "./attachments";

const att = (id: string): Att => ({ id, path: "/a/" + id, url: "u" + id });

describe("submitDraft", () => {
  it("a refused send keeps the untrimmed text and every image", () => {
    const atts = [att("a")];
    const r = submitDraft("  look " + token(1) + "  ", atts, () => false);
    expect(r).toEqual({ text: "  look " + token(1) + "  ", atts });
  });
  it("an accepted send clears the composer", () => {
    expect(submitDraft("hi", [], () => true)).toEqual({ text: "", atts: [] });
  });
  it("tokens are synced before sending: a deleted token drops its image", () => {
    const send = vi.fn(() => true);
    submitDraft("only text", [att("a")], send);
    expect(send).toHaveBeenCalledWith("only text", []);
  });
  it("the dock gets the marked text (it makes the plain one for the agent)", () => {
    const send = vi.fn(() => true);
    submitDraft("see " + token(1), [att("a")], send);
    expect(send).toHaveBeenCalledWith("see " + token(1), [att("a")]);
  });
  it("a refused send is handed back only to an empty composer", () => {
    expect(handBack({ text: "  ", atts: [] })).toBe(true);
    expect(handBack({ text: "newer", atts: [] })).toBe(false);
    expect(handBack({ text: "", atts: [att("a")] })).toBe(false);
  });
  it("nothing to send leaves everything as it is", () => {
    const send = vi.fn(() => true);
    expect(submitDraft("   ", [], send)).toEqual({ text: "   ", atts: [] });
    expect(send).not.toHaveBeenCalled();
  });
});

describe("mergeDraft", () => {
  it("a refused send goes back before what was typed since, each image with its own token", () => {
    const r = mergeDraft({ text: "A " + token(1), atts: [att("a")] }, { text: "B " + token(1), atts: [att("b")] });
    expect(r).toEqual({ text: "A " + token(1) + "\n\nB " + token(2), atts: [att("a"), att("b")] });
  });
  it("with nothing typed since, the refused send comes back as it was", () => {
    expect(mergeDraft({ text: "A", atts: [] }, { text: " ", atts: [] })).toEqual({ text: "A", atts: [] });
  });
});
