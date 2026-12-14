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
}
/** The part of the settings the page may write; everything else has its own command. */
export interface ConfigPatch {
  language?: AppConfig["language"];
  default_agent?: AgentKind;
  glass_opacity?: number;
  show_quota?: boolean;
}

export const getConfig = () => invoke<AppConfig>("get_config");
export const setConfig = (cfg: ConfigPatch) => invoke<AppConfig>("set_config", { cfg });
export const setLastAgent = (agent: AgentKind) => invoke<AppConfig>("set_last_agent", { agent });
export const setAgentChoice = (agent: AgentKind, model: string, effort: string | null) => invoke<AppConfig>("set_agent_choice", { agent, model, effort });
/** Rust saved a new config (any command that changes it emits this with the stored value). */
export const onConfigUpdated = (f: (c: AppConfig) => void): Promise<UnlistenFn> => listen<AppConfig>("config-updated", (e) => f(e.payload));
export const hideDock = () => invoke<void>("hide_dock");
export const focusDock = () => invoke<void>("focus_dock");
export const hotkeyError = () => invoke<string | null>("hotkey_error");
export const glassBackground = () => invoke<string | null>("glass_background");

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
export const searchFiles = (cwd: string, query: string) => invoke<{ path: string; dir: boolean }[]>("search_files", { cwd, query });
export interface DroppedFile { path: string | null; url: string | null; error: string | null }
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
export const quitApp = (force = false) => invoke<void>("quit_app", { force });
/** Quit was put off: this many history writes could not be saved (the dock asks the user). */
export const onQuitBlocked = (f: (n: number) => void): Promise<UnlistenFn> => listen<number>("quit-blocked", (e) => f(e.payload));
export const onAgentEvent = (f: (ev: import("./chatStore").AgentEvent) => void): Promise<UnlistenFn> =>
  listen<import("./chatStore").AgentEvent>("agent-event", (e) => f(e.payload));

export const onWallpaperChanged = (f: () => void): Promise<UnlistenFn> => listen("wallpaper-changed", () => f());
export const onDockHidden = (f: () => void): Promise<UnlistenFn> => listen("dock-hidden", () => f());
export const onDockShown = (f: () => void): Promise<UnlistenFn> => listen("dock-shown", () => f());
export const onOpenSettings = (f: () => void): Promise<UnlistenFn> => listen("open-settings", () => f());
// `null` means the problem is gone (a new hotkey was registered).
export const onHotkeyError = (f: (message: string | null) => void): Promise<UnlistenFn> =>
  listen<{ message: string } | null>("hotkey-error", (e) => f(e.payload ? e.payload.message : null));

// ---- conversation history (plan 3)
export interface ConvChoice { agent: AgentKind; model: string | null; effort: string | null }
export interface ConvSummary { id: string; title: string; updated_at: number; agent: AgentKind; running: boolean; unread: boolean }
export type MsgStatus = "done" | "running" | "interrupted" | "error";
export interface StoredMessage {
  seq: number;
  role: "user" | "assistant" | "notice";
  text: string;
  agent: AgentKind | null;
  model: string | null;
  status: MsgStatus;
  images: string[];
  tools: { kind: import("./activity").ToolKind }[];
}
/** `turn`: the turn writing into it now (Stop quotes it). `unsaved`: some of it is not written to the history file yet (shown from memory). */
export interface Conversation { id: string; folder: string; running: boolean; turn?: number | null; unsaved?: boolean; choice: ConvChoice; messages: StoredMessage[] }
export const listConversations = (query: string, offset: number, limit: number) => invoke<ConvSummary[]>("list_conversations", { query, offset, limit });
export const loadConversation = (id: string) => invoke<Conversation | null>("load_conversation", { id });
/** The dock now shows `id` (null: a new chat); its finished replies count as seen. */
export const openConversation = (id: string | null) => invoke<void>("open_conversation", { id });
/** Switch the conversation to another agent; refused with "busy" while it replies. */
export const switchAgent = (id: string, choice: ConvChoice) => invoke<void>("switch_agent", { id, choice });
export const setChoice = (id: string, choice: ConvChoice) => invoke<void>("set_choice", { id, choice });
export const deleteConversation = (id: string) => invoke<void>("delete_conversation", { id });
export const deleteAllConversations = () => invoke<void>("delete_all_conversations");
/** A saved image of a conversation as a data URL; with `max`, a copy at most that many pixels
 *  wide and high. Errors: not_found, read_failed (try again later), bad_attachment. */
export const imageData = (path: string, max?: number) => invoke<string>("image_data", { path, max: max ?? null });
export const onConversationUpdated = (f: (s: ConvSummary) => void): Promise<UnlistenFn> => listen<ConvSummary>("conversation-updated", (e) => f(e.payload));
/** A conversation was deleted ("*": all of them). */
export const onConversationDeleted = (f: (id: string) => void): Promise<UnlistenFn> => listen<string>("conversation-deleted", (e) => f(e.payload));

