/** Every `/` command of the selected agent, in three tiers: Edgemate answers it in the dock, the
 *  agent's CLI runs it (it reported the command in headless mode), or it only exists in the CLI's
 *  own TUI and opens that CLI in a terminal. */
import type { AgentKind } from "./api";

export type Tier = "dock" | "agent" | "terminal";
export type SlashCommand = { name: string; description: string; tier: Tier };

/** TUI-only commands that make sense in a fresh session (a terminal opens a new CLI, never the
 *  chat's own session). Checked against Claude 2.1.348, Codex 0.178.0, agy 1.5.31 (2026-12-16).
 *  Commands that act on the conversation (compact, export, cost...) are left out on purpose; Codex's
 *  `compact` runs in the chat (its catalog lists it), so it never appears here. */
export const TERMINAL_COMMANDS: Record<AgentKind, readonly string[]> = {
  claude: ["config", "permissions", "doctor", "mcp", "agents", "hooks", "memory", "theme", "terminal-setup", "ide", "install-github-app", "release-notes", "help"],
  codex: ["config", "permissions", "mcp", "init", "review", "diff", "feedback"],
  agy: [],
};

const DOCK = ["new", "clear", "model", "resume", "usage", "status", "context", "login", "logout"] as const;

/** Edgemate's own commands for `agent` (the same for all: Edgemate keeps every agent's quota, agy's
 *  from `agy usage`, so `/usage` never costs a turn). */
export function dockCommands(_agent: AgentKind): readonly string[] {
  return DOCK;
}

/** Edgemate's own first, then what the agent reported, then the TUI-only ones; a name appears once
 *  (an agent-reported command wins over the terminal list). */
export function commandsFor(agent: AgentKind, catalog: { name: string; description: string }[], describe: (name: string) => string): SlashCommand[] {
  const seen = new Set<string>();
  const out: SlashCommand[] = [];
  const add = (c: SlashCommand) => { if (!seen.has(c.name)) { seen.add(c.name); out.push(c); } };
  for (const n of dockCommands(agent)) add({ name: n, description: describe(n), tier: "dock" });
  // A command Edgemate runs for the agent (Codex's `compact`) comes without a description.
  for (const c of catalog) if (c.name) add({ name: c.name, description: c.description || describe(c.name), tier: "agent" });
  for (const n of TERMINAL_COMMANDS[agent]) add({ name: n, description: describe(n), tier: "terminal" });
  return out;
}

export type Classified = { kind: "chat" } | { kind: "command"; cmd: SlashCommand } | { kind: "unknown"; token: string };

/** What a draft is: only a `/` at its very start makes a command, and only its first token counts.
 *  A token that looks like a path (another `/`, a `\` or a `.`) is prose. */
export function classify(text: string, commands: SlashCommand[]): Classified {
  if (!text.startsWith("/")) return { kind: "chat" };
  const token = text.split(/\s/, 1)[0];
  const name = token.slice(1);
  if (!name || /[/\\.]/.test(name)) return { kind: "chat" };
  const cmd = commands.find((c) => c.name === name);
  return cmd ? { kind: "command", cmd } : { kind: "unknown", token };
}

/** A queued message, when it finally goes (the chat may be on another agent by then): a message,
 *  or a command the current agent runs itself. Edgemate's and terminal commands, and tokens that
 *  are no command, were never meant for this agent's prompt. */
export function sendableNow(raw: string, agent: AgentKind, catalog: { name: string; description: string }[]): boolean {
  const c = classify(raw.replace(/\[Image #\d+\u200b\]/g, "").trim(), commandsFor(agent, catalog, (n) => n));
  return c.kind === "chat" || (c.kind === "command" && c.cmd.tier === "agent");
}
