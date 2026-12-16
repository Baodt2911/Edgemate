import {it, expect} from "vitest"
import {settleStatuses, welcomeAgents} from "./welcome"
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
