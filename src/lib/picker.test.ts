import { describe, it, expect } from "vitest";
import { resolveChoice, effortsFor, chipLabel, canSwitchAgent, imagesAllowed } from "./picker";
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
});
