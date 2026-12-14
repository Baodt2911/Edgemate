import type { Catalog } from "./api";
import type { ChatState } from "./chatStore";

export type Choice = { model: string; effort: string | null };

/** A model's default level: the one its CLI reports, else "high" if offered, else the middle one
 *  (Claude reports no default; an empty level would leave the picker with nothing selected). */
function defaultEffort(m: Catalog["models"][number]): string | null {
  if (m.default_effort && m.efforts.includes(m.default_effort)) return m.default_effort;
  if (m.efforts.includes("high")) return "high";
  return m.efforts.length ? m.efforts[Math.floor((m.efforts.length - 1) / 2)] : null;
}

/** The saved choice if the CLI still offers it, else the default model and its default effort. */
export function resolveChoice(cat: Catalog | null, saved?: Choice | null): Choice | null {
  if (!cat || cat.models.length === 0) return null;
  const savedModel = saved ? cat.models.find((m) => m.id === saved.model) : undefined;
  const m = savedModel ?? cat.models.find((x) => x.is_default) ?? cat.models[0];
  const effort = savedModel && saved?.effort && m.efforts.includes(saved.effort) ? saved.effort : defaultEffort(m);
  return { model: m.id, effort };
}

/** The level after picking model `id`: always that model's default (the user can change it after). */
export function effortForModel(cat: Catalog | null, id: string, current: string | null): string | null {
  const m = cat?.models.find((x) => x.id === id);
  return m ? defaultEffort(m) : current;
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

/** Which catalog to keep: answers arrive out of order (a "loading" reply to an earlier request can
 *  land after the finished probe), so an older or emptier one never replaces a newer one. */
export function newerCatalog(cur: Catalog | null, next: Catalog): Catalog {
  if (!cur) return next;
  if (next.status === "loading" && cur.status !== "loading") return cur;
  if (next.fetched_at < cur.fetched_at) return cur;
  if (next.fetched_at === cur.fetched_at && next.models.length === 0 && cur.models.length > 0) return cur;
  return next;
}

/** As newerCatalog, but only for the folder the chat works in (another folder's commands and
 *  skills must not show up here). */
export function acceptCatalog(cur: Catalog | null, next: Catalog, cwd: string | null): Catalog | null {
  if (cwd && next.cwd && next.cwd !== cwd) return cur;
  return newerCatalog(cur, next);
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
