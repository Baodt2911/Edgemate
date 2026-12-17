import { describe, expect, it } from "vitest";
import { SecondPressGuard } from "./secondPress";

const ev = (type: string, at: number, x = 674, y = 800, o: { button?: number; detail?: number } = {}) =>
  ({ type, timeStamp: at, screenX: x, screenY: y, button: o.button ?? 0, detail: o.detail ?? 1 });
/** A whole press: which of its events are dropped. */
const press = (g: SecondPressGuard, at: number, arms: boolean, x?: number, y?: number) =>
  ["pointerdown", "mousedown", "pointerup", "mouseup", "click", "dblclick"].map((t) => g.drops(ev(t, at, x, y), arms));
const all = (v: boolean) => Array(6).fill(v);

describe("SecondPressGuard", () => {
  it("drops every event of a second press at the same screen point, though WebKit calls it a first click", () => {
    const g = new SecondPressGuard();
    expect(press(g, 1000, true)).toEqual(all(false));
    expect(press(g, 1180, false, 676, 799)).toEqual(all(true));
  });
  it("drops the third press of a triple click too", () => {
    const g = new SecondPressGuard();
    press(g, 1000, true);
    press(g, 1300, false);
    expect(press(g, 1600, false)).toEqual(all(true));
  });
  it("lets a press elsewhere through, and the one after it", () => {
    const g = new SecondPressGuard();
    press(g, 1000, true);
    expect(press(g, 1100, false, 500)).toEqual(all(false));
    expect(press(g, 1200, false)).toEqual(all(false));
  });
  it("lets a later press through", () => {
    const g = new SecondPressGuard();
    press(g, 1000, true);
    expect(press(g, 1501, false)).toEqual(all(false));
  });
  it("never touches a double-click that did not start on a rail button", () => {
    const g = new SecondPressGuard();
    press(g, 1000, false);
    expect(press(g, 1100, false)).toEqual(all(false));
  });
  it("lets a right click and a keyboard click through", () => {
    const g = new SecondPressGuard();
    press(g, 1000, true);
    expect(g.drops(ev("pointerdown", 1100, 674, 800, { button: 2 }), false)).toBe(false);
    press(g, 2000, true);
    press(g, 2100, false);
    expect(g.drops(ev("click", 2200, 0, 0, { detail: 0 }), false)).toBe(false);
  });
  it("after a reset the next press is a fresh one", () => {
    const g = new SecondPressGuard();
    press(g, 1000, true);
    g.reset();
    expect(press(g, 1100, true)).toEqual(all(false));
  });
});
