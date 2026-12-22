const controls = (item: HTMLElement): HTMLElement[] => (item.matches("button") ? [item] : [...item.querySelectorAll<HTMLElement>("button")]);
const itemsOf = (list: HTMLElement) => [...list.querySelectorAll<HTMLElement>("[data-chat]")];

/** Call before a list of chats (items marked `data-chat`) is laid out anew: moving or removing the
 *  focused control would drop the focus, which WebKitGTK may not survive. If a control of the list
 *  has the focus, `safeOne` (visible, not part of the change) takes it; the function returned gives it
 *  back, once the list is drawn, to the same control of the same chat (null: that chat is gone, or
 *  the focus went elsewhere meanwhile). Any other focus is left alone. */
export function holdFocus(list: HTMLElement | undefined, safeOne: () => HTMLElement | null | undefined): (() => HTMLElement | null) | null {
  const el = document.activeElement;
  const item = el instanceof HTMLElement && list?.contains(el) ? el.closest<HTMLElement>("[data-chat]") : null;
  const safe = item && safeOne();
  if (!list || !item || !safe) return null;
  const chat = item.dataset.chat, at = controls(item).indexOf(el as HTMLElement);
  safe.focus({ preventScroll: true });
  return () => {
    if (document.activeElement !== safe) return null;
    const again = itemsOf(list).find((x) => x.dataset.chat === chat);
    const control = again ? controls(again)[at] : undefined;
    control?.focus({ preventScroll: true });
    return control ?? null;
  };
}
