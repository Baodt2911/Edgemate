import { describe, it, expect, vi, afterEach } from "vitest";
import { mount, unmount, flushSync, tick } from "svelte";
import HotkeyField from "./HotkeyField.svelte";

let app: ReturnType<typeof mount> | null = null;
function render(over: Record<string, unknown> = {}) {
  const props = { lang: "vi", label: "Hội thoại mới", value: "Ctrl+N", defaultValue: "Ctrl+N", onsave: vi.fn(async () => null), onrecording: vi.fn(), ...over };
  app = mount(HotkeyField, { target: document.body, props: props as never });
  flushSync();
  return props;
}
const field = () => document.body.querySelector<HTMLButtonElement>("button.hkfield")!;
const press = (o: Record<string, unknown>) => {
  const e = new KeyboardEvent("keydown", { bubbles: true, cancelable: true, ...o });
  document.body.dispatchEvent(e);
  flushSync();
  return e;
};
const flush = async () => { for (let i = 0; i < 3; i++) { await tick(); await Promise.resolve(); } flushSync(); };
afterEach(() => { if (app) unmount(app); app = null; document.body.innerHTML = ""; });

describe("HotkeyField", () => {
  it("click_enters_recording_and_saves_valid_combo", async () => {
    const p = render();
    expect(field().textContent).toBe("Ctrl+N");
    field().click(); flushSync();
    expect(field().textContent).toBe("Nhấn tổ hợp phím…");
    expect(p.onrecording).toHaveBeenLastCalledWith(true);
    press({ code: "ControlLeft", ctrlKey: true }); // a modifier alone keeps waiting
    expect(p.onsave).not.toHaveBeenCalled();
    press({ code: "KeyK", key: "k", ctrlKey: true, altKey: true });
    await flush();
    expect(p.onsave).toHaveBeenCalledWith("Ctrl+Alt+K");
    expect(p.onrecording).toHaveBeenLastCalledWith(false);
    expect(document.body.querySelector(".hkerr")).toBeNull();
  });
  it("escape_cancels_recording_only", () => {
    const p = render();
    field().click(); flushSync();
    const stop = vi.fn();
    window.addEventListener("keydown", stop); // the dock's Esc listener
    const e = press({ code: "Escape", key: "Escape" });
    window.removeEventListener("keydown", stop);
    expect(e.defaultPrevented).toBe(true);
    expect(stop).not.toHaveBeenCalled();
    expect(p.onsave).not.toHaveBeenCalled();
    expect(p.onrecording).toHaveBeenLastCalledWith(false);
    expect(field().textContent).toBe("Ctrl+N");
  });
  it("missing_modifier_shows_invalid_without_calling_rust", () => {
    const p = render();
    field().click(); flushSync();
    press({ code: "KeyN", key: "n" });
    expect(p.onsave).not.toHaveBeenCalled();
    expect(document.body.querySelector(".hkerr")!.textContent).toBe("Cần Ctrl, Alt hoặc Super (trừ phím F1–F24)");
    expect(p.onrecording).toHaveBeenLastCalledWith(false);
  });
  it("duplicate_error_shown_at_the_field", async () => {
    render({ onsave: vi.fn(async () => "duplicate") });
    field().click(); flushSync();
    press({ code: "KeyK", ctrlKey: true });
    await flush();
    expect(document.body.querySelector(".hkerr")!.textContent).toBe("Trùng với phím khác");
  });
  it("taken_error_keeps_old_value", async () => {
    render({ onsave: vi.fn(async () => "taken") });
    field().click(); flushSync();
    press({ code: "KeyK", ctrlKey: true });
    await flush();
    expect(document.body.querySelector(".hkerr")!.textContent).toBe("Phím này đã bị hệ thống hoặc app khác giữ");
    expect(field().textContent).toBe("Ctrl+N");
  });
  it("default_button_saves_default", async () => {
    const p = render({ value: "Ctrl+K" });
    document.body.querySelector<HTMLButtonElement>("button.hkdefault")!.click();
    await flush();
    expect(p.onsave).toHaveBeenCalledWith("Ctrl+N");
  });
  it("default_button_is_hidden_when_value_is_default", () => {
    render();
    expect(document.body.querySelector("button.hkdefault")).toBeNull();
  });
  it("unmounting_while_recording_tells_the_dock_it_stopped", () => {
    const p = render();
    field().click(); flushSync();
    expect(p.onrecording).toHaveBeenLastCalledWith(true);
    unmount(app!); app = null;
    expect(p.onrecording).toHaveBeenLastCalledWith(false);
  });
  it("a_field_not_recording_does_not_report_on_unmount", () => {
    const p = render();
    unmount(app!); app = null;
    expect(p.onrecording).not.toHaveBeenCalled();
  });
  it("controlled_recording_flag_stops_a_field_when_another_starts", () => {
    const p = render({ recording: true });
    expect(field().textContent).toBe("Nhấn tổ hợp phím…");
    unmount(app!); app = null; document.body.innerHTML = "";
    const q = render({ recording: false });
    expect(field().textContent).toBe("Ctrl+N");
    field().click(); flushSync();
    expect(q.onrecording).toHaveBeenLastCalledWith(true);
    void p;
  });
});
