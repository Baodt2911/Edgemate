export const MIN_LINES = 2;
export const MAX_LINES = 5;

/** Height for the composer textarea: grows with its content from 2 to 5 lines, then scrolls. */
export function composerHeight(contentHeight: number, lineHeight: number, padY: number, empty = false): { height: number; scroll: boolean } {
  const min = lineHeight * MIN_LINES + padY;
  // Empty: the placeholder may wrap (or the window may not be laid out yet); stay at two lines.
  if (empty) return { height: min, scroll: false };
  const max = lineHeight * MAX_LINES + padY;
  return { height: Math.min(Math.max(contentHeight, min), max), scroll: contentHeight > max };
}
