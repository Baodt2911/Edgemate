import { describe, it, expect, vi, afterEach } from "vitest";
import { createTicker } from "./ticker";

afterEach(() => vi.useRealTimers());

describe("ticker", () => {
  it("ticker_runs_only_while_active", () => {
    vi.useFakeTimers();
    const tick = vi.fn();
    const tk = createTicker(tick);
    vi.advanceTimersByTime(120_000);
    expect(tick).not.toHaveBeenCalled();
    tk.setActive(true);
    vi.advanceTimersByTime(30_000);
    expect(tick).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(60_000);
    expect(tick).toHaveBeenCalledTimes(3);
    tk.setActive(true); // already running: no second timer
    vi.advanceTimersByTime(30_000);
    expect(tick).toHaveBeenCalledTimes(4);
    tk.setActive(false);
    vi.advanceTimersByTime(120_000);
    expect(tick).toHaveBeenCalledTimes(4);
  });
});
