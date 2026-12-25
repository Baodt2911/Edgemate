import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type AgentKind = "agy" | "codex" | "claude";
export interface AppConfig {
  hotkey_toggle: string;
  dock_width: number;
  language: "system" | "vi" | "en";
  default_agent: AgentKind;
  default_cwd: string;
  last_agent: AgentKind;
  choices: Partial<Record<AgentKind, { model: string; effort: string | null }>>;
  hotkey_new_chat: string;
  hotkey_model: string;
  glass_opacity: number;
  show_quota: boolean;
  autostart: boolean;
  /** Each agent's permission mode (Full access unless the user chose otherwise). */
  permissions: Record<AgentKind, PermissionMode>;
  /** Look for a newer release on GitHub at start and once a day. */
  auto_update_check: boolean;
  /** Tell the user on the desktop when an answer ends, or a request waits, in a chat they are not looking at. */
  notifications: boolean;
  /** macOS: move other windows out of the dock's strip while it shows. */
  mac_push_windows: boolean;
}
export type PermissionMode = "ask" | "accept_edits" | "approve_for_me" | "full";
/** The part of the settings the page may write; everything else has its own command. */
export interface ConfigPatch {
  language?: AppConfig["language"];
  default_agent?: AgentKind;
  glass_opacity?: number;
  show_quota?: boolean;
  auto_update_check?: boolean;
  notifications?: boolean;
  mac_push_windows?: boolean;
}

export const getConfig = () => invoke<AppConfig>("get_config");
export interface DefaultHotkeys { toggle: string; new_chat: string; model: string }
export const defaultHotkeys = () => invoke<DefaultHotkeys>("default_hotkeys");
export const setConfig = (cfg: ConfigPatch) => invoke<AppConfig>("set_config", { cfg });
export const setLastAgent = (agent: AgentKind) => invoke<AppConfig>("set_last_agent", { agent });
export const setAgentChoice = (agent: AgentKind, model: string, effort: string | null) => invoke<AppConfig>("set_agent_choice", { agent, model, effort });
/** Rust saved a new config (any command that changes it emits this with the stored value). */
export const onConfigUpdated = (f: (c: AppConfig) => void): Promise<UnlistenFn> => listen<AppConfig>("config-updated", (e) => f(e.payload));
/** The folder dialog; `null` = cancelled. Rust makes the folder if it is missing and returns the stored config. */
export const chooseDefaultFolder = () => invoke<AppConfig | null>("choose_default_folder");
/** Rejects when the system refused; the setting is then unchanged. */
export const setAutostart = (enabled: boolean) => invoke<AppConfig>("set_autostart", { enabled });
/** `action`: "toggle" | "new_chat" | "model". Rejects with "invalid", "duplicate", "taken" (or "save"); nothing changes then. */
export const setHotkey = (action: "toggle" | "new_chat" | "model", spec: string) => invoke<AppConfig>("set_hotkey", { action, spec });
export const hideDock = () => invoke<void>("hide_dock");
export const focusDock = () => invoke<void>("focus_dock");
export const hotkeyError = () => invoke<string | null>("hotkey_error");
export const glassBackground = () => invoke<string | null>("glass_background");
export type GlassMode = "image" | "native" | "solid";
export const glassMode = () => invoke<GlassMode>("glass_mode");
export interface InstallHint { command: string | null; url: string | null }
/** Whether the dock makes room by moving windows: "unsupported" (not macOS), "off", "needs_permission", "on". */
export type MacPushStatus = "unsupported" | "off" | "needs_permission" | "on";
export const macPushStatus = () => invoke<MacPushStatus>("mac_push_status");
export const openAccessibilitySettings = () => invoke<void>("open_accessibility_settings");
export const installHint = (agent: AgentKind) => invoke<InstallHint>("install_hint", { agent });

export interface SendOptions {
  /** The text with its image markers, kept for the transcript (the agent gets `text`). */
  raw?: string;
  /** A new chat (true) or a continuation of a saved one: Rust never mixes the two. */
  fresh?: boolean;
  /** This send's request id (a Stop before the acknowledgment quotes it). */
  req?: number;
  images?: string[];
  skills?: { name: string; path: string }[];
  model?: string | null;
  effort?: string | null;
}
export const sendPrompt = (convId: string, agent: AgentKind, text: string, cwd: string | null, opts: SendOptions = {}) =>
  invoke<number>("send_prompt", { convId, agent, text, raw: opts.raw ?? null, cwd, images: opts.images ?? [], skills: opts.skills ?? [], model: opts.model ?? null, effort: opts.effort ?? null, fresh: opts.fresh ?? false, req: opts.req ?? null });
export type CatalogStatus = "ready" | "loading" | "not_found" | "signed_out" | "failed";
export interface ModelInfo { id: string; name: string; efforts: string[]; default_effort: string | null; is_default: boolean; images: boolean }
export interface CommandInfo { name: string; description: string }
export interface SkillInfo { name: string; description: string; path: string }
export interface Catalog { agent: AgentKind; status: CatalogStatus; models: ModelInfo[]; commands: CommandInfo[]; skills: SkillInfo[]; fetched_at: number; cwd: string; plan?: string | null }
/** The cached catalog for the conversation's folder (a probe starts in the background if due). */
export const agentCatalog = (agent: AgentKind, cwd: string | null = null, cacheOnly = false) => invoke<Catalog>("agent_catalog", { agent, cwd, cacheOnly });
export const refreshCatalog = (agent: AgentKind, cwd: string | null = null) => invoke<void>("refresh_catalog", { agent, cwd });
/** A probe finished; the payload is the stored catalog (no need to ask again). */
export const onCatalogUpdated = (f: (c: Catalog) => void): Promise<UnlistenFn> => listen<Catalog>("catalog-updated", (e) => f(e.payload));
/** Open a file named by an answer's link with the system handler. Rejects with a code:
 *  unknown_chat, not_found, unsupported_type, invalid_path or open_failed. */
export const openLocalFile = (conv: string, path: string) => invoke<void>("open_local_file", { conv, path });
export const searchFiles = (cwd: string, query: string) => invoke<{ path: string; dir: boolean }[]>("search_files", { cwd, query });
export interface DroppedFile { path: string | null; url: string | null; error: string | null; reference?: { path: string; dir: boolean } | null }
/** Files were dropped on the dock: nothing is copied until the page says how many images fit (importDrop). */
export const onFilesDropping = (f: (d: { id: number; count: number }) => void): Promise<UnlistenFn> => listen<{ id: number; count: number }>("files-dropping", (e) => f(e.payload));
/** Copy at most `room` images of drop `id` into the attachments folder; overflow = files left out. */
export const importDrop = (id: number, room: number) => invoke<{ files: DroppedFile[]; overflow: number }>("import_drop", { id, room });
export const onDragState = (f: (over: boolean) => void): Promise<UnlistenFn> => listen<boolean>("drag-state", (e) => f(e.payload));
/** Ctrl+V: the image on the system clipboard, saved (null when it holds no image). */
export const pasteImage = () => invoke<DroppedFile | null>("paste_image");
/** Save a pasted image (base64 without the data: prefix); returns its file path. */
export const saveAttachment = (data: string, mime: string) => invoke<string>("save_attachment", { data, mime });
/** Stop the turn `turnId` (from sendPrompt); null stops whatever turn the chat is running. */
/** `req`: a send not acknowledged yet (stopped before it starts). */
export const cancelPrompt = (convId: string, turnId: number | null, req: number | null = null) => invoke<void>("cancel_prompt", { convId, turnId, req });
export const dockVisible = () => invoke<boolean>("dock_visible");
export const pickFolder = () => invoke<string | null>("pick_folder");
/** Quit; `force`: also when some history writes could not be saved (the user chose to). */
/** `again`: an answer (Retry, Quit anyway) of the unsaved-answers question. */
export const quitApp = (force = false, again = false) => invoke<void>("quit_app", { force, again });
/** Quit was put off: this many history writes could not be saved (the dock asks the user). */
export const onQuitBlocked = (f: (n: number) => void): Promise<UnlistenFn> => listen<number>("quit-blocked", (e) => f(e.payload));
export const onAgentEvent = (f: (ev: import("./chatStore").AgentEvent) => void): Promise<UnlistenFn> =>
  listen<import("./chatStore").AgentEvent>("agent-event", (e) => f(e.payload));

export const onWallpaperChanged = (f: () => void): Promise<UnlistenFn> => listen("wallpaper-changed", () => f());
export const onDockHidden = (f: () => void): Promise<UnlistenFn> => listen("dock-hidden", () => f());
export const onDockShown = (f: () => void): Promise<UnlistenFn> => listen("dock-shown", () => f());
/** A desktop notification was clicked: show its chat (the dock is coming up). */
export const onOpenChat = (f: (id: string) => void): Promise<UnlistenFn> => listen<string>("open-chat", (e) => f(e.payload));
export const onOpenSettings = (f: () => void): Promise<UnlistenFn> => listen("open-settings", () => f());
// `null` means the problem is gone (a new hotkey was registered).
export const onHotkeyError = (f: (message: string | null) => void): Promise<UnlistenFn> =>
  listen<{ message: string } | null>("hotkey-error", (e) => f(e.payload ? e.payload.message : null));

// ---- conversation history (plan 3)
export interface ConvChoice { agent: AgentKind; model: string | null; effort: string | null }
/** `title_rev`: grows with every rename (a lower one was read before it). */
export interface ConvSummary { id: string; title: string; title_rev?: number; /** Grows with every entry Rust reads and every delete: the higher one is the newer. */ rev?: number; updated_at: number; agent: AgentKind; running: boolean; unread: boolean }
export type MsgStatus = "done" | "running" | "interrupted" | "error";
export interface StoredMessage {
  seq: number;
  role: "user" | "assistant" | "notice";
  text: string;
  agent: AgentKind | null;
  model: string | null;
  status: MsgStatus;
  images: string[];
  tools: { kind: import("./activity").ToolKind; title: string; output: string; cut: boolean; exit_code: number | null; ok: boolean | null }[];
  /** How long the answer ran (absent while it runs or when saved before this was kept). */
  elapsed_ms?: number | null;
  /** When the answer started (ms). */
  started_at?: number;
  /** A message sent into the answer after it: how many characters and tool calls that answer had
   *  (absent: not known, it shows before the answer). */
  at?: [number, number] | null;
  /** The id that message was sent with. */
  send_id?: string | null;
}
/** `turn`: the turn writing into it now (Stop quotes it). `unsaved`: some of it is not written to the history file yet (shown from memory). */
export interface Conversation { id: string; title?: string; title_rev?: number; folder: string; running: boolean; turn?: number | null; unsaved?: boolean; choice: ConvChoice; messages: StoredMessage[] }
export const listConversations = (query: string, offset: number, limit: number) => invoke<ConvSummary[]>("list_conversations", { query, offset, limit });
/** "Send now": the message joins the turn the chat runs; `at` is how much of its answer was on screen
 *  (characters, tool calls), `agent` and `turn` whose answer that was (another one never gets the
 *  message), `id` finds the message again in the history. Errors: no_turn, unsupported, failed,
 *  unconfirmed (no reply in time: it may have arrived). */
export const steerPrompt = (convId: string, text: string, raw: string, images: string[], to: { id: string; at: [number, number]; agent: AgentKind; turn: number | null }) => invoke<void>("steer_prompt", { convId, text, raw, images, ...to });
export const loadConversation = (id: string) => invoke<Conversation | null>("load_conversation", { id });
/** The dock now shows `id` (null: a new chat); its finished replies count as seen. */
export const openConversation = (id: string | null) => invoke<void>("open_conversation", { id });
/** Switch the conversation to another agent; refused with "busy" while it replies. */
export const switchAgent = (id: string, choice: ConvChoice) => invoke<void>("switch_agent", { id, choice });
export const setChoice = (id: string, choice: ConvChoice) => invoke<void>("set_choice", { id, choice });
/** The user's name for a saved chat; an empty one brings back the automatic title. */
export const renameConversation = (id: string, title: string) => invoke<void>("rename_conversation", { id, title });
export const deleteConversation = (id: string) => invoke<void>("delete_conversation", { id });
export const deleteAllConversations = () => invoke<void>("delete_all_conversations");
/** A saved image of a conversation as a data URL; with `max`, a copy at most that many pixels
 *  wide and high. Errors: not_found, read_failed (try again later), bad_attachment. */
export const imageData = (path: string, max?: number) => invoke<string>("image_data", { path, max: max ?? null });
export const onConversationUpdated = (f: (s: ConvSummary) => void): Promise<UnlistenFn> => listen<ConvSummary>("conversation-updated", (e) => f(e.payload));
/** A conversation was deleted ("*": all of them). */
/** `rev`: see `ConvSummary.rev`; an entry with a lower one was read before the delete. */
export const onConversationDeleted = (f: (id: string, rev?: number) => void): Promise<UnlistenFn> => listen<{ id: string; rev: number }>("conversation-deleted", (e) => f(e.payload.id, e.payload.rev));


// ---- context, quota, provider (plan 4). Rust sends codes and numbers; the page words them.
/** How full the model's context is (all zero = nothing known yet). `at`: unix ms, 0 = none. */
export interface ContextState { conv_id: string; agent: AgentKind; used: number; window: number; compact_threshold: number | null; compacted: boolean; at: number }
export type WindowKind = "five_hour" | "seven_day" | "seven_day_opus" | "seven_day_sonnet" | "overage" | "duration";
export type WindowStatus = "ok" | "warning" | "rejected";
export interface QuotaWindow {
  id: string;
  kind: WindowKind;
  window_mins: number | null;
  bucket_name: string | null;
  /** 0..100; null = not known (not 0%). */
  used_percent: number | null;
  /** Unix seconds. */
  resets_at: number | null;
  status: WindowStatus;
  /** The reset time has passed: the window counts for nothing until the next report. */
  expired: boolean;
}
export interface QuotaState {
  agent: AgentKind;
  windows: QuotaWindow[];
  exhausted: boolean;
  warning: boolean;
  plan: string | null;
  /** Unix seconds. */
  fetched_at: number;
  /** `unsupported`: this CLI cannot report quota (an agy older than `agy usage`). */
  source: "live" | "cache" | "none" | "unsupported";
}
export type AuthStatus = "loading" | "not_found" | "signed_in" | "signed_out" | "unknown";
export type LoginState = "idle" | "waiting" | "logging_out" | "failed" | "manual_required";
export interface ProviderStatus { agent: AgentKind; auth_status: AuthStatus; version: string | null; plan: string | null; login: LoginState }

export const contextOf = (convId: string, agent: AgentKind) => invoke<ContextState | null>("context_of", { convId, agent });
export const onContextUpdated = (f: (c: ContextState) => void): Promise<UnlistenFn> => listen<ContextState>("context-updated", (e) => f(e.payload));
export const quotaState = (agent: AgentKind) => invoke<QuotaState>("quota_state", { agent });
export const quotaStates = () => invoke<QuotaState[]>("quota_states");
/** Rust reads at most once a minute unless `force`; the answer is the stored state. */
export const refreshQuota = (agent: AgentKind, force = false) => invoke<QuotaState>("refresh_quota", { agent, force });
/** An empty state (no windows, source "none") means the dock's copy for that agent is cleared. */
export const onQuotaUpdated = (f: (q: QuotaState) => void): Promise<UnlistenFn> => listen<QuotaState>("quota-updated", (e) => f(e.payload));
export const providerStatus = () => invoke<ProviderStatus[]>("provider_status");
export const refreshProvider = (agent: AgentKind) => invoke<ProviderStatus>("refresh_provider", { agent });
export const onProviderUpdated = (f: (p: ProviderStatus) => void): Promise<UnlistenFn> => listen<ProviderStatus>("provider-updated", (e) => f(e.payload));
/** Errors: busy, not_found, already_waiting. The result arrives as `provider-updated`. */
export const login = (agent: AgentKind) => invoke<void>("login", { agent });
export const cancelLogin = (agent: AgentKind) => invoke<void>("cancel_login", { agent });
/** Errors: busy, not_found, failed. */
export const logout = (agent: AgentKind) => invoke<void>("logout", { agent });
/** The user's answer to a permission request (a request no longer waiting gives `not_found`). */
export const answerApproval = (conv: string, id: string, answer: "once" | "always" | "deny") => invoke<void>("answer_approval", { conv, id, answer });
/** A chat's permission requests still waiting (shown again when the chat is opened or followed). */
export const pendingApprovals = (conv: string) => invoke<{ id: string; kind: import("./activity").ToolKind; title: string; always: boolean; once: boolean }[]>("pending_approvals", { conv });
/** An agent's permission mode; Rust refuses a mode its CLI does not support. */
export const setPermission = (agent: AgentKind, mode: PermissionMode) => invoke<AppConfig>("set_permission", { agent, mode });
/** Open the agent's own CLI in a terminal in the chat's folder (Rust reads a saved chat's own folder; `folder` counts only for a new chat), for `/` commands only its TUI has. */
export const openCliTerminal = (agent: AgentKind, conv: string | null, folder: string | null) => invoke<void>("open_cli_terminal", { agent, conv, folder });

// ---- dock width (plan 4)
export interface DockBounds { min_width: number; max_width: number }
/** Limits for the dock width on the primary monitor, in logical px. */
export const dockBounds = () => invoke<DockBounds>("dock_bounds");
/** Collapse the dock to a thin rail (true) or give it back its saved width; answers the width used. */
export const setDockCollapsed = (collapsed: boolean) => invoke<number>("set_dock_collapsed", { collapsed });
export const dockCollapsed = () => invoke<boolean>("dock_collapsed");
/** Logical px; the answer is the width Rust used (clamped). `commit`: false while dragging (only the window follows), true saves it. */
export const setDockWidth = (width: number, commit: boolean) => invoke<number>("set_dock_width", { width: Math.round(width), commit });
/** A committed width is in place (the glass must be cut again). */
export type DockDrag = [width: number, y: number] | "end" | "failed";
export const onDockDrag = (f: (drag: DockDrag) => void) => listen<DockDrag>("dock-drag", e => f(e.payload));
export const onDockResized = (f: () => void): Promise<UnlistenFn> => listen("dock-resized", () => f());

import type { Lease, Snapshot } from "./recovery";
export const beginRecovery = () => invoke<Lease>("begin_recovery");
export const saveRecovery = (epoch: number, seq: number, snapshot: Snapshot) =>
  invoke<boolean>("save_recovery", { epoch, seq, snapshot });
export const recoveryReady = (epoch: number) => invoke<void>("recovery_ready", { epoch });

/** Updates (Rust checks GitHub's latest.json; the page only shows and asks). */
export type UpdateState =
  | { state: "idle" } | { state: "checking" } | { state: "up_to_date" }
  | { state: "available"; version: string; kind: "in_app" | "manual" }
  | { state: "downloading"; version: string; percent: number | null }
  | { state: "ready"; version: string }
  | { state: "failed"; reason: string }
  /** Installing it failed on the last quit; the old version runs again. */
  | { state: "install_failed"; version: string };
export const updateState = () => invoke<UpdateState>("update_state");
/** "Check now": also with the automatic check off; resolves with this check's own result. */
export const checkUpdate = () => invoke<UpdateState>("check_update");
/** Download, install and restart (or, for a copy that cannot replace itself, open the release page).
 * Rejects with `busy` while an answer runs, `download_failed`, `nothing_to_install`. */
export const installUpdate = () => invoke<void>("install_update");
export const onUpdateState = (f: (s: UpdateState) => void): Promise<UnlistenFn> => listen<UpdateState>("update-state", (e) => f(e.payload));
