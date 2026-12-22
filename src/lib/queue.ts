import type { AgentKind } from "./api";
import type { Att } from "./attachments";

/** Messages typed while an answer runs: they go one per turn, in order, unless paused. */
export interface Queued {
  id: string;
  raw: string;
  atts: Att[];
  /** The agent whose answer it was sent into and that did not take it: no other gets it by itself. */
  agent?: AgentKind;
}
export interface Queue { items: Queued[]; paused: boolean }

export const MAX_QUEUED = 10;

export const emptyQueue = (): Queue => ({ items: [], paused: false });

/** The queue with this message at its end; null when it is full or the message is empty. */
export function enqueue(q: Queue, id: string, raw: string, atts: Att[]): Queue | null {
  if (q.items.length >= MAX_QUEUED || (!raw.trim() && atts.length === 0)) return null;
  return { ...q, items: [...q.items, { id, raw, atts }] };
}

/** Take one message out (to send it, or to edit it in the composer). */
export function take(q: Queue, id: string): { item: Queued | null; queue: Queue } {
  const item = q.items.find((i) => i.id === id) ?? null;
  return { item, queue: item ? remove(q, id) : q };
}

export function remove(q: Queue, id: string): Queue {
  const items = q.items.filter((i) => i.id !== id);
  return { items, paused: items.length > 0 && q.paused };
}

/** After an error or a Stop the queue waits for the user; it keeps its messages. */
export const pause = (q: Queue): Queue => (q.items.length ? { ...q, paused: true } : q);
export const resume = (q: Queue): Queue => ({ ...q, paused: false });

/** The message to send when the turn ends, if the queue may go on. */
export const firstReady = (q: Queue): Queued | null => (q.paused ? null : (q.items[0] ?? null));

/** The first line of the text (image tokens and the count are shown apart). */
export const preview = (i: Queued): string => i.raw.split("\n")[0] ?? "";
