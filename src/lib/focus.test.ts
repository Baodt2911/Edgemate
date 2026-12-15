import {it, expect, vi} from "vitest"
import {shouldKeepFocus, clearCollapsedCaret} from "./focus"
it("respects selection and native actions", () => {
  const root = document.createElement("div")
  root.innerHTML = '<button><svg></svg></button><input><a href="/">link</a><pre>code</pre><div contenteditable></div>'
  document.body.append(root)
  const press = (sel: string, button = 0) => {
    let keep = false
    root.addEventListener("mousedown", e => { keep = shouldKeepFocus(e, root) }, {once:true})
    root.querySelector(sel)!.dispatchEvent(new MouseEvent("mousedown", {bubbles:true, button}))
    return keep
  }
  expect(press("svg")).toBe(true)
  expect(press("button", 2)).toBe(false)
  for (const sel of ["input","a","pre","[contenteditable]"]) expect(press(sel)).toBe(false)
  const selection = window.getSelection()!
  selection.selectAllChildren(root.querySelector("pre")!)
  clearCollapsedCaret(root)
  expect(selection.toString()).toBe("code")
  selection.removeAllRanges()
  root.remove()
})
it("keeps the caret of a focused editor, or WebKit stops accepting typing", () => {
  const root = document.createElement("div")
  root.innerHTML = "<textarea></textarea><input><p>reply</p>"
  document.body.append(root)
  const removeAllRanges = vi.fn()
  // WebKit reports a focused editor's caret as a collapsed document selection inside the dock.
  const spy = vi.spyOn(window, "getSelection").mockReturnValue(
    { isCollapsed: true, anchorNode: root, removeAllRanges } as unknown as Selection)
  for (const sel of ["textarea", "input"]) {
    root.querySelector<HTMLElement>(sel)!.focus()
    clearCollapsedCaret(root)
    expect(removeAllRanges, sel).not.toHaveBeenCalled()
  }
  ;(document.activeElement as HTMLElement).blur()
  clearCollapsedCaret(root)
  expect(removeAllRanges).toHaveBeenCalledTimes(1)
  spy.mockRestore()
  root.remove()
})
