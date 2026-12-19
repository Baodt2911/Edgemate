import { describe, it, expect, vi, afterEach } from "vitest";
import { mount, unmount, flushSync } from "svelte";
import SignIn from "./SignIn.svelte";
import type { ProviderStatus } from "#lib/api";

let app: ReturnType<typeof mount> | null = null;
const status = (o: Partial<ProviderStatus> = {}): ProviderStatus => ({ agent: "claude", auth_status: "signed_out", version: null, plan: null, login: "manual_required", ...o });
function render(props: Record<string, unknown>) {
  app = mount(SignIn, { target: document.body, props: { lang: "en", agent: "claude", onlogin: vi.fn(), oncancel: vi.fn(), ...props } as never });
  flushSync();
}
afterEach(() => { if (app) unmount(app); app = null; document.body.innerHTML = ""; });

describe("SignIn manual command", () => {
  it("the_command_is_click_to_copy_when_the_page_can_copy", () => {
    const oncopy = vi.fn();
    render({ status: status(), oncopy });
    const b = document.body.querySelector<HTMLButtonElement>("button.hintcmd")!;
    expect(b.textContent).toContain("claude auth login");
    b.click();
    expect(oncopy).toHaveBeenCalledWith("claude auth login");
  });
  it("without_a_copy_handler_it_is_plain_text", () => {
    render({ status: status() });
    expect(document.body.querySelector("button.hintcmd")).toBeNull();
    expect(document.body.querySelector("code")!.textContent).toContain("claude auth login");
  });
});
