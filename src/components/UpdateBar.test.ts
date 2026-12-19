import { describe, it, expect, vi, afterEach, beforeEach } from "vitest";
import { mount, unmount, flushSync, tick } from "svelte";
import type { UpdateState } from "#lib/api";

const api = vi.hoisted(() => ({ installUpdate: vi.fn() }));
vi.mock("#lib/api", () => api);
const { default: UpdateBar } = await import("./UpdateBar.svelte");

let app: ReturnType<typeof mount> | null = null;
function render(state: UpdateState, o: { dismissed?: string | null; ondismiss?: (v: string) => void; lang?: "vi" | "en" } = {}) {
  app = mount(UpdateBar, { target: document.body, props: { lang: o.lang ?? "en", update: state, dismissed: o.dismissed ?? null, ondismiss: o.ondismiss ?? (() => {}) } });
  flushSync();
}
const bar = () => document.body.querySelector<HTMLElement>(".uband");
const btn = () => bar()!.querySelector<HTMLButtonElement>(".ugo");
const flush = async () => { for (let i = 0; i < 3; i++) { await tick(); await Promise.resolve(); } flushSync(); };

beforeEach(() => { api.installUpdate.mockReset(); api.installUpdate.mockResolvedValue(undefined); });
afterEach(() => { if (app) unmount(app); app = null; document.body.innerHTML = ""; });

describe("UpdateBar", () => {
  it("shows_the_version_and_update_for_in_app", () => {
    render({ state: "available", version: "0.2.0", kind: "in_app" });
    expect(bar()!.textContent).toContain("Edgemate 0.2.0 is available");
    expect(btn()!.textContent).toBe("Update");
    btn()!.click();
    expect(api.installUpdate).toHaveBeenCalledTimes(1);
  });

  it("shows_vietnamese_copy", () => {
    render({ state: "available", version: "0.2.0", kind: "in_app" }, { lang: "vi" });
    expect(bar()!.textContent).toContain("Đã có Edgemate 0.2.0");
    expect(btn()!.textContent).toBe("Cập nhật");
  });

  it("manual_kind_offers_download_which_rust_opens", () => {
    render({ state: "available", version: "0.2.0", kind: "manual" });
    expect(btn()!.textContent).toBe("Download");
    btn()!.click();
    expect(api.installUpdate).toHaveBeenCalledTimes(1);
  });

  it("downloading_shows_the_percent_and_no_buttons", () => {
    render({ state: "downloading", version: "0.2.0", percent: 42 });
    expect(bar()!.textContent).toContain("Downloading… 42%");
    expect(bar()!.querySelectorAll("button").length).toBe(0);
  });

  it("busy_error_shows_the_busy_line", async () => {
    api.installUpdate.mockRejectedValue("busy");
    render({ state: "available", version: "0.2.0", kind: "in_app" });
    btn()!.click();
    await flush();
    expect(bar()!.textContent).toContain("Finish or stop the running answer first");
  });

  it("other_errors_show_the_failure_line", async () => {
    api.installUpdate.mockRejectedValue("download_failed");
    render({ state: "available", version: "0.2.0", kind: "in_app" });
    btn()!.click();
    await flush();
    expect(bar()!.textContent).toContain("The update could not be installed");
  });

  it("dismiss_hides_it_for_that_version_only", () => {
    const ondismiss = vi.fn();
    render({ state: "available", version: "0.2.0", kind: "in_app" }, { ondismiss });
    bar()!.querySelector<HTMLButtonElement>(".ux")!.click();
    expect(ondismiss).toHaveBeenCalledWith("0.2.0");
    unmount(app!); document.body.innerHTML = "";
    render({ state: "available", version: "0.2.0", kind: "in_app" }, { dismissed: "0.2.0" });
    expect(bar()).toBeNull();
    unmount(app!); document.body.innerHTML = "";
    render({ state: "available", version: "0.2.1", kind: "in_app" }, { dismissed: "0.2.0" });
    expect(bar()).not.toBeNull();
  });

  it("a_failed_install_says_so_and_offers_the_release_page", () => {
    render({ state: "install_failed", version: "0.2.0" });
    expect(bar()!.textContent).toContain("The update could not be installed");
    expect(bar()!.textContent).toContain("0.2.0");
    expect(btn()!.textContent).toBe("Download");
    btn()!.click();
    expect(api.installUpdate).toHaveBeenCalledTimes(1);
  });

  it("nothing_shows_for_idle_up_to_date_or_a_failed_check", () => {
    for (const s of [{ state: "idle" }, { state: "up_to_date" }, { state: "checking" }, { state: "failed", reason: "check_failed" }] as UpdateState[]) {
      render(s);
      expect(bar()).toBeNull();
      unmount(app!); app = null; document.body.innerHTML = "";
    }
  });
});
