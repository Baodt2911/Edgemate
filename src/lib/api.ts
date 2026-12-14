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
}

export const getConfig = () => invoke<AppConfig>("get_config");
export const setConfig = (cfg: AppConfig) => invoke<AppConfig>("set_config", { cfg });
export const hideDock = () => invoke<void>("hide_dock");
export const focusDock = () => invoke<void>("focus_dock");
export const hotkeyError = () => invoke<string | null>("hotkey_error");
export const glassBackground = () => invoke<string | null>("glass_background");

export interface SendOptions {
  images?: string[];
  skills?: { name: string; path: string }[];
  model?: string | null;
  effort?: string | null;
}
export const sendPrompt = (convId: string, agent: AgentKind, text: string, cwd: string | null, opts: SendOptions = {}) =>
  invoke<number>("send_prompt", { convId, agent, text, cwd, images: opts.images ?? [], skills: opts.skills ?? [], model: opts.model ?? null, effort: opts.effort ?? null });
export type CatalogStatus = "ready" | "loading" | "not_found" | "signed_out" | "failed";
export interface ModelInfo { id: string; name: string; efforts: string[]; default_effort: string | null; is_default: boolean; images: boolean }
export interface CommandInfo { name: string; description: string }
export interface SkillInfo { name: string; description: string; path: string }
export interface Catalog { agent: AgentKind; status: CatalogStatus; models: ModelInfo[]; commands: CommandInfo[]; skills: SkillInfo[]; fetched_at: number; cwd: string }
/** The cached catalog for the conversation's folder (a probe starts in the background if due). */
export const agentCatalog = (agent: AgentKind, cwd: string | null = null) => invoke<Catalog>("agent_catalog", { agent, cwd });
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
export const cancelPrompt = (convId: string, turnId: number | null) => invoke<void>("cancel_prompt", { convId, turnId });
export const closeConversation = (convId: string) => invoke<void>("close_conversation", { convId });
export const dockVisible = () => invoke<boolean>("dock_visible");
export const pickFolder = () => invoke<string | null>("pick_folder");
export const quitApp = () => invoke<void>("quit_app");
export const onAgentEvent = (f: (ev: import("./chatStore").AgentEvent) => void): Promise<UnlistenFn> =>
  listen<import("./chatStore").AgentEvent>("agent-event", (e) => f(e.payload));

export const onWallpaperChanged = (f: () => void): Promise<UnlistenFn> => listen("wallpaper-changed", () => f());
export const onDockHidden = (f: () => void): Promise<UnlistenFn> => listen("dock-hidden", () => f());
export const onDockShown = (f: () => void): Promise<UnlistenFn> => listen("dock-shown", () => f());
export const onOpenSettings = (f: () => void): Promise<UnlistenFn> => listen("open-settings", () => f());
export const onHotkeyError = (f: (message: string) => void): Promise<UnlistenFn> =>
  listen<{ message: string }>("hotkey-error", (e) => f(e.payload.message));
