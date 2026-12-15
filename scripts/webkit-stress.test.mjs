import test from "node:test"
import assert from "node:assert/strict"
import { verifyCounts } from "./webkit-stress.js"
test("all expected visible completions are required", () => {
  const expected = {switches:100,popups:100,previews:50,visibility:100}
  assert.doesNotThrow(() => verifyCounts(expected))
  for (const k of Object.keys(expected)) {
    assert.throws(() => verifyCounts({...expected,[k]:expected[k]-1}))
  }
  assert.throws(() => verifyCounts({...expected,visibility:NaN}))
})
