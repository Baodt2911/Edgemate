import type { ToolKind } from "./activity";

export type AgentEvent =
  | { type: "text_delta"; conv_id: string; text: string }
  | { type: "tool"; conv_id: string; kind: ToolKind; title: string }
  | { type: "turn_end"; conv_id: string; stop_reason: string }
  | { type: "error"; conv_id: string; message: string; hint?: string | null }
  | { type: "notice"; conv_id: string; code: string };

export interface Msg {
  role: "user" | "assistant";
  text: string;
  tools: { kind: ToolKind; title: string }[];
}

export interface ChatState {
  convId: string;
  messages: Msg[];
  running: boolean;
  error?: { message: string; hint?: string | null };
  notice?: string;
}

/** The agent starts in the folder chosen before the first message; later changes would be ignored. */
export function canChangeFolder(s: ChatState): boolean {
  return s.messages.length === 0;
}

export function createChat(convId: string): ChatState {
  return { convId, messages: [], running: false };
}

/** Add the user's message and an empty assistant message that events will fill. */
export function userMessage(s: ChatState, text: string): ChatState {
  return {
    ...s,
    running: true,
    error: undefined,
    messages: [...s.messages, { role: "user", text, tools: [] }, { role: "assistant", text: "", tools: [] }],
  };
}

function patchLast(s: ChatState, f: (m: Msg) => Msg): Msg[] {
  const msgs = s.messages.slice();
  const i = msgs.length - 1;
  if (i >= 0 && msgs[i].role === "assistant") msgs[i] = f(msgs[i]);
  return msgs;
}

export function applyEvent(s: ChatState, ev: AgentEvent): ChatState {
  if (ev.conv_id !== s.convId) return s;
  switch (ev.type) {
    case "text_delta":
      return { ...s, messages: patchLast(s, (m) => ({ ...m, text: m.text + ev.text })) };
    case "tool":
      return { ...s, messages: patchLast(s, (m) => ({ ...m, tools: [...m.tools, { kind: ev.kind, title: ev.title }] })) };
    case "turn_end":
      return { ...s, running: false };
    case "error":
      return { ...s, running: false, error: { message: ev.message, hint: ev.hint } };
    case "notice":
      return { ...s, notice: ev.code };
  }
}
