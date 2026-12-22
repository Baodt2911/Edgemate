import type { Msg, Sending } from "./chatStore";

/** `parked`: its turn was stopped or failed, so a refusal leaves it to the user. */
export interface Entry extends Sending { convId: string; taken: boolean; parked: boolean }

/** The messages on their way into running answers. One the agent took stays (with its images) only
 *  while a chat read that began before that is still under way: its snapshot may lack the message. */
export function createSendings() {
  let list: Entry[] = [];
  let reading = 0;
  const forgetTaken = () => { if (!reading) list = list.filter((x) => !x.taken); };
  return {
    add(convId: string, m: Msg, nth: number): Entry {
      const e: Entry = { convId, m, nth, taken: false, parked: false };
      list.push(e);
      return e;
    },
    /** What a snapshot of this chat may lack. */
    of: (convId: string): Entry[] => list.filter((x) => x.convId === convId),
    took(e: Entry) { e.taken = true; forgetTaken(); },
    /** The agent refused it. False when its chat was deleted meanwhile: nothing is left to do. */
    refused(e: Entry): boolean {
      const known = list.includes(e);
      list = list.filter((x) => x !== e);
      return known;
    },
    park(convId: string) { for (const x of list) if (x.convId === convId) x.parked = true; },
    /** A chat was deleted (`*`: all of them). */
    deleted(convId: string) { list = list.filter((x) => convId !== "*" && x.convId !== convId); },
    /** Run a chat read; its caller shows the snapshot before the taken ones are let go. */
    async read<T>(f: () => Promise<T>): Promise<T> {
      reading++;
      // Counted until its caller has shown the snapshot.
      try { return await f(); } finally { setTimeout(() => { reading--; forgetTaken(); }); }
    },
  };
}
