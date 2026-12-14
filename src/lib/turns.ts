/** The turn a Stop must reach: the id returned by the most recent send of this chat. A Stop
 *  pressed before that send is acknowledged waits for it; an older send's late answer is ignored. */
export function createTurnTracker() {
  let latest: Promise<number | null> = Promise.resolve(null);
  return {
    begin(p: Promise<number>) {
      latest = p.then((id) => id, () => null);
    },
    stopTarget(): Promise<number | null> {
      return latest;
    },
    reset() {
      latest = Promise.resolve(null);
    },
  };
}
