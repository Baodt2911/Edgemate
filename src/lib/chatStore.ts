import type { ToolKind } from "./activity";
import type { AgentKind, Conversation, MsgStatus } from "./api";

export type ErrorCode = "not_found" | "auth_required" | "start_timeout" | "start_failed" | "crashed" | "request_failed" | "session_lost" | "busy" | "quota_exceeded";

export type AgentEvent =
  | { type: "text_delta"; conv_id: string; text: string }
  | { type: "thinking"; conv_id: string }
  | { type: "auto_turn"; conv_id: string; agent?: AgentKind }
  | { type: "task"; conv_id: string; id: string; kind: TaskKind; title: string; background: boolean; state: TaskState; detail: string | null }
  | { type: "plan"; conv_id: string; steps: PlanStep[] }
  | { type: "status"; conv_id: string; code: "compacting" | "retrying" | "clear"; attempt: number | null; max: number | null; delay_ms: number | null }
  | { type: "tool"; conv_id: string; kind: ToolKind; title: string; call_id?: string }
  | { type: "tool_done"; conv_id: string; call_id: string; output: string; exit_code: number | null; ok: boolean }
  | { type: "turn_end"; conv_id: string; stop_reason: string }
  | { type: "error"; conv_id: string; code: ErrorCode; hint?: string | null }
  | { type: "notice"; conv_id: string; code: string }
  | { type: "approval"; conv_id: string; id: string; kind: ToolKind; title: string; always: boolean; once?: boolean }
  | { type: "approval_done"; conv_id: string; id: string };

/** A permission request waiting for the user (live only: never stored). */
export type Approval = { id: string; kind: ToolKind; title: string; always: boolean; once?: boolean };

export type TaskKind = "subagent" | "shell" | "other";
export type TaskState = "running" | "done" | "failed" | "stopped";
/** A subagent or a background command (`detail`: its last step while it runs, its summary after). */
export interface TaskInfo { id: string; kind: TaskKind; title: string; background: boolean; state: TaskState; detail: string | null }
export interface PlanStep { text: string; state: "pending" | "active" | "done" }
export interface AgentStatus { code: "compacting" | "retrying"; attempt?: number; max?: number; delayMs?: number }

/** A tool call of an answer; `output`, `exitCode` and `ok` arrive when it ends (`cut`: the output is only its end). */
export interface ToolCall { id?: string; kind: ToolKind; title: string; output?: string; cut?: boolean; exitCode?: number | null; ok?: boolean | null }

export interface Msg {
  role: "user" | "assistant" | "notice";
  text: string;
  tools: ToolCall[];
  /** When the turn started (a live answer) and how long it ran (once it ended or when saved). */
  startedAt?: number;
  elapsedMs?: number;
  /** The model is reasoning and has shown nothing yet. */
  thinking?: boolean;
  /** Subagents and background commands started during this answer. */
  tasks?: TaskInfo[];
  /** The agent's latest plan (todo list) in this answer. */
  plan?: PlanStep[];
  /** Compacting or retrying, while it lasts. */
  agentStatus?: AgentStatus;
  /** Image URLs of a user message, in [Image #n] order. */
  images?: string[];
  /** Saved image files of a reopened message (their URLs are loaded when shown). */
  imagePaths?: string[];
  /** Who answered (assistant messages). */
  agent?: AgentKind | null;
  model?: string | null;
  /** How a saved answer ended (interrupted: the app closed while it ran). */
  status?: MsgStatus;
}

export interface ChatState {
  convId: string;
  messages: Msg[];
  running: boolean;
  error?: { code: ErrorCode; hint?: string | null };
  /** Permission requests of the running turn that wait for the user. */
  approvals?: Approval[];
}

export function createChat(convId: string): ChatState {
  return { convId, messages: [], running: false };
}

/** The agent starts in the folder chosen before the first message; later changes would be ignored. */
export function canChangeFolder(s: ChatState): boolean {
  return s.messages.length === 0;
}

/** Leaving a running turn would leave it with no Stop control (plan 1 has one visible chat). */
export function canStartNewChat(s: ChatState): boolean {
  return !s.running;
}

/** Add the user's message and an empty assistant message (by `by`) that events will fill. When
 *  the last answer came from another agent, the switch line goes first: a switch shows only once
 *  a message is sent to the new agent (Rust records it the same way in `insert_send`). */
export function userMessage(s: ChatState, text: string, images: string[] = [], by: { agent: AgentKind; model: string | null } | null = null, now = Date.now()): ChatState {
  const prev = s.messages.findLast((m) => m.role === "assistant")?.agent;
  const line: Msg[] = by && prev && prev !== by.agent ? [{ role: "notice", text: SWITCHED + by.agent, tools: [] }] : [];
  return {
    ...s,
    running: true,
    error: undefined,
    messages: [...s.messages, ...line, { role: "user", text, tools: [], images }, { role: "assistant", text: "", tools: [], agent: by?.agent ?? null, model: by?.model ?? null, startedAt: now }],
  };
}

/** A conversation loaded from the history (not running: a live turn's events continue it). */
export function chatFromStored(c: Conversation): ChatState {
  return {
    convId: c.id,
    running: false,
    messages: c.messages.map((m) => ({
      role: m.role,
      text: m.text,
      tools: m.tools.map((t) => ({ kind: t.kind, title: t.title, output: t.output, cut: t.cut, exitCode: t.exit_code, ok: t.ok })),
      elapsedMs: m.elapsed_ms ?? undefined,
      // An answer still running when it was read counts from its real start.
      startedAt: m.status === "running" && m.elapsed_ms == null ? m.started_at : undefined,
      images: [],
      imagePaths: m.images,
      agent: m.agent,
      model: m.model,
      status: m.status,
    })),
  };
}

/** A message the user sent into the running answer ("send now"): shown right before it. */
export function steerMessage(s: ChatState, text: string, images: string[]): ChatState {
  const last = s.messages.at(-1);
  if (!s.running || last?.role !== "assistant") return s;
  const msgs = s.messages.slice();
  msgs.splice(msgs.length - 1, 0, { role: "user", text, tools: [], images });
  return { ...s, messages: msgs };
}

/** Undo `userMessage` when the send was rejected before reaching the agent. */
/** Undo a turn the agent never started; keepUser leaves the user's text in the transcript (used
 *  when it cannot go back to the composer because something newer was typed there). */
export function revertLastTurn(s: ChatState, keepUser = false): ChatState {
  const msgs = s.messages.slice();
  if (msgs.at(-1)?.role === "assistant" && msgs.at(-1)?.text === "") msgs.pop();
  if (!keepUser && msgs.at(-1)?.role === "user") msgs.pop();
  return { ...s, messages: msgs, running: false };
}

/** Undo exactly the send whose user message is `mine` (and its empty answer), wherever it is. A
 *  switch line it brought stays in the list but is no longer shown: no answer follows it
 *  (`collapseSwitchNotices`), and a line from an older version may sit in the same place. */
export function removeTurn(s: ChatState, mine: Msg): ChatState {
  const i = s.messages.indexOf(mine);
  if (i < 0) return s;
  const next = s.messages[i + 1];
  const n = next?.role === "assistant" && next.text === "" ? 2 : 1;
  const messages = [...s.messages.slice(0, i), ...s.messages.slice(i + n)];
  return { ...s, messages, running: n === 2 && i + n === s.messages.length ? false : s.running };
}

function patchLast(s: ChatState, f: (m: Msg) => Msg): Msg[] {
  const msgs = s.messages.slice();
  const i = msgs.length - 1;
  if (i >= 0 && msgs[i].role === "assistant") msgs[i] = f(msgs[i]);
  return msgs;
}

/** The answer ended now: its duration and no more thinking. */
function ended(m: Msg, now: number, status: MsgStatus): Msg {
  return { ...m, status, thinking: false, agentStatus: undefined, elapsedMs: m.startedAt === undefined ? m.elapsedMs : Math.max(0, now - m.startedAt) };
}

export function applyEvent(s: ChatState, ev: AgentEvent, now = Date.now()): ChatState {
  if (ev.conv_id !== s.convId) return s;
  switch (ev.type) {
    case "text_delta":
      return { ...s, messages: patchLast(s, (m) => ({ ...m, text: m.text + ev.text, thinking: false })) };
    case "thinking":
      return { ...s, messages: patchLast(s, (m) => ({ ...m, thinking: true })) };
    case "auto_turn": {
      // The agent continues by itself (a background task it ran finished): a new answer, no question,
      // by the agent that gives it (the chat may have been switched to another one meanwhile).
      const last = s.messages.findLast((m) => m.role === "assistant");
      const agent = ev.agent ?? last?.agent ?? null;
      const model = last?.agent === agent ? last?.model ?? null : null;
      return { ...s, running: true, error: undefined, messages: [...s.messages, { role: "assistant", text: "", tools: [], agent, model, startedAt: now }] };
    }
    case "task": {
      const t: TaskInfo = { id: ev.id, kind: ev.kind, title: ev.title, background: ev.background, state: ev.state, detail: ev.detail };
      // Shown on the answer it started in (updates find it there also after that answer ended).
      const at = s.messages.findLastIndex((m) => m.role === "assistant" && (m.tasks ?? []).some((x) => x.id === t.id));
      const msgs = s.messages.slice();
      const i = at >= 0 ? at : s.running && msgs.at(-1)?.role === "assistant" ? msgs.length - 1 : -1;
      if (i >= 0) {
        const m = msgs[i];
        const tasks = (m.tasks ?? []).some((x) => x.id === t.id) ? m.tasks!.map((x) => (x.id === t.id ? { ...t, detail: t.detail ?? x.detail } : x)) : [...(m.tasks ?? []), t];
        msgs[i] = { ...m, tasks };
      }
      return { ...s, messages: msgs };
    }
    case "plan":
      return { ...s, messages: patchLast(s, (m) => ({ ...m, plan: ev.steps })) };
    case "status":
      return { ...s, messages: patchLast(s, (m) => ({ ...m, agentStatus: ev.code === "clear" ? undefined : { code: ev.code, attempt: ev.attempt ?? undefined, max: ev.max ?? undefined, delayMs: ev.delay_ms ?? undefined } })) };
    case "tool":
      return {
        ...s,
        messages: patchLast(s, (m) => {
          const at = ev.call_id ? m.tools.findIndex((t) => t.id === ev.call_id) : -1;
          // The same call again is a relabel (a file change learns all its paths when it ends).
          const tools = at >= 0 ? m.tools.map((t, i) => (i === at ? { ...t, kind: ev.kind, title: ev.title } : t)) : [...m.tools, { id: ev.call_id, kind: ev.kind, title: ev.title }];
          return { ...m, tools, thinking: false };
        }),
      };
    case "tool_done":
      return {
        ...s,
        messages: patchLast(s, (m) => {
          const result = { output: ev.output, exitCode: ev.exit_code, ok: ev.ok };
          // A result whose start was never seen is still a call (as the history keeps it).
          const tools = m.tools.some((t) => t.id === ev.call_id) ? m.tools.map((t) => (t.id === ev.call_id ? { ...t, ...result } : t)) : [...m.tools, { id: ev.call_id, kind: "other" as const, title: "", ...result }];
          return { ...m, tools };
        }),
      };
    case "turn_end":
      return { ...s, running: false, approvals: [], messages: patchLast(s, (m) => ended(m, now, "done")) };
    case "error":
      return { ...s, running: false, approvals: [], messages: patchLast(s, (m) => ended(m, now, "error")), error: { code: ev.code, hint: ev.hint } };
    case "approval":
      return { ...s, approvals: [...(s.approvals ?? []).filter((a) => a.id !== ev.id), { id: ev.id, kind: ev.kind, title: ev.title, always: ev.always, once: ev.once ?? true }] };
    case "approval_done":
      return { ...s, approvals: (s.approvals ?? []).filter((a) => a.id !== ev.id) };
    case "notice": {
      // Insert just before the in-progress assistant message of this turn.
      const msgs = s.messages.slice();
      const at = msgs.length > 0 && msgs[msgs.length - 1].role === "assistant" ? msgs.length - 1 : msgs.length;
      msgs.splice(at, 0, { role: "notice", text: ev.code, tools: [] });
      return { ...s, messages: msgs };
    }
  }
}

const SWITCHED = "switched:";
/** What the transcript shows. A switch line counts only when the next answer after it is by the
 *  agent it names and that agent is not the one that answered last: chats saved before switches
 *  were recorded at send time can hold rows for switches never sent to, made in a row or undone,
 *  and a refused send leaves its line with no answer. Each item keeps its place `i` in the stored
 *  list (the stored messages are not changed); a switch line also gets `from`, the agent that
 *  answered before it. */
export function collapseSwitchNotices(messages: Msg[]): { m: Msg; i: number; from?: AgentKind | null }[] {
  const isSwitch = (m: Msg | undefined) => m?.role === "notice" && m.text.startsWith(SWITCHED);
  const out: { m: Msg; i: number; from?: AgentKind | null }[] = [];
  let lastAnswer: string | null | undefined;
  messages.forEach((m, i) => {
    if (m.role === "assistant") lastAnswer = m.agent;
    if (!isSwitch(m)) { out.push({ m, i }); return; }
    if (isSwitch(messages[i + 1])) return; // a later switch replaces this one
    const to = m.text.slice(SWITCHED.length);
    if (to === lastAnswer) return; // back where the last answer came from
    let next: Msg | undefined;
    for (let j = i + 1; j < messages.length && !next; j++) if (messages[j].role === "assistant") next = messages[j];
    if (next?.agent !== to) return; // never sent to, or the next answer came from someone else
    out.push({ m, i, from: (lastAnswer ?? null) as AgentKind | null });
  });
  return out;
}
