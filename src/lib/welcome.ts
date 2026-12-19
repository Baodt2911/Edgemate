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

/** The agent a new chat starts on: the default, unless its CLI is read as missing and another
 *  agent's is installed (then the last agent if installed, else the first installed in agent order). */
export function startAgent(defaultAgent: AgentKind, lastAgent: AgentKind | null, known: Known): AgentKind {
  if (known[defaultAgent] !== "not_found") return defaultAgent;
  const order = [lastAgent, ...AGENTS.map((a) => a.kind)];
  for (const k of order) {
    if (k && k !== defaultAgent && known[k] && INSTALLED.includes(known[k]!)) return k;
  }
  return defaultAgent;
}
