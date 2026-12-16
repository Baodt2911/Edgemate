import type { AgentKind, PermissionMode } from "./api";
import type { MsgKey } from "./i18n";

/** The modes an agent's CLI supports, in the order Settings shows them (mirrors `config::modes_for`). */
export function modesFor(agent: AgentKind): PermissionMode[] {
  return agent === "agy" ? ["ask", "full"] : ["ask", "accept_edits", "approve_for_me", "full"];
}

export const MODE_LABEL: Record<PermissionMode, MsgKey> = {
  ask: "permAsk",
  accept_edits: "permAcceptEdits",
  approve_for_me: "permApproveForMe",
  full: "permFull",
};
