import type { AgentKind, AuthStatus, ProviderStatus } from "./api";
import { AGENTS } from "./agents";

export type Known = Partial<Record<AgentKind, AuthStatus>>;

/** The last settled status of each agent: a read in progress ("loading") keeps the previous one,
 *  so "Check again" does not hide and re-show the welcome (and the button the user just pressed). */
export function settleStatuses(prev: Known, list: ProviderStatus[]): Known {
  const next: Known = { ...prev };
  for (const s of list) if (s.auth_status !== "loading") next[s.agent] = s.auth_status;
  return next;
}

/** Agents the empty chat offers to install: all of them when no CLI is on this machine (first
 *  launch), else the chosen agent when only its CLI is missing, else none. */
export function welcomeAgents(known: Known, agent: AgentKind): AgentKind[] {
  const all = AGENTS.map((a) => a.kind);
  if (all.every((k) => known[k] === "not_found")) return all;
  return known[agent] === "not_found" ? [agent] : [];
}

const INSTALLED: AuthStatus[] = ["signed_in", "signed_out", "unknown"];

/** The automatic start choice can be made: the default agent was read and is not missing, or
 *  it is missing and every agent was read (so the fallback is known). */
export function startResolved(defaultAgent: AgentKind, known: Known): boolean {
  const d = known[defaultAgent];
  if (d === undefined) return false;
  if (d !== "not_found") return true;
  return AGENTS.every((a) => known[a.kind] !== undefined);
}

/** The agent a new chat starts on: the default, unless its CLI is read as missing and another
 *  agent's is installed. Then a signed-in agent (the last agent first, then Claude, Codex,
 *  Antigravity); only when none is signed in, an installed one in the same order. */
export function startAgent(defaultAgent: AgentKind, lastAgent: AgentKind | null, known: Known): AgentKind {
  if (known[defaultAgent] !== "not_found") return defaultAgent;
  const order = [lastAgent, ...AGENTS.map((a) => a.kind)].filter((k): k is AgentKind => !!k && k !== defaultAgent);
  const signedIn = order.find((k) => known[k] === "signed_in");
  if (signedIn) return signedIn;
  return order.find((k) => known[k] && INSTALLED.includes(known[k]!)) ?? defaultAgent;
}
