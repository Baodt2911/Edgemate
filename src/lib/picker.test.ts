import { describe, it, expect } from "vitest";
import { resolveChoice, effortsFor, chipLabel, canSwitchAgent, imagesAllowed, effortForModel, newerCatalog, acceptCatalog } from "./picker";
import { createChat, userMessage } from "./chatStore";
import type { Catalog } from "./api";

const cat: Catalog = {
  agent: "codex",
  status: "ready",
  fetched_at: 1,
  cwd: "/w",
  commands: [],
  skills: [],
  models: [
    { id: "gpt-a", name: "GPT-A", efforts: ["low", "max"], default_effort: "low", is_default: false, images: true },
    { id: "gpt-b", name: "GPT-B", efforts: ["medium", "high"], default_effort: "medium", is_default: true, images: false },
  ],
};

describe("picker", () => {
  it("saved choice kept when still offered", () => {
    expect(resolveChoice(cat, { model: "gpt-a", effort: "max" })).toEqual({ model: "gpt-a", effort: "max" });
  });
  it("falls back to default model and effort when the saved model vanished", () => {
    expect(resolveChoice(cat, { model: "gone", effort: "max" })).toEqual({ model: "gpt-b", effort: "medium" });
    expect(resolveChoice(cat, null)).toEqual({ model: "gpt-b", effort: "medium" });
  });
  it("an effort the model no longer offers falls back to its default", () => {
    expect(resolveChoice(cat, { model: "gpt-b", effort: "max" })).toEqual({ model: "gpt-b", effort: "medium" });
  });
  it("no models gives no choice", () => {
    expect(resolveChoice({ ...cat, models: [] }, null)).toBeNull();
  });
  it("efforts limited to the model's list", () => {
    expect(effortsFor(cat, "gpt-a")).toEqual(["low", "max"]);
    expect(effortsFor(cat, "nope")).toEqual([]);
  });
  it("chip label shows name and effort", () => {
    expect(chipLabel(cat, { model: "gpt-a", effort: "max" })).toBe("GPT-A · max");
    expect(chipLabel(cat, { model: "gpt-a", effort: null })).toBe("GPT-A");
    expect(chipLabel(cat, null)).toBe("");
  });
  it("switching agent is refused while a turn runs", () => {
    const c = createChat("c");
    expect(canSwitchAgent(c)).toBe(true);
    expect(canSwitchAgent(userMessage(c, "hi"))).toBe(false);
  });
  it("images refused for a text-only model", () => {
    expect(imagesAllowed(cat, { model: "gpt-b", effort: null })).toBe(false);
    expect(imagesAllowed(cat, { model: "gpt-a", effort: null })).toBe(true);
    expect(imagesAllowed(null, null)).toBe(true);
  });
  it("a model whose CLI reports no default effort still gets one (high)", () => {
    const claude = { ...cat, agent: "claude" as const, models: [{ id: "opus", name: "Opus", efforts: ["low", "medium", "high", "max"], default_effort: null, is_default: true, images: true }] };
    expect(resolveChoice(claude, null)).toEqual({ model: "opus", effort: "high" });
    expect(resolveChoice(claude, { model: "opus", effort: null })).toEqual({ model: "opus", effort: "high" });
  });
  it("without high in the list the middle level is used", () => {
    const c = { ...cat, models: [{ id: "m", name: "M", efforts: ["low", "medium", "max"], default_effort: null, is_default: true, images: true }] };
    expect(resolveChoice(c, null)?.effort).toBe("medium");
  });
  it("picking a model always takes that model's default level", () => {
    expect(effortForModel(cat, "gpt-a", "max")).toBe("low");
    expect(effortForModel(cat, "gpt-b", "high")).toBe("medium");
    expect(effortForModel(cat, "gpt-b", null)).toBe("medium");
  });
  it("a late 'loading' answer never replaces a loaded catalog", () => {
    const loading = { ...cat, status: "loading" as const, models: [], fetched_at: 0 };
    expect(newerCatalog(cat, loading)).toBe(cat);
    expect(newerCatalog(loading, cat)).toBe(cat);
    expect(newerCatalog(null, loading)).toBe(loading);
    const fresher = { ...cat, fetched_at: 9 };
    expect(newerCatalog(cat, fresher)).toBe(fresher);
  });
  it("a later sign-out or missing CLI replaces a loaded list", () => {
    const signedOut = { ...cat, status: "signed_out" as const, models: [], fetched_at: 9 };
    expect(newerCatalog({ ...cat, fetched_at: 5 }, signedOut)).toBe(signedOut);
    const missing = { ...cat, status: "not_found" as const, models: [], fetched_at: 9 };
    const loading = { ...cat, status: "loading" as const, models: [], fetched_at: 0 };
    expect(newerCatalog(missing, loading)).toBe(missing);
  });
  it("a catalog for another folder is not taken", () => {
    const other = { ...cat, cwd: "/other", fetched_at: 99 };
    expect(acceptCatalog(cat, other, "/w")).toBe(cat);
    const mine = { ...cat, cwd: "/w", fetched_at: 99 };
    expect(acceptCatalog(cat, mine, "/w")).toBe(mine);
  });
});
