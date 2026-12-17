// Pressing a button on the collapsed rail opens the dock to the left of it, so the second press of
// a double-click lands on whatever the open dock has at that point (the send button sits where the
// agent icon was). Only the screen position tells that press apart: the page under the pointer
// moved, so WebKit counts it as a new click (detail 1).

/** A little over the usual double-click time of the desktops (400-500 ms). */
export const SECOND_PRESS_MS = 500;
/** How far the hand may slip between the two presses, in screen px. */
export const SECOND_PRESS_SLOP = 6;

type Press = Pick<MouseEvent, "type" | "button" | "detail" | "screenX" | "screenY" | "timeStamp">;

export class SecondPressGuard {
  private last: { x: number; y: number; at: number } | null = null;
  private dropping = false;

  /** Whether this event belongs to a repeated press and must not reach the page. `arms`: the
   *  press is on a rail button, so a repeat of it is to be dropped. */
  drops(e: Press, arms: boolean): boolean {
    // The rest of a press (mousedown, up, click, dblclick) follows its pointerdown. A click from
    // the keyboard has no press and detail 0.
    if (e.type !== "pointerdown") return this.dropping && !(e.type === "click" && e.detail === 0);
    const l = this.last;
    this.dropping = !!l && e.button === 0 && e.timeStamp - l.at <= SECOND_PRESS_MS
      && Math.abs(e.screenX - l.x) <= SECOND_PRESS_SLOP && Math.abs(e.screenY - l.y) <= SECOND_PRESS_SLOP;
    // A dropped press counts too, or the third one of a triple click would get through.
    this.last = this.dropping || (arms && e.button === 0) ? { x: e.screenX, y: e.screenY, at: e.timeStamp } : null;
    return this.dropping;
  }

  /** The dock did not open: the next press on the rail is a retry. */
  reset(): void {
    this.last = null;
    this.dropping = false;
  }
}
