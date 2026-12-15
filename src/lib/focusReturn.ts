export function canDismiss(e: KeyboardEvent): boolean {
  return e.key === "Escape" && !e.defaultPrevented && !e.isComposing && e.keyCode !== 229;
}

export function available(target: HTMLElement | null): target is HTMLElement {
  if (!target?.isConnected || target.closest("[hidden],[inert],:disabled")) return false;
  for (let el: HTMLElement | null = target; el; el = el.parentElement) {
    const style = getComputedStyle(el);
    if (style.display === "none" || style.visibility === "hidden") return false;
  }
  return true;
}

export function returnFocus(layer: HTMLElement, target: HTMLElement | null, reason: "dismiss" | "replace" | "hide"): void {
  if (reason === "dismiss" && layer.contains(document.activeElement) && available(target)) {
    target.focus({ preventScroll: true });
  }
}
