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
export const glassBackground = () => invoke<string | null>("glass_background");

export const onDockShown = (f: () => void): Promise<UnlistenFn> => listen("dock-shown", () => f());
export const onOpenSettings = (f: () => void): Promise<UnlistenFn> => listen("open-settings", () => f());
export const onHotkeyError = (f: (message: string) => void): Promise<UnlistenFn> =>
  listen<{ message: string }>("hotkey-error", (e) => f(e.payload.message));
