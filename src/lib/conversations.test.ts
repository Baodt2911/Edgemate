import { describe, it, expect } from "vitest";
import { createEntries, createTitles, cutName, upsertSummary, removeSummary, createDrafts, relativeTime } from "./conversations";
import type { ConvSummary } from "./api";

const s = (id: string, updated_at: number, extra: Partial<ConvSummary> = {}): ConvSummary => ({ id, title: id, updated_at, agent: "codex", running: false, unread: false, ...extra });

describe("conversation list", () => {
  it("upsert keeps newest first and replaces an entry", () => {
    let l = upsertSummary([], s("a", 1));
    l = upsertSummary(l, s("b", 3));
    l = upsertSummary(l, s("c", 2));
    expect(l.map((x) => x.id)).toEqual(["b", "c", "a"]);
    l = upsertSummary(l, s("a", 5, { running: true }));
    expect(l.map((x) => x.id)).toEqual(["a", "b", "c"]);
    expect(l[0].running).toBe(true);
    expect(l.length).toBe(3);
  });
  it("entries of the same time keep the order Rust lists them in", () => {
    const l = [s("b", 1), s("a", 1)];
    expect(upsertSummary(l, s("a", 1, { title: "new" })).map((x) => x.id)).toEqual(["b", "a"]);
  });
  it("an entry read before a rename never brings the old name back", () => {
    const fresh = createTitles();
    expect(fresh(s("a", 1, { title: "", title_rev: 0 })).title).toBe("");
    expect(fresh(s("a", 1, { title: "auto", title_rev: 0 })).title).toBe("auto");
    expect(fresh(s("a", 1, { title: "mine", title_rev: 1 })).title).toBe("mine");
    expect(fresh(s("a", 2, { title: "auto", title_rev: 0, running: true }))).toMatchObject({ title: "mine", title_rev: 1, running: true, updated_at: 2 });
    expect(fresh(s("b", 1, { title: "other", title_rev: 0 })).title).toBe("other");
  });
  it("of two entries of a chat the later read one counts, whichever arrives last", () => {
    const e = createEntries();
    const running = s("a", 1, { running: true, rev: 5 });
    expect(e.newest(running)).toBe(running);
    expect(e.newest(s("a", 9, { rev: 4 }))).toBe(running);
    const ended = s("a", 1, { rev: 6 }); // the same millisecond
    expect(e.newest(ended)).toBe(ended);
    e.deleted("a", 8);
    expect(e.newest(s("a", 9, { rev: 7 }))).toBeNull();
    const again = s("a", 1, { rev: 9 });
    expect(e.newest(again)).toBe(again);
    expect(e.newest(s("b", 1, { rev: 1 }))).not.toBeNull();
  });
  it("a name is cut by characters, not by UTF-16 units", () => {
    expect([...cutName("😀".repeat(70))].length).toBe(60);
  });
  it("remove takes one entry, or all with *", () => {
    const l = [s("a", 2), s("b", 1)];
    expect(removeSummary(l, "a").map((x) => x.id)).toEqual(["b"]);
    expect(removeSummary(l, "*")).toEqual([]);
  });
});

describe("drafts", () => {
  it("drafts are per conversation", () => {
    const d = createDrafts();
    d.set("c1", { text: "one", atts: [] });
    d.set("c2", { text: "two", atts: [] });
    expect(d.get("c1").text).toBe("one");
    expect(d.get("c2").text).toBe("two");
    expect(d.get("c3")).toEqual({ text: "", atts: [] });
    d.set("c1", { text: "", atts: [] });
    expect(d.get("c1").text).toBe("");
  });
});

describe("relative time", () => {
  const now = Date.UTC(2026, 11, 14, 12, 0, 0);
  it("vi and en", () => {
    expect(relativeTime(now - 20_000, now, "vi")).toBe("vừa xong");
    expect(relativeTime(now - 5 * 60_000, now, "vi")).toBe("5 phút");
    expect(relativeTime(now - 3 * 3600_000, now, "en")).toBe("3 h");
    expect(relativeTime(now - 26 * 3600_000, now, "vi")).toBe("hôm qua");
    expect(relativeTime(now - 26 * 3600_000, now, "en")).toBe("yesterday");
    expect(relativeTime(now - 4 * 86400_000, now, "en")).toBe("4 d");
    expect(relativeTime(now - 40 * 86400_000, now, "vi")).toMatch(/\d/);
  });
});

import { placeInDrafts } from "./conversations";
import { reserve } from "./attachments";

describe("images finishing after the user left their chat", () => {
  it("land in the draft that holds their place", () => {
    const d = createDrafts();
    const r = reserve("look ", 5, 7);
    d.set("c1", { text: r.text, atts: [] });
    d.set("c2", { text: "other", atts: [] });
    expect(placeInDrafts(d, 7, [{ id: "a", path: "/p.png", url: "u" }])).toBe("c1");
    expect(d.get("c1").atts.map((a) => a.id)).toEqual(["a"]);
    expect(placeInDrafts(d, 99, [])).toBe(null);
  });
  it("mentions of a folder dropped in a chat the user left go into that chat's draft", () => {
    const d = createDrafts();
    const r = reserve("look ", 5, 8);
    d.set("c1", { text: r.text, atts: [] });
    d.set("c2", { text: "other", atts: [] });
    expect(placeInDrafts(d, 8, [], ["@src/"])).toBe("c1");
    expect(d.get("c1").text).toBe("look @src/ ");
    expect(d.get("c2").text).toBe("other");
  });
});

import { groupByDay } from "./conversations";
describe("groupByDay", () => {
  const noon = new Date(2026, 11, 15, 12).getTime();
  const at = (days: number, hour = 9) => new Date(2026, 11, 15 - days, hour).getTime();
  it("splits by calendar day, newest group first, keeping order inside a group", () => {
    const list = [s("a", at(0)), s("b", at(0, 1)), s("c", at(1, 23)), s("d", at(3)), s("e", at(20))];
    expect(groupByDay(list, noon).map((g) => [g.key, g.items.map((x) => x.id)])).toEqual([
      ["today", ["a", "b"]], ["yesterday", ["c"]], ["week", ["d"]], ["older", ["e"]],
    ]);
  });
  it("omits empty groups", () => {
    expect(groupByDay([s("a", at(0))], noon).map((g) => g.key)).toEqual(["today"]);
    expect(groupByDay([], noon)).toEqual([]);
  });
});
