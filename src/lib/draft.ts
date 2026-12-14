import { plainText, syncTokens, type Att } from "./attachments";

/** Send what the composer holds. Tokens are re-synced first (a deleted token drops its image);
 *  the composer is cleared only if the send was accepted, so a refused send loses nothing. */
export function submitDraft(text: string, atts: Att[], send: (text: string, atts: Att[]) => boolean): { text: string; atts: Att[] } {
  const s = syncTokens(text, atts);
  const v = s.text.trim();
  if (!v && s.atts.length === 0) return { text, atts };
  return send(plainText(v), s.atts) ? { text: "", atts: [] } : { text, atts };
}

export interface Serial {
  <T>(job: () => Promise<T>): Promise<T>;
  pending(): number;
}

/** Run async jobs strictly one after another (image saves keep their paste order). */
export function createSerial(): Serial {
  let tail: Promise<unknown> = Promise.resolve();
  let n = 0;
  const run = (<T>(job: () => Promise<T>): Promise<T> => {
    n++;
    const p = tail.then(job);
    tail = p.then(() => {}, () => {});
    return p.finally(() => { n--; });
  }) as Serial;
  run.pending = () => n;
  return run;
}
