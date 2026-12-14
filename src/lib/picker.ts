import type { Catalog } from "./api";
import type { ChatState } from "./chatStore";

export type Choice = { model: string; effort: string | null };

/** The saved choice if the CLI still offers it, else the default model and its default effort. */
export function resolveChoice(cat: Catalog | null, saved?: Choice | null): Choice | null {
  if (!cat || cat.models.length === 0) return null;
  const savedModel = saved ? cat.models.find((m) => m.id === saved.model) : undefined;
  const m = savedModel ?? cat.models.find((x) => x.is_default) ?? cat.models[0];
  const def = m.default_effort && m.efforts.includes(m.default_effort) ? m.default_effort : null;
  if (savedModel && saved && (saved.effort === null || m.efforts.includes(saved.effort))) return { model: m.id, effort: saved.effort ?? def };
  return { model: m.id, effort: def };
}

export function effortsFor(cat: Catalog | null, modelId: string): string[] {
  return cat?.models.find((m) => m.id === modelId)?.efforts ?? [];
}

/** "GPT-A · max" — names only, no descriptions. */
export function chipLabel(cat: Catalog | null, c: Choice | null): string {
  if (!c) return "";
  const name = cat?.models.find((m) => m.id === c.model)?.name ?? c.model;
  return c.effort ? `${name} · ${c.effort}` : name;
}

/** Switching agent opens a new chat; not while the current one is answering. */
export function canSwitchAgent(chat: ChatState): boolean {
  return !chat.running;
}

/** Whether the chosen model accepts images (unknown → let the agent decide). */
export function imagesAllowed(cat: Catalog | null, c: Choice | null): boolean {
  const m = c && cat?.models.find((x) => x.id === c.model);
  return m ? m.images : true;
}
