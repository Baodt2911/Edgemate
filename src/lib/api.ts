import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type AgentKind = "agy" | "codex" | "claude";
export interface AppConfig {
  hotkey_toggle: string;
  dock_width: number;
  language: "system" | "vi" | "en";
  default_agent: AgentKind;
  default_cwd: string;
}

export const getConfig = () => invoke<AppConfig>("get_config");
export const setConfig = (cfg: AppConfig) => invoke<AppConfig>("set_config", { cfg });
export const hideDock = () => invoke<void>("hide_dock");
export const focusDock = () => invoke<void>("focus_dock");
export const hotkeyError = () => invoke<string | null>("hotkey_error");
export const glassBackground = () => invoke<string | null>("glass_background");

export const sendPrompt = (convId: string, agent: AgentKind, text: string, cwd: string | null) =>
  invoke<void>("send_prompt", { convId, agent, text, cwd });
export const cancelPrompt = (convId: string) => invoke<void>("cancel_prompt", { convId });
export const pickFolder = () => invoke<string | null>("pick_folder");
export const quitApp = () => invoke<void>("quit_app");
export const onAgentEvent = (f: (ev: import("./chatStore").AgentEvent) => void): Promise<UnlistenFn> =>
  listen<import("./chatStore").AgentEvent>("agent-event", (e) => f(e.payload));

export const onWallpaperChanged = (f: () => void): Promise<UnlistenFn> => listen("wallpaper-changed", () => f());
export const onDockShown = (f: () => void): Promise<UnlistenFn> => listen("dock-shown", () => f());
export const onOpenSettings = (f: () => void): Promise<UnlistenFn> => listen("open-settings", () => f());
export const onHotkeyError = (f: (message: string) => void): Promise<UnlistenFn> =>
  listen<{ message: string }>("hotkey-error", (e) => f(e.payload.message));
