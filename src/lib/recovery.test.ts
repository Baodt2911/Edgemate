import {it, expect} from "vitest"
import {reserve, token, hasPlaces} from "./attachments"
import {packDraft, restoreDraft} from "./recovery"
it("restores only complete owned attachments in token order", async () => {
  const text = token(1) + " " + token(2)
  const held = reserve(text, text.length, 19)
  const packed = packDraft({text: held.text, held:[[19,1]], atts:[
    {id:"a",path:"gone",url:"data:private"}, {id:"b",path:"ok",url:"data:ok"}]})
  expect(JSON.stringify(packed)).not.toContain("data:")
  const r = await restoreDraft(packed, async p => {
    if (p === "gone") throw Error("missing")
    return "data:ok"
  })
  expect(r.incomplete).toBe(true)
  expect(r.draft.atts.map(a => a.id)).toEqual(["b"])
  expect(hasPlaces(r.draft.text)).toBe(false)
  expect(r.draft.text).toContain(token(1))
  expect(r.draft.text).not.toContain(token(2))
})
