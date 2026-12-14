/** The send a Stop must reach: its request id (known at once) and, once Rust acknowledged it, its
 *  turn id. A Stop before the acknowledgment stops the request (Rust then never starts it); an
 *  older send's late answer is ignored. */
export interface TurnTarget {
  req: number | null;
  id: number | null;
  /** The send was answered (with a turn id, or refused). */
  settled: boolean;
}

let lastReq = 0;
/** A request id for a send, unique in this window. */
export function nextRequestId(): number {
  lastReq = Math.max(lastReq + 1, Date.now() * 1000);
  return lastReq;
}

export function createTurnTracker() {
  let cur: TurnTarget = { req: null, id: null, settled: true };
  return {
    begin(p: Promise<number>, req: number) {
      const mine: TurnTarget = { req, id: null, settled: false };
      cur = mine;
      p.then(
        (id) => { if (cur === mine) cur = { req, id, settled: true }; },
        () => { if (cur === mine) cur = { req, id: null, settled: true }; },
      );
    },
    target(): TurnTarget {
      return cur;
    },
    reset() {
      cur = { req: null, id: null, settled: true };
    },
  };
}
