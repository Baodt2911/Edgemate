import {it, expect} from "vitest"
import {canDismiss, returnFocus} from "./focusReturn"
it("does not dismiss during IME or steal focus on replace", () => {
  expect(canDismiss(new KeyboardEvent("keydown",{key:"Escape",isComposing:true}))).toBe(false)
  expect(canDismiss(new KeyboardEvent("keydown",{key:"Escape"}))).toBe(true)
  const layer = document.createElement("div"), field = document.createElement("input"), box = document.createElement("textarea")
  layer.append(field)
  document.body.append(layer,box)
  field.focus()
  for (const reason of ["replace","hide"] as const) {
    returnFocus(layer,box,reason)
    expect(document.activeElement).toBe(field)
  }
  returnFocus(layer,box,"dismiss")
  expect(document.activeElement).toBe(box)
  field.focus()
  returnFocus(layer,box,"hide")
  expect(document.activeElement).toBe(field)
  layer.remove()
  box.remove()
})
