import {it, expect} from "vitest"
import {settleStatuses, welcomeAgents, startAgent, startResolved} from "./welcome"
import type {ProviderStatus, AuthStatus, AgentKind} from "./api"

const p = (agent: AgentKind, auth_status: AuthStatus): ProviderStatus => ({agent, auth_status, version: null, plan: null, login: "idle"})

it("a check in progress keeps the last answer, so the screen does not blink while re-reading", () => {
  let known = settleStatuses({}, [p("claude", "not_found"), p("codex", "loading")])
  expect(known).toEqual({claude: "not_found"})
  known = settleStatuses(known, [p("claude", "loading"), p("codex", "not_found"), p("agy", "not_found")])
  expect(known).toEqual({claude: "not_found", codex: "not_found", agy: "not_found"})
  known = settleStatuses(known, [p("claude", "signed_out")])
  expect(known.claude).toBe("signed_out")
})

it("no CLI installed: the welcome lists all three agents", () => {
  expect(welcomeAgents({claude: "not_found", codex: "not_found", agy: "not_found"}, "codex")).toEqual(["claude", "codex", "agy"])
})

it("only the chosen agent missing: just that one", () => {
  expect(welcomeAgents({claude: "signed_in", codex: "not_found", agy: "not_found"}, "codex")).toEqual(["codex"])
  expect(welcomeAgents({claude: "signed_in", codex: "not_found", agy: "not_found"}, "claude")).toEqual([])
})

it("nothing until every agent was read: no welcome flashes at start-up", () => {
  expect(welcomeAgents({}, "claude")).toEqual([])
  expect(welcomeAgents({claude: "not_found", codex: "not_found"}, "agy")).toEqual([])
  // An unknown status is not "missing".
  expect(welcomeAgents({claude: "unknown", codex: "not_found", agy: "not_found"}, "claude")).toEqual([])
})

it("the default agent when it is installed or not read yet", () => {
  expect(startAgent("agy", "claude", { agy: "signed_in" })).toBe("agy")
  expect(startAgent("agy", "claude", {})).toBe("agy")
  expect(startAgent("agy", "claude", { agy: "loading" as never })).toBe("agy")
})
it("a missing default gives way to the last agent if installed, else the first installed in agent order", () => {
  expect(startAgent("agy", "codex", { agy: "not_found", codex: "signed_out", claude: "signed_in" })).toBe("claude")
  expect(startAgent("agy", "codex", { agy: "not_found", codex: "not_found", claude: "unknown" })).toBe("claude")
  expect(startAgent("agy", null, { agy: "not_found", claude: "not_found", codex: "signed_in" })).toBe("codex")
})
it("stays on the default while the others are not known yet, and when nothing is installed", () => {
  expect(startAgent("agy", "claude", { agy: "not_found" })).toBe("agy")
  expect(startAgent("agy", "claude", { agy: "not_found", claude: "not_found", codex: "not_found" })).toBe("agy")
})

it("a signed-in agent beats a signed-out one, for the last agent too", () => {
  expect(startAgent("agy", null, { agy: "not_found", claude: "signed_out", codex: "signed_in" })).toBe("codex")
  expect(startAgent("agy", "claude", { agy: "not_found", claude: "signed_out", codex: "signed_in" })).toBe("codex")
  expect(startAgent("agy", "codex", { agy: "not_found", claude: "signed_in", codex: "signed_in" })).toBe("codex")
  expect(startAgent("agy", null, { agy: "not_found", claude: "signed_out", codex: "unknown" })).toBe("claude")
})
it("the start choice is open until the default is read, and while it is missing until every agent is read", () => {
  expect(startResolved("agy", {})).toBe(false)
  expect(startResolved("agy", { agy: "signed_in" })).toBe(true)
  expect(startResolved("agy", { agy: "not_found" })).toBe(false)
  expect(startResolved("agy", { agy: "not_found", claude: "signed_in" })).toBe(false)
  expect(startResolved("agy", { agy: "not_found", claude: "signed_in", codex: "not_found" })).toBe(true)
})
