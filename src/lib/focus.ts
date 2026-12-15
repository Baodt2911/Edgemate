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
    const editor = active instanceof HTMLTextAreaElement || active instanceof HTMLInputElement ? active : null;
    // WebKit reports a focused editor's own caret on one of the editor's ancestors. Removing that
    // one leaves a focused field that takes key presses but inserts nothing, even after focus().
    if (editor && selection.anchorNode.contains(editor)) return;
    const range = editor && root.contains(editor) ? [editor.selectionStart, editor.selectionEnd] as const : null;
    selection.removeAllRanges();
    // WebKit also resets the active textarea when removing a document caret.
    if (editor && range && range[0] !== null && range[1] !== null) editor.setSelectionRange(range[0], range[1]);
  }
}

export function installFocusPolicy(root: HTMLElement): () => void {
  const press = (event: MouseEvent) => {
    if (shouldKeepFocus(event, root)) event.preventDefault();
  };
  root.addEventListener("mousedown", press, true);
  return () => root.removeEventListener("mousedown", press, true);
}
