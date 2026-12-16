import {it, expect, vi} from "vitest"
import {isBrowserShortcut, keepsContextMenu, installBrowserGuards, isMac} from "./browserChrome"

const key = (k: string, mods: Partial<KeyboardEventInit> = {}) => new KeyboardEvent("keydown", {key: k, cancelable: true, bubbles: true, ...mods})
const show = (e: KeyboardEvent) => `${e.key} ctrl=${e.ctrlKey} meta=${e.metaKey} alt=${e.altKey} shift=${e.shiftKey} composing=${e.isComposing} code=${e.keyCode}`

it("Windows/Linux: knows the webview's page shortcuts: reload, print, save, find, source, back and forward", () => {
  for (const e of [key("F5"), key("F5", {ctrlKey: true}), key("F5", {shiftKey: true}), key("F3"), key("F3", {shiftKey: true}),
    key("r", {ctrlKey: true}), key("R", {ctrlKey: true, shiftKey: true}),
    key("p", {ctrlKey: true}), key("s", {ctrlKey: true}), key("f", {ctrlKey: true}), key("u", {ctrlKey: true}), key("g", {ctrlKey: true}),
    key("ArrowLeft", {altKey: true}), key("ArrowRight", {altKey: true}), key("BrowserBack"), key("BrowserForward"), key("BrowserRefresh")])
    expect(isBrowserShortcut(e, false), show(e)).toBe(true)
})

it("Windows/Linux: leaves typing, editing and other chords alone", () => {
  for (const e of [key("r"), key("p"), key("ArrowLeft"), key("ArrowLeft", {ctrlKey: true}), key("ArrowLeft", {shiftKey: true}),
    key("ArrowLeft", {altKey: true, shiftKey: true}), key("c", {ctrlKey: true}), key("v", {ctrlKey: true}), key("x", {ctrlKey: true}),
    key("a", {ctrlKey: true}), key("z", {ctrlKey: true}), key("Enter"), key("F2"), key("r", {ctrlKey: true, altKey: true}),
    key("f", {ctrlKey: true, shiftKey: true}), key("p", {ctrlKey: true, shiftKey: true}), key("r", {metaKey: true}), key("r", {ctrlKey: true, metaKey: true})])
    expect(isBrowserShortcut(e, false), show(e)).toBe(false)
})

it("macOS: Command page shortcuts are blocked; Control and Option keep moving the caret", () => {
  for (const e of [key("r", {metaKey: true}), key("R", {metaKey: true, shiftKey: true}), key("p", {metaKey: true}), key("f", {metaKey: true}), key("F5")])
    expect(isBrowserShortcut(e, true), show(e)).toBe(true)
  for (const e of [key("f", {ctrlKey: true}), key("p", {ctrlKey: true}), key("r", {ctrlKey: true}),
    key("ArrowLeft", {altKey: true}), key("ArrowRight", {altKey: true}), key("ArrowLeft", {altKey: true, shiftKey: true}),
    key("c", {metaKey: true}), key("v", {metaKey: true})])
    expect(isBrowserShortcut(e, true), show(e)).toBe(false)
})

it("leaves every key to an IME while it composes, by either flag", () => {
  for (const mods of [{isComposing: true}, {keyCode: 229}] as Partial<KeyboardEventInit>[])
    for (const e of [key("F5", mods), key("g", {ctrlKey: true, ...mods}), key("ArrowLeft", {altKey: true, ...mods})])
      expect(isBrowserShortcut(e, false), show(e)).toBe(false)
})

it("tells macOS from the user agent", () => {
  expect(isMac({userAgent: "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15"})).toBe(true)
  expect(isMac({userAgent: "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Edg/140"})).toBe(false)
  expect(isMac({userAgent: "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15"})).toBe(false)
})

const menuAt = (target: Element, button: number, x = 0, y = 0) => ({target, button, clientX: x, clientY: y})

it("keeps the context menu in fields, but not in a contenteditable=false island", () => {
  const root = document.createElement("div")
  root.innerHTML = '<textarea></textarea><input><div contenteditable><b>x</b><span contenteditable="false"><i>chip</i></span></div><p>reply</p><button>b</button>'
  document.body.append(root)
  const q = (s: string) => root.querySelector(s)!
  expect(keepsContextMenu(menuAt(q("textarea"), 2))).toBe(true)
  expect(keepsContextMenu(menuAt(q("input"), 2))).toBe(true)
  expect(keepsContextMenu(menuAt(q("[contenteditable] b"), 2))).toBe(true)
  expect(keepsContextMenu(menuAt(q("[contenteditable='false'] i"), 2))).toBe(false)
  expect(keepsContextMenu(menuAt(q("p"), 2))).toBe(false)
  expect(keepsContextMenu(menuAt(q("button"), 2))).toBe(false)
  root.remove()
})

it("keeps the context menu on selected text: a right-click on it, or the menu key with it selected", () => {
  const root = document.createElement("div")
  root.innerHTML = "<p>one <i>two</i> three</p><button>b</button>"
  document.body.append(root)
  const p = root.querySelector("p")!, i = root.querySelector("i")!
  const sel = window.getSelection()!
  const range = document.createRange()
  range.selectNodeContents(i)
  sel.removeAllRanges()
  sel.addRange(range)
  // jsdom has no layout: the selected word sits at x 40..70, y 0..16.
  const proto = Range.prototype as {getClientRects?: () => unknown}
  const had = "getClientRects" in proto
  if (!had) proto.getClientRects = () => []
  const rects = vi.spyOn(proto as {getClientRects: () => unknown}, "getClientRects").mockReturnValue(
    [{left: 40, right: 70, top: 0, bottom: 16}])
  expect(keepsContextMenu(menuAt(i, 2, 50, 8))).toBe(true)
  // Blank space in the same paragraph, away from the selected word.
  expect(keepsContextMenu(menuAt(p, 2, 200, 8))).toBe(false)
  expect(keepsContextMenu(menuAt(root.querySelector("button")!, 2, 300, 40))).toBe(false)
  // The menu key opens it with no pointer: it is for the selection under the focused element.
  expect(keepsContextMenu(menuAt(p, 0))).toBe(true)
  expect(keepsContextMenu(menuAt(root.querySelector("button")!, 0))).toBe(false)
  rects.mockRestore()
  if (!had) delete proto.getClientRects
  sel.removeAllRanges()
  root.remove()
})

it("in a release build blocks the page menu, the shortcuts and mouse Back/Forward, and nothing once removed", () => {
  const remove = installBrowserGuards(window, {dev: false, mac: false})
  const p = document.createElement("p")
  document.body.append(p)
  const fire = (e: Event) => { p.dispatchEvent(e); return e.defaultPrevented }
  const mouse = (type: string, button: number) => new MouseEvent(type, {bubbles: true, cancelable: true, button})
  expect(fire(mouse("contextmenu", 2))).toBe(true)
  expect(fire(key("r", {ctrlKey: true}))).toBe(true)
  expect(fire(key("r"))).toBe(false)
  for (const type of ["mousedown", "mouseup", "auxclick"]) {
    expect(fire(mouse(type, 3)), type).toBe(true)
    expect(fire(mouse(type, 4)), type).toBe(true)
    expect(fire(mouse(type, 0)), type).toBe(false)
  }
  remove()
  expect(fire(mouse("contextmenu", 2))).toBe(false)
  expect(fire(key("F5"))).toBe(false)
  for (const type of ["mousedown", "mouseup", "auxclick"]) expect(fire(mouse(type, 3)), type).toBe(false)
  p.remove()
})

it("on macOS the installed guard lets Option+Left move the caret and blocks Command+R", () => {
  const remove = installBrowserGuards(window, {dev: false, mac: true})
  const ta = document.createElement("textarea")
  document.body.append(ta)
  const word = key("ArrowLeft", {altKey: true})
  ta.dispatchEvent(word)
  expect(word.defaultPrevented).toBe(false)
  const reload = key("r", {metaKey: true})
  ta.dispatchEvent(reload)
  expect(reload.defaultPrevented).toBe(true)
  remove()
  ta.remove()
})

it("a hotkey bound to a blocked key still runs when its handler was added first", () => {
  let ran = false
  const hot = (e: KeyboardEvent) => { if (!e.defaultPrevented && e.key === "F5") { ran = true; e.preventDefault() } }
  window.addEventListener("keydown", hot)
  const remove = installBrowserGuards(window, {dev: false, mac: false})
  const e = key("F5")
  document.body.dispatchEvent(e)
  expect(ran).toBe(true)
  expect(e.defaultPrevented).toBe(true)
  remove()
  window.removeEventListener("keydown", hot)
})

it("in a dev build keeps the menu (Inspect) and the reload keys", () => {
  const remove = installBrowserGuards(window, {dev: true, mac: false})
  const menu = new MouseEvent("contextmenu", {bubbles: true, cancelable: true})
  document.body.dispatchEvent(menu)
  expect(menu.defaultPrevented).toBe(false)
  const reload = key("F5")
  document.body.dispatchEvent(reload)
  expect(reload.defaultPrevented).toBe(false)
  remove()
})
