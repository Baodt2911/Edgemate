import { describe, expect, it } from "vitest";
import { TERMINAL_COMMANDS, classify, commandsFor, dockCommands, sendableNow } from "./slashCommands";

const id = (n: string) => n;

describe("slash command registry", () => {
  it("dock commands per agent", () => {
    const all = ["new", "clear", "model", "resume", "usage", "status", "context", "login", "logout"];
    expect(dockCommands("claude")).toEqual(all);
    expect(dockCommands("codex")).toEqual(all);
    expect(dockCommands("agy")).toEqual(all);
  });
  it("terminal lists", () => {
    expect(TERMINAL_COMMANDS.claude).toEqual(["config", "permissions", "doctor", "mcp", "agents", "hooks", "memory", "theme", "terminal-setup", "ide", "install-github-app", "release-notes", "help"]);
    expect(TERMINAL_COMMANDS.codex).toEqual(["config", "permissions", "mcp", "init", "review", "diff", "feedback"]);
    expect(TERMINAL_COMMANDS.agy).toEqual([]);
  });
  it("merge and precedence", () => {
    const list = commandsFor("claude", [{ name: "status", description: "x" }, { name: "compact", description: "c" }, { name: "config", description: "y" }], id);
    expect(list.filter((c) => c.name === "status")).toEqual([{ name: "status", description: "status", tier: "dock" }]);
    expect(list.find((c) => c.name === "compact")?.tier).toBe("agent");
    expect(list.find((c) => c.name === "config")).toEqual({ name: "config", description: "y", tier: "agent" });
    const tiers = list.map((c) => c.tier);
    expect(tiers).toEqual([...tiers].sort((a, b) => ["dock", "agent", "terminal"].indexOf(a) - ["dock", "agent", "terminal"].indexOf(b)));
    expect(tiers.at(-1)).toBe("terminal");
  });
  it("a command run in the chat is never also a terminal one", () => {
    // Codex's catalog lists `compact` (run on the chat's thread) without a description.
    expect(TERMINAL_COMMANDS.codex).not.toContain("compact");
    const list = commandsFor("codex", [{ name: "compact", description: "" }], (n) => "text of " + n);
    expect(list.filter((c) => c.name === "compact")).toEqual([{ name: "compact", description: "text of compact", tier: "agent" }]);
    expect(sendableNow("/compact", "codex", [{ name: "compact", description: "" }])).toBe(true);
  });
  it("agy usage is answered by the dock, also when agy lists its own", () => {
    expect(commandsFor("agy", [{ name: "usage", description: "u" }], id).filter((c) => c.name === "usage")).toEqual([{ name: "usage", description: "usage", tier: "dock" }]);
  });
});

describe("classify", () => {
  const cmds = commandsFor("claude", [{ name: "compact", description: "c" }], id);
  it("reads only a leading first token", () => {
    expect(classify("/usage", cmds)).toMatchObject({ kind: "command", cmd: { name: "usage", tier: "dock" } });
    expect(classify("/config now", cmds)).toMatchObject({ kind: "command", cmd: { name: "config", tier: "terminal" } });
    expect(classify("/compact", cmds)).toMatchObject({ kind: "command", cmd: { name: "compact", tier: "agent" } });
    expect(classify("hello /usage", cmds)).toEqual({ kind: "chat" });
    expect(classify(" /usage", cmds)).toEqual({ kind: "chat" });
    expect(classify("/nope", cmds)).toEqual({ kind: "unknown", token: "/nope" });
  });
  it("paths are prose", () => {
    for (const t of ["/home/me/x.log fails", "/a/b", "/x.txt", "/C:\\w"]) expect(classify(t, cmds)).toEqual({ kind: "chat" });
    expect(classify("/tmp", cmds)).toEqual({ kind: "unknown", token: "/tmp" });
  });
});

describe("sendableNow (a queued message, when it finally goes)", () => {
  it("is a message, or a command the current agent runs itself", () => {
    expect(sendableNow("hello", "codex", [])).toBe(true);
    expect(sendableNow("/compact", "claude", [{ name: "compact", description: "" }])).toBe(true);
    // Queued for Claude, the chat now on Codex: /review is a terminal command there.
    expect(sendableNow("/review", "codex", [])).toBe(false);
    expect(sendableNow("/nope", "codex", [])).toBe(false);
    expect(sendableNow("/home/x.log", "codex", [])).toBe(true);
  });
});
