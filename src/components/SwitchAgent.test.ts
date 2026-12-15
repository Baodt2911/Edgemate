import { describe, it, expect, afterEach, vi } from "vitest";
import { mount, unmount, flushSync } from "svelte";
import SwitchAgent from "./SwitchAgent.svelte";

let app: ReturnType<typeof mount> | null = null;
const render = (p: { running?: boolean; onopen?: () => void } = {}) => {
  app = mount(SwitchAgent, { target: document.body, props: { lang: "en", running: p.running ?? false, onopen: p.onopen ?? (() => {}) } });
  flushSync();
  return document.querySelector<HTMLButtonElement>(".qswitch")!;
};
afterEach(() => { if (app) unmount(app); app = null; document.body.innerHTML = ""; });

describe("SwitchAgent button", () => {
  it("opens_the_model_picker_instead_of_a_menu_of_its_own", () => {
    const onopen = vi.fn();
    render({ onopen }).click(); flushSync();
    expect(onopen).toHaveBeenCalledTimes(1);
    expect(document.querySelector(".qmenu")).toBeNull();
  });
  it("is_disabled_with_a_reason_while_a_reply_runs", () => {
    const onopen = vi.fn();
    const b = render({ running: true, onopen });
    expect(b.disabled).toBe(true);
    expect(b.title).toBe("Stop the reply before switching agent");
    b.click();
    expect(onopen).not.toHaveBeenCalled();
  });
});
