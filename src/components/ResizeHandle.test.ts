import { describe, it, expect, vi, afterEach, beforeEach } from "vitest";
import { mount, unmount, flushSync } from "svelte";

const hidden = vi.hoisted(() => ({ fire: null as null | (() => void) }));
vi.mock("$lib/api", () => ({ onDockHidden: (f: () => void) => { hidden.fire = f; return Promise.resolve(() => {}); } }));
const { default: ResizeHandle } = await import("./ResizeHandle.svelte");

const B = { min_width: 320, max_width: 960 };
let app: ReturnType<typeof mount> | null = null;
let onpreview: ReturnType<typeof vi.fn>, oncommit: ReturnType<typeof vi.fn>;
function render(width = 420) {
  onpreview = vi.fn(); oncommit = vi.fn();
  app = mount(ResizeHandle, { target: document.body, props: { lang: "vi", bounds: B, width, onpreview, oncommit } as never });
  flushSync();
  const el = document.body.querySelector<HTMLElement>(".rhandle")!;
  el.setPointerCapture = vi.fn();
  el.releasePointerCapture = vi.fn();
  return el;
}
function fire(el: Element, type: string, o: Record<string, unknown> = {}) {
  const e = new MouseEvent(type, { bubbles: true, cancelable: true, screenX: (o.screenX as number) ?? 0, clientX: (o.clientX as number) ?? 0, clientY: (o.clientY as number) ?? 0 });
  Object.defineProperty(e, "pointerId", { value: 7 });
  el.dispatchEvent(e);
  flushSync();
}
beforeEach(() => { hidden.fire = null; });
afterEach(() => { if (app) unmount(app); app = null; document.body.innerHTML = ""; });

describe("ResizeHandle", () => {
  it("pointerdown_captures_and_uses_screen_x", () => {
    const el = render();
    fire(el, "pointerdown", { screenX: 1500, clientX: 3 });
    expect(el.setPointerCapture).toHaveBeenCalledWith(7);
    // clientX moves the other way and must be ignored: the window itself moves while it is resized
    fire(el, "pointermove", { screenX: 1460, clientX: 3 });
    expect(onpreview).toHaveBeenLastCalledWith(460);
  });
  it("release_commits_once", () => {
    const el = render();
    fire(el, "pointerdown", { screenX: 1500 });
    fire(el, "pointermove", { screenX: 1450 });
    fire(el, "pointerup", { screenX: 1450 });
    fire(el, "lostpointercapture", {});
    expect(oncommit).toHaveBeenCalledTimes(1);
    expect(oncommit).toHaveBeenCalledWith(470);
  });
  it("uses the release position even when the last move was missed", () => {
    const el = render();
    fire(el, "pointerdown", { screenX: 1500 });
    fire(el, "pointermove", { screenX: 1420 });
    fire(el, "pointerup", { screenX: 1050 });
    expect(oncommit).toHaveBeenCalledWith(870);
  });
  it("starts at the actual width and ignores repeated moves beyond the limit", () => {
    const el = render(1200);
    Object.defineProperty(el.parentElement!, "offsetWidth", { value: 960, configurable: true });
    fire(el, "pointerdown", { screenX: 960 });
    fire(el, "pointermove", { screenX: 760 });
    fire(el, "pointermove", { screenX: 600 });
    expect(onpreview).toHaveBeenCalledTimes(1);
    fire(el, "pointerup", { screenX: 1060 });
    expect(oncommit).toHaveBeenCalledWith(860);
    Reflect.deleteProperty(el.parentElement!, "offsetWidth");
  });
  it("pointercancel_commits", () => {
    const el = render();
    fire(el, "pointerdown", { screenX: 1500 });
    fire(el, "pointermove", { screenX: 1440 });
    fire(el, "pointercancel", {});
    expect(oncommit).toHaveBeenCalledWith(480);
  });
  it("lostpointercapture_commits", () => {
    const el = render();
    fire(el, "pointerdown", { screenX: 1500 });
    fire(el, "pointermove", { screenX: 1430 });
    fire(el, "lostpointercapture", {});
    expect(oncommit).toHaveBeenCalledWith(490);
  });
  it("dock_hidden_commits", () => {
    const el = render();
    fire(el, "pointerdown", { screenX: 1500 });
    fire(el, "pointermove", { screenX: 1420 });
    hidden.fire!();
    flushSync();
    expect(oncommit).toHaveBeenCalledWith(500);
    expect(document.body.querySelector(".rlabel")).toBeNull();
  });
  it("tiny_movement_is_a_click_not_a_drag", () => {
    const el = render();
    fire(el, "pointerdown", { screenX: 1500 });
    fire(el, "pointermove", { screenX: 1499 });
    fire(el, "pointerup", { screenX: 1499 });
    expect(onpreview).not.toHaveBeenCalled();
    expect(oncommit).not.toHaveBeenCalled();
  });
  it("double_click_resets_to_420", () => {
    const el = render(600);
    fire(el, "dblclick");
    expect(oncommit).toHaveBeenCalledWith(420);
  });
  it("label_shows_px_while_dragging", () => {
    const el = render();
    expect(document.body.querySelector(".rlabel")).toBeNull();
    fire(el, "pointerdown", { screenX: 1500 });
    fire(el, "pointermove", { screenX: 1460, clientY: 90 });
    expect(document.body.querySelector(".rlabel")!.textContent).toBe("460 px");
    fire(el, "pointerup", { screenX: 1460 });
    expect(document.body.querySelector(".rlabel")).toBeNull();
  });
  it("moves_without_pressing_do_nothing", () => {
    const el = render();
    fire(el, "pointermove", { screenX: 1000 });
    expect(onpreview).not.toHaveBeenCalled();
  });
});
