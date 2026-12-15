// WebKitGTK can abort in AT-SPI when a click moves a rich document caret.
// Keep mouse activation separate from keyboard focus and native editing.
export function shouldKeepFocus(event: MouseEvent, root: HTMLElement): boolean {
  const target = event.target;
  if (event.button !== 0 || !(target instanceof Element) || !root.contains(target)) return false;
  const action = target.closest(
    'input, textarea, select, label, a, [contenteditable], [data-focus], button, [role="button"], [role="menuitem"], [role="option"]',
  );
  return !!action && root.contains(action) && !action.matches(
    'input, textarea, select, label, a, [contenteditable], [data-focus="native"]',
  );
}

export function clearCollapsedCaret(root: HTMLElement): void {
  const selection = window.getSelection();
  if (selection?.isCollapsed && selection.anchorNode && root.contains(selection.anchorNode)) {
    const active = document.activeElement;
    const editor = active instanceof HTMLTextAreaElement && root.contains(active) ? active : null;
    const range = editor && [editor.selectionStart, editor.selectionEnd] as const;
    selection.removeAllRanges();
    // WebKit also resets the active textarea when removing a document caret.
    if (editor && range && (editor.selectionStart !== range[0] || editor.selectionEnd !== range[1])) {
      editor.setSelectionRange(...range);
    }
  }
}

export function installFocusPolicy(root: HTMLElement): () => void {
  const press = (event: MouseEvent) => {
    if (shouldKeepFocus(event, root)) event.preventDefault();
  };
  root.addEventListener("mousedown", press, true);
  return () => root.removeEventListener("mousedown", press, true);
}
