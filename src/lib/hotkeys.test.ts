import { describe, it, expect } from "vitest";
import { isValidSpec, matchesEvent, specFromEvent } from "./hotkeys";

const ev = (o: Partial<Record<"code" | "key" | "ctrlKey" | "altKey" | "metaKey" | "shiftKey", string | boolean>> = {}) =>
  ({ code: "KeyN", ctrlKey: false, altKey: false, metaKey: false, shiftKey: false, ...o }) as never;

describe("hotkeys", () => {
  it("spec_uses_code_not_key", () => {
    // Telex/IBus or Shift can make `key` anything; the physical key is what counts.
    expect(specFromEvent(ev({ code: "KeyN", key: "Đ", ctrlKey: true }))).toBe("Ctrl+N");
    expect(specFromEvent(ev({ code: "Digit5", key: "%", ctrlKey: true, shiftKey: true }))).toBe("Ctrl+Shift+5");
    expect(specFromEvent(ev({ code: "F5" }))).toBe("F5");
    expect(specFromEvent(ev({ code: "Space", altKey: true }))).toBe("Alt+Space");
  });
  it("spec_orders_modifiers", () => {
    expect(specFromEvent(ev({ code: "KeyM", metaKey: true, shiftKey: true, altKey: true, ctrlKey: true }))).toBe("Ctrl+Alt+Shift+Super+M");
  });
  it("modifier_only_gives_null", () => {
    for (const code of ["ControlLeft", "ShiftRight", "AltLeft", "MetaLeft", "OSLeft", "AltGraph"]) expect(specFromEvent(ev({ code, ctrlKey: true }))).toBeNull();
  });
  it("shift_alone_is_invalid", () => {
    expect(isValidSpec("Shift+N")).toBe(false);
    expect(isValidSpec("N")).toBe(false);
    expect(isValidSpec("Ctrl+N")).toBe(true);
    expect(isValidSpec("Ctrl+Shift+M")).toBe(true);
    expect(isValidSpec("Super+Space")).toBe(true);
    expect(isValidSpec("")).toBe(false);
    expect(isValidSpec("Ctrl+")).toBe(false);
    expect(isValidSpec("Ctrl+Alt")).toBe(false);
  });
  it("function_keys_bare_are_valid", () => {
    expect(isValidSpec("F5")).toBe(true);
    expect(isValidSpec("Shift+F12")).toBe(true);
    expect(isValidSpec("F24")).toBe(true);
    expect(isValidSpec("F25")).toBe(false);
    expect(isValidSpec("F0")).toBe(false);
  });
  it("matches_event_ignores_typed_character", () => {
    expect(matchesEvent("Ctrl+N", ev({ code: "KeyN", key: "đ", ctrlKey: true }))).toBe(true);
    expect(matchesEvent("ctrl+n", ev({ code: "KeyN", ctrlKey: true }))).toBe(true);
    expect(matchesEvent("Ctrl+Shift+M", ev({ code: "KeyM", ctrlKey: true, shiftKey: true }))).toBe(true);
    expect(matchesEvent("Ctrl+N", ev({ code: "KeyN", ctrlKey: true, shiftKey: true }))).toBe(false);
    expect(matchesEvent("Ctrl+N", ev({ code: "KeyM", ctrlKey: true }))).toBe(false);
    expect(matchesEvent("Control+Option+N", ev({ code: "KeyN", ctrlKey: true, altKey: true }))).toBe(true);
  });
  it("cmd_spec_matches_the_meta_key", () => {
    expect(matchesEvent("Cmd+N", ev({ code: "KeyN", metaKey: true, ctrlKey: false, altKey: false, shiftKey: false }))).toBe(true);
    expect(matchesEvent("Cmd+N", ev({ code: "KeyN", metaKey: false, ctrlKey: true, altKey: false, shiftKey: false }))).toBe(false);
    expect(matchesEvent("Cmd+Shift+M", ev({ code: "KeyM", metaKey: true, shiftKey: true }))).toBe(true);
  });
});
