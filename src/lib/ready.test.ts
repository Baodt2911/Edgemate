import { describe, it, expect, vi } from "vitest";
import { whenSubscribed } from "./ready";

describe("whenSubscribed", () => {
  it("runs the show handler once listeners exist if the dock is already visible", async () => {
    let resolveSub!: () => void;
    const sub = new Promise<void>((r) => (resolveSub = r));
    const onShown = vi.fn();
    const done = whenSubscribed([sub], async () => true, onShown);
    await Promise.resolve();
    expect(onShown).not.toHaveBeenCalled();
    resolveSub();
    await done;
    expect(onShown).toHaveBeenCalledTimes(1);
  });
  it("does nothing more when the dock is hidden", async () => {
    const onShown = vi.fn();
    await whenSubscribed([Promise.resolve()], async () => false, onShown);
    expect(onShown).not.toHaveBeenCalled();
  });
});
