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

/** `lateStop`: a Stop pressed before the acknowledgment is sent again to the turn it got. */
export function createTurnTracker(lateStop: (id: number, conv: string | null) => void = () => {}) {
  let cur: TurnTarget = { req: null, id: null, settled: true };
  let stopAsked: TurnTarget | null = null;
  return {
    begin(p: Promise<number>, req: number, conv: string | null = null) {
      const mine: TurnTarget = { req, id: null, settled: false };
      cur = mine;
      p.then(
        (id) => {
          if (stopAsked === mine) { stopAsked = null; lateStop(id, conv); }
          if (cur === mine) cur = { req, id, settled: true };
        },
        () => { if (stopAsked === mine) stopAsked = null; if (cur === mine) cur = { req, id: null, settled: true }; },
      );
    },
    /** Stop was pressed while the current send is not acknowledged yet. */
    stopRequested() {
      if (!cur.settled) stopAsked = cur;
    },
    target(): TurnTarget {
      return cur;
    },
    reset() {
      cur = { req: null, id: null, settled: true };
    },
  };
}
