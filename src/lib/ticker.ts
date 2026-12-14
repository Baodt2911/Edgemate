/** A clock that runs only while something on screen needs it (a popover or band showing times). */
export function createTicker(onTick: () => void, ms = 30_000) {
  let timer: ReturnType<typeof setInterval> | undefined;
  return {
    setActive(on: boolean) {
      if (on && timer === undefined) timer = setInterval(onTick, ms);
      else if (!on && timer !== undefined) { clearInterval(timer); timer = undefined; }
    },
  };
}
