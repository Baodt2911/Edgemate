import {it, expect} from "vitest"
import {isBrowserShortcut, keepsContextMenu, installBrowserGuards} from "./browserChrome"

const key = (k: string, mods: Partial<KeyboardEventInit> = {}) => new KeyboardEvent("keydown", {key: k, cancelable: true, bubbles: true, ...mods})

it("knows the webview's page shortcuts: reload, print, save, find, source, back and forward", () => {
  for (const e of [key("F5"), key("r", {ctrlKey: true}), key("R", {ctrlKey: true, shiftKey: true}), key("F5", {ctrlKey: true}),
    key("p", {ctrlKey: true}), key("s", {ctrlKey: true}), key("f", {ctrlKey: true}), key("u", {ctrlKey: true}), key("g", {ctrlKey: true}),
    key("r", {metaKey: true}), key("p", {metaKey: true}),
    key("ArrowLeft", {altKey: true}), key("ArrowRight", {altKey: true}), key("BrowserBack"), key("BrowserForward"), key("BrowserRefresh")])
    expect(isBrowserShortcut(e), `${e.key} ctrl=${e.ctrlKey} alt=${e.altKey}`).toBe(true)
})

it("leaves typing and editing keys alone", () => {
  for (const e of [key("r"), key("p"), key("ArrowLeft"), key("ArrowLeft", {ctrlKey: true}), key("ArrowLeft", {shiftKey: true}),
    key("c", {ctrlKey: true}), key("v", {ctrlKey: true}), key("x", {ctrlKey: true}), key("a", {ctrlKey: true}), key("z", {ctrlKey: true}),
    key("Enter"), key("F2"), key("r", {ctrlKey: true, altKey: true})])
    expect(isBrowserShortcut(e), `${e.key} ctrl=${e.ctrlKey} alt=${e.altKey}`).toBe(false)
})

it("keeps the context menu only where it edits or copies: fields and selected text", () => {
  const root = document.createElement("div")
  root.innerHTML = '<textarea></textarea><input><div contenteditable><b>x</b></div><p>reply <i>text</i></p><button>b</button>'
  document.body.append(root)
  const q = (s: string) => root.querySelector(s)!
  expect(keepsContextMenu(q("textarea"))).toBe(true)
  expect(keepsContextMenu(q("input"))).toBe(true)
  expect(keepsContextMenu(q("[contenteditable] b"))).toBe(true)
  expect(keepsContextMenu(q("p i"))).toBe(false)
  expect(keepsContextMenu(q("button"))).toBe(false)
  const sel = window.getSelection()!
  sel.selectAllChildren(q("p"))
  expect(keepsContextMenu(q("p i"))).toBe(true)
  // A selection elsewhere does not open the page menu on another element.
  expect(keepsContextMenu(q("button"))).toBe(false)
  sel.removeAllRanges()
  root.remove()
})

it("in a release build blocks the page menu and the shortcuts, and lets everything through once removed", () => {
  const remove = installBrowserGuards(window, {dev: false})
  const p = document.createElement("p")
  document.body.append(p)
  const menu = new MouseEvent("contextmenu", {bubbles: true, cancelable: true})
  p.dispatchEvent(menu)
  expect(menu.defaultPrevented).toBe(true)
  const reload = key("r", {ctrlKey: true})
  p.dispatchEvent(reload)
  expect(reload.defaultPrevented).toBe(true)
  const typed = key("r")
  p.dispatchEvent(typed)
  expect(typed.defaultPrevented).toBe(false)
  // The mouse's back/forward buttons navigate the webview too.
  const back = new MouseEvent("mouseup", {bubbles: true, cancelable: true, button: 3})
  p.dispatchEvent(back)
  expect(back.defaultPrevented).toBe(true)
  const click = new MouseEvent("mouseup", {bubbles: true, cancelable: true, button: 0})
  p.dispatchEvent(click)
  expect(click.defaultPrevented).toBe(false)
  remove()
  const after = new MouseEvent("contextmenu", {bubbles: true, cancelable: true})
  p.dispatchEvent(after)
  expect(after.defaultPrevented).toBe(false)
  p.remove()
})

it("in a dev build keeps the menu (Inspect) and the reload keys", () => {
  const remove = installBrowserGuards(window, {dev: true})
  const menu = new MouseEvent("contextmenu", {bubbles: true, cancelable: true})
  document.body.dispatchEvent(menu)
  expect(menu.defaultPrevented).toBe(false)
  const reload = key("F5")
  document.body.dispatchEvent(reload)
  expect(reload.defaultPrevented).toBe(false)
  remove()
})
