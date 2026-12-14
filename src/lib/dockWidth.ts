export interface WidthBounds { min_width: number; max_width: number }

/** The dock width while its left edge is dragged: moving left widens it. `screenX` is the screen
 *  position (the window itself moves while it is resized, so a window-relative x would drift). */
export function widthFromDrag(startWidth: number, startScreenX: number, screenX: number, b: WidthBounds): number {
  const w = Math.round(startWidth + (startScreenX - screenX));
  return Math.min(b.max_width, Math.max(b.min_width, w));
}

/** Double-clicking the edge puts the dock back to this width. */
export const DEFAULT_DOCK_WIDTH = 420;
