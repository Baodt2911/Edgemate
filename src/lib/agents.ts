import type { AgentKind } from "./api";
import claude from "../assets/agents/claude.svg";
import openai from "../assets/agents/openai.svg";
import antigravity from "../assets/agents/antigravity.png";

/** `invert`: a black logo that must be shown white on the dark dock. */
export interface AgentMeta { kind: AgentKind; name: string; icon: string; cli: string; login: string; invert: boolean }

/** Order of the picker tabs (mockup v7). */
export const AGENTS: AgentMeta[] = [
  { kind: "claude", name: "Claude", icon: claude, cli: "claude", login: "claude auth login", invert: false },
  { kind: "codex", name: "Codex", icon: openai, cli: "codex", login: "codex login", invert: true },
  { kind: "agy", name: "Antigravity", icon: antigravity, cli: "agy", login: "agy acp --login", invert: false },
];

export const agentMeta = (k: AgentKind): AgentMeta => AGENTS.find((a) => a.kind === k) ?? AGENTS[2];
