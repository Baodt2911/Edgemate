/** One thing Esc can close: `open()` says whether it is showing, `close()` closes it. */
export type Layer = { open: () => boolean; close: () => void };

/** Esc closes the first open layer (the list is ordered top to bottom) and nothing else.
 *  False: nothing was open, the caller hides the dock. */
export function handleEscape(layers: Layer[]): boolean {
  for (const l of layers) {
    if (l.open()) {
      l.close();
      return true;
    }
  }
  return false;
}
