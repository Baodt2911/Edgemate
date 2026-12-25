import { describe, it, expect, vi, afterEach, beforeEach } from "vitest";
import { mount, unmount, flushSync, tick } from "svelte";
import type { AppConfig, ProviderStatus } from "#lib/api";

const api = vi.hoisted(() => ({
  setConfig: vi.fn(),
  chooseDefaultFolder: vi.fn(),
  setAutostart: vi.fn(),
  refreshProvider: vi.fn(),
  logout: vi.fn(),
  setDockWidth: vi.fn(),
  setHotkey: vi.fn(),
  defaultHotkeys: vi.fn(),
  setPermission: vi.fn(),
  checkUpdate: vi.fn(),
  macPushStatus: vi.fn(),
  openAccessibilitySettings: vi.fn(),
}));
vi.mock("#lib/api", () => api);
const { default: Settings } = await import("./Settings.svelte");

const cfg = (o: Partial<AppConfig> = {}): AppConfig => ({
  hotkey_toggle: "Ctrl+Alt+A", dock_width: 420, language: "vi", default_agent: "agy", default_cwd: "/home/u", last_agent: "claude",
  choices: {}, hotkey_new_chat: "Ctrl+N", hotkey_model: "Ctrl+Shift+M", glass_opacity: 100, show_quota: true, autostart: false, auto_update_check: true, notifications: true, mac_push_windows: true,
  permissions: { claude: "full", codex: "full", agy: "full" }, ...o,
});
const prov = (agent: ProviderStatus["agent"], o: Partial<ProviderStatus> = {}): ProviderStatus => ({ agent, auth_status: "signed_in", version: "1.2.3", plan: null, login: "idle", ...o });

let app: ReturnType<typeof mount> | null = null;
let props: Record<string, unknown>;
function render(over: Record<string, unknown> = {}) {
  props = { lang: "vi", cfg: cfg(), providers: [prov("agy"), prov("codex"), prov("claude")], bounds: { min_width: 320, max_width: 960 }, glassAvailable: true,
    tried: null, onclose: vi.fn(), onconfig: vi.fn(), onprovider: vi.fn(), onlogin: vi.fn(), oncancel: vi.fn(), ontoast: vi.fn(), ...over };
  app = mount(Settings, { target: document.body, props: props as never });
  flushSync();
}
const q = <T extends Element = HTMLElement>(s: string) => document.body.querySelector<T>(s)!;
const tab = (name: string) => { [...document.body.querySelectorAll<HTMLElement>("[role=tab]")].find((b) => b.textContent!.trim() === name)!.click(); flushSync(); };
const change = (el: HTMLInputElement | HTMLSelectElement, v: string | boolean) => {
  if (typeof v === "boolean") (el as HTMLInputElement).checked = v; else el.value = v;
  el.dispatchEvent(new Event("change", { bubbles: true }));
  flushSync();
};
const pickSeg = (group: string, v: string) => {
  q<HTMLButtonElement>(`${group} button[data-value="${v}"]`).click();
  flushSync();
};
const flush = async () => { for (let i = 0; i < 3; i++) { await tick(); await Promise.resolve(); } flushSync(); };

beforeEach(() => {
  Object.values(api).forEach((f) => f.mockReset());
  api.setConfig.mockImplementation(async (p: Partial<AppConfig>) => ({ ...(props.cfg as AppConfig), ...p }));
  api.refreshProvider.mockImplementation(async (a: string) => prov(a as never));
  api.defaultHotkeys.mockResolvedValue({ toggle: "Ctrl+Alt+A", new_chat: "Ctrl+N", model: "Ctrl+Shift+M" });
});
afterEach(() => { if (app) unmount(app); app = null; document.body.innerHTML = ""; });

describe("Settings general tab", () => {
  it("language_change_calls_set_config_and_applies_returned_config", async () => {
    render();
    pickSeg(".lang", "en");
    await flush();
    expect(api.setConfig).toHaveBeenCalledWith({ language: "en" });
    expect((props.onconfig as ReturnType<typeof vi.fn>).mock.calls[0][0].language).toBe("en");
  });
  it("system_language_uses_navigator_language", async () => {
    const nav = vi.spyOn(navigator, "language", "get").mockReturnValue("vi-VN");
    render({ cfg: cfg({ language: "en" }), lang: "en" });
    pickSeg(".lang", "system");
    await flush();
    expect(api.setConfig).toHaveBeenCalledWith({ language: "system" });
    // the page works out the actual language from the browser one
    const { detectLanguage } = await import("#lib/i18n");
    expect(detectLanguage(navigator.language)).toBe("vi");
    nav.mockRestore();
  });
  it("default_agent_saved_via_patch", async () => {
    render();
    pickSeg(".defagent", "codex");
    await flush();
    expect(api.setConfig).toHaveBeenCalledWith({ default_agent: "codex" });
  });
  it("glass_slider_saves_clamped_value_and_disabled_without_glass", async () => {
    const onglasspreview = vi.fn();
    render({ onglasspreview });
    const s = q<HTMLInputElement>("input.glass");
    expect(s.disabled).toBe(false);
    s.value = "60";
    s.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    expect(onglasspreview).toHaveBeenLastCalledWith(60);
    change(s, "250");
    await flush();
    expect(onglasspreview).toHaveBeenLastCalledWith(null);
    expect(api.setConfig).toHaveBeenCalledWith({ glass_opacity: 100 });
    unmount(app!); document.body.innerHTML = "";
    render({ glassAvailable: false });
    expect(q<HTMLInputElement>("input.glass").disabled).toBe(true);
    expect(document.body.textContent).toContain("Kính không khả dụng trên máy này");
  });
  it("glass_slider_reverts_when_save_fails", async () => {
    api.setConfig.mockRejectedValueOnce("nope");
    const onglasspreview = vi.fn();
    render({ cfg: cfg({ glass_opacity: 80 }), onglasspreview });
    const s = q<HTMLInputElement>("input.glass");
    change(s, "25");
    await flush();
    expect(onglasspreview).toHaveBeenLastCalledWith(null);
    expect(q<HTMLInputElement>("input.glass").value).toBe("80");
    expect(props.ontoast).toHaveBeenCalledWith("Không lưu được thay đổi");
  });
  it("show_quota_toggle_saves", async () => {
    render();
    const sw = q<HTMLInputElement>("input.showquota");
    expect(sw.getAttribute("role")).toBe("switch");
    expect(sw.classList.contains("sw")).toBe(true);
    change(sw, false);
    await flush();
    expect(api.setConfig).toHaveBeenCalledWith({ show_quota: false });
  });
  it("the_update_switch_patches_auto_update_check", async () => {
    render();
    const sw = q<HTMLInputElement>("input.autoupdate");
    expect(sw.getAttribute("role")).toBe("switch");
    expect(sw.checked).toBe(true);
    change(sw, false);
    await flush();
    expect(api.setConfig).toHaveBeenCalledWith({ auto_update_check: false });
  });
  it("the_notifications_switch_saves", async () => {
    render();
    const sw = q<HTMLInputElement>("input.notifications");
    expect(sw.getAttribute("role")).toBe("switch");
    expect(sw.checked).toBe(true);
    change(sw, false);
    await flush();
    expect(api.setConfig).toHaveBeenCalledWith({ notifications: false });
  });
  describe("macos_push_windows", () => {
    const asMac = () => vi.spyOn(window.navigator, "userAgent", "get").mockReturnValue("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15");
    afterEach(() => vi.restoreAllMocks());
    it("is_hidden_off_macos", async () => {
      render();
      await flush();
      expect(document.body.querySelector("input.macpush")).toBeNull();
      expect(api.macPushStatus).not.toHaveBeenCalled();
    });
    it("shows_the_switch_on_a_mac_and_saves_it", async () => {
      asMac();
      api.macPushStatus.mockResolvedValue("on");
      render();
      await flush();
      const sw = q<HTMLInputElement>("input.macpush");
      expect(sw.getAttribute("role")).toBe("switch");
      expect(sw.checked).toBe(true);
      expect(document.body.querySelector(".pushhint")).toBeNull();
      change(sw, false);
      await flush();
      expect(api.setConfig).toHaveBeenCalledWith({ mac_push_windows: false });
    });
    it("a_rejected_save_puts_the_switch_back_and_says_so", async () => {
      asMac();
      api.macPushStatus.mockResolvedValue("on");
      api.setConfig.mockRejectedValue("io");
      render({ lang: "en" });
      await flush();
      const sw = q<HTMLInputElement>("input.macpush");
      change(sw, false);
      await flush();
      expect(sw.checked).toBe(true);
      expect((props.ontoast as ReturnType<typeof vi.fn>)).toHaveBeenCalled();
    });
    it("a_failed_open_of_the_pane_is_reported", async () => {
      asMac();
      api.macPushStatus.mockResolvedValue("needs_permission");
      api.openAccessibilitySettings.mockRejectedValue("nope");
      render({ lang: "en" });
      await flush();
      q<HTMLButtonElement>("button.openax").click();
      await flush();
      expect((props.ontoast as ReturnType<typeof vi.fn>)).toHaveBeenCalledWith("Could not open System Settings.");
    });
    it("the_hint_going_away_does_not_drop_the_keyboard_focus", async () => {
      asMac();
      api.macPushStatus.mockResolvedValue("needs_permission");
      render({ lang: "en" });
      await flush();
      const btn = q<HTMLButtonElement>("button.openax");
      btn.focus();
      expect(document.activeElement).toBe(btn);
      api.macPushStatus.mockResolvedValue("on"); // granted in System Settings
      window.dispatchEvent(new Event("focus"));
      await flush();
      expect(document.body.querySelector(".pushhint")).toBeNull();
      expect(document.activeElement).toBe(q(".settings"));
    });
    it("explains_the_missing_permission_and_opens_the_pane", async () => {
      asMac();
      api.macPushStatus.mockResolvedValue("needs_permission");
      api.openAccessibilitySettings.mockResolvedValue(null);
      render({ lang: "en" });
      await flush();
      expect(q(".pushhint").textContent).toContain("Needs Accessibility permission.");
      q<HTMLButtonElement>("button.openax").click();
      await flush();
      expect(api.openAccessibilitySettings).toHaveBeenCalledTimes(1);
    });
  });
  it("check_now_shows_up_to_date", async () => {
    api.checkUpdate.mockResolvedValue({ state: "up_to_date" });
    render({ lang: "en" });
    q<HTMLButtonElement>("button.checknow").click();
    await flush();
    expect(api.checkUpdate).toHaveBeenCalledTimes(1);
    expect(q(".updnote").textContent).toBe("Edgemate is up to date");
  });
  it("check_now_shows_the_failure_line", async () => {
    api.checkUpdate.mockResolvedValue({ state: "failed", reason: "check_failed" });
    render({ lang: "en" });
    q<HTMLButtonElement>("button.checknow").click();
    await flush();
    expect(q(".updnote").textContent).toBe("Could not check for updates");
  });
  it("check_now_with_an_update_names_the_version", async () => {
    api.checkUpdate.mockResolvedValue({ state: "available", version: "0.2.0", kind: "in_app" });
    render({ lang: "en" });
    q<HTMLButtonElement>("button.checknow").click();
    await flush();
    expect(q(".updnote").textContent).toBe("Edgemate 0.2.0 is available");
  });
  it("autostart_failure_reverts_the_switch", async () => {
    api.setAutostart.mockRejectedValue("boom");
    render();
    const box = q<HTMLInputElement>("input.autostart");
    expect(box.getAttribute("role")).toBe("switch");
    expect(box.classList.contains("sw")).toBe(true);
    change(box, true);
    expect(api.setAutostart).toHaveBeenCalledWith(true);
    await flush();
    expect(q<HTMLInputElement>("input.autostart").checked).toBe(false);
    expect(props.ontoast).toHaveBeenCalled();
  });
  it("choose_folder_cancel_keeps_value", async () => {
    api.chooseDefaultFolder.mockResolvedValue(null);
    render();
    q("button.pickfolder").click();
    await flush();
    expect(q(".folderval").textContent).toBe("/home/u");
    expect(q(".folderval bdi").textContent).toBe("/home/u");
    expect(props.onconfig).not.toHaveBeenCalled();
  });
  it("choose_folder_applies_returned_config", async () => {
    api.chooseDefaultFolder.mockResolvedValue(cfg({ default_cwd: "/work" }));
    render();
    q("button.pickfolder").click();
    await flush();
    expect((props.onconfig as ReturnType<typeof vi.fn>).mock.calls[0][0].default_cwd).toBe("/work");
  });
  it("back_button_closes", () => {
    render();
    q("button.sback").click();
    expect(props.onclose).toHaveBeenCalled();
  });
});

describe("Settings width slider", () => {
  it("width_slider_previews_on_input_and_commits_on_change", async () => {
    api.setDockWidth.mockImplementation(async (w: number) => w);
    render();
    const s = q<HTMLInputElement>("input.dwidth");
    expect([s.min, s.max, s.value]).toEqual(["320", "960", "420"]);
    s.value = "500";
    s.dispatchEvent(new Event("input", { bubbles: true }));
    flushSync();
    expect(api.setDockWidth).toHaveBeenLastCalledWith(500, false);
    expect(q(".dwval").textContent).toBe("500 px");
    s.dispatchEvent(new Event("change", { bubbles: true }));
    await flush();
    expect(api.setDockWidth).toHaveBeenLastCalledWith(500, true);
  });
  it("width_row_is_absent_without_bounds", () => {
    render({ bounds: null });
    expect(document.body.querySelector("input.dwidth")).toBeNull();
  });
  it("width_slider_follows_the_stored_width", () => {
    render({ cfg: cfg({ dock_width: 640 }) });
    expect(q<HTMLInputElement>("input.dwidth").value).toBe("640");
  });
});

describe("Settings shortcut recording", () => {
  const fields = () => [...document.body.querySelectorAll<HTMLButtonElement>("button.hkfield")];
  it("starting_a_second_field_stops_the_first_and_the_key_goes_to_the_second", async () => {
    api.setHotkey.mockImplementation(async (_a: string, spec: string) => ({ ...(props.cfg as AppConfig), hotkey_model: spec }));
    const onrecording = vi.fn();
    render({ onrecording });
    tab("Phím tắt");
    const [first, second, third] = fields();
    first.click(); flushSync();
    second.click(); flushSync();
    expect(fields().map((f) => f.classList.contains("rec"))).toEqual([false, true, false]);
    expect(onrecording).toHaveBeenLastCalledWith(true);
    window.dispatchEvent(new KeyboardEvent("keydown", { code: "KeyK", key: "k", ctrlKey: true, altKey: true, bubbles: true, cancelable: true }));
    await flush();
    expect(api.setHotkey).toHaveBeenCalledTimes(1);
    expect(api.setHotkey).toHaveBeenCalledWith("new_chat", "Ctrl+Alt+K");
    expect(fields().some((f) => f.classList.contains("rec"))).toBe(false);
    expect(onrecording).toHaveBeenLastCalledWith(false);
    void third;
  });
  it("leaving_the_tab_or_the_panel_while_recording_clears_the_dock_flag", () => {
    const onrecording = vi.fn();
    render({ onrecording });
    tab("Phím tắt");
    fields()[0].click(); flushSync();
    expect(onrecording).toHaveBeenLastCalledWith(true);
    tab("Chung");
    expect(onrecording).toHaveBeenLastCalledWith(false);
    tab("Phím tắt");
    fields()[2].click(); flushSync();
    expect(onrecording).toHaveBeenLastCalledWith(true);
    unmount(app!); app = null;
    expect(onrecording).toHaveBeenLastCalledWith(false);
  });
});

describe("Settings provider tab", () => {
  it("provider_card_shows_plan_suffix_only_when_known", () => {
    render({ providers: [prov("agy"), prov("codex", { plan: "team" }), prov("claude")] });
    tab("Provider");
    expect(q('.pcard[data-agent="codex"] .pstatus').textContent).toBe("đã đăng nhập · Team");
    expect(q('.pcard[data-agent="claude"] .pstatus').textContent).toBe("đã đăng nhập");
  });
  it("api_key_plan_is_labelled", () => {
    render({ providers: [prov("agy"), prov("codex", { plan: "api_key" }), prov("claude", { plan: "bedrock" })] });
    tab("Provider");
    expect(q('.pcard[data-agent="codex"] .pstatus').textContent).toBe("đã đăng nhập · API key");
    expect(q('.pcard[data-agent="claude"] .pstatus').textContent).toBe("đã đăng nhập · Bedrock");
  });
  it("not_installed_card_has_which_command", () => {
    render({ providers: [prov("agy"), prov("codex", { auth_status: "not_found", version: null }), prov("claude")] });
    tab("Provider");
    const c = q('.pcard[data-agent="codex"]');
    expect(c.textContent).toContain("chưa cài");
    expect(c.querySelector("code")!.textContent).toBe("which codex");
  });
  it("not_installed_card_also_says_how_to_install", () => {
    render({ providers: [prov("agy", { auth_status: "not_found", version: null }), prov("codex", { auth_status: "not_found", version: null }), prov("claude")],
      hints: { codex: { command: "npm install -g @openai/codex", url: null }, agy: { command: null, url: "https://antigravity.google/product/antigravity-cli" } } });
    tab("Provider");
    const codes = (k: string) => [...q(`.pcard[data-agent="${k}"]`).querySelectorAll("code")].map((c) => c.textContent);
    expect(codes("codex")).toEqual(["which codex", "npm install -g @openai/codex"]);
    expect(q('.pcard[data-agent="codex"]').textContent).toContain("Cài bằng npm");
    expect(codes("agy")).toEqual(["which agy", "https://antigravity.google/product/antigravity-cli"]);
    expect(q('.pcard[data-agent="agy"]').textContent).toContain("Trang tải chính chủ");
    expect(codes("claude")).not.toContain("npm install -g @anthropic-ai/claude-code");
  });
  it("login_waiting_shows_cancel", () => {
    render({ providers: [prov("agy"), prov("codex", { auth_status: "signed_out", login: "waiting" }), prov("claude")] });
    tab("Provider");
    const c = q('.pcard[data-agent="codex"]');
    expect(c.textContent).toContain("Đang chờ đăng nhập trong trình duyệt…");
    [...c.querySelectorAll("button")].find((b) => b.textContent === "Huỷ")!.click();
    expect(props.oncancel).toHaveBeenCalledWith("codex");
  });
  it("logout_asks_for_confirmation_first", async () => {
    api.logout.mockResolvedValue(undefined);
    render();
    tab("Provider");
    q('.pcard[data-agent="codex"] button.plogout').click();
    flushSync();
    expect(api.logout).not.toHaveBeenCalled();
    expect(q(".pconfirm").textContent).toContain("Đăng xuất Codex? Các chat Codex đang chạy sẽ dừng.");
    q(".pconfirm button.yes").click();
    await flush();
    expect(api.logout).toHaveBeenCalledWith("codex");
  });
  it("logout_errors_are_told_apart", async () => {
    for (const [err, text] of [["busy", "đang có một lượt trả lời"], ["not_found", "Không tìm thấy CLI"], ["failed", "Không đăng xuất được"]] as const) {
      api.logout.mockRejectedValueOnce(err);
      render();
      tab("Provider");
      q('.pcard[data-agent="codex"] button.plogout').click();
      flushSync();
      q(".pconfirm button.yes").click();
      await flush();
      const last = (props.ontoast as ReturnType<typeof vi.fn>).mock.calls.at(-1)![0] as string;
      expect(last, err).toContain(text);
      unmount(app!); app = null; document.body.innerHTML = "";
    }
  });
  it("a_failed_settings_save_does_not_say_the_message_was_not_sent", async () => {
    api.setConfig.mockRejectedValueOnce("x");
    render();
    pickSeg(".lang", "en");
    await flush();
    const msg = (props.ontoast as ReturnType<typeof vi.fn>).mock.calls.at(-1)![0] as string;
    expect(msg).toBe("Không lưu được thay đổi");
    expect(msg).not.toContain("Tin nhắn");
  });
  it("logout_confirmation_can_be_cancelled", () => {
    render();
    tab("Provider");
    q('.pcard[data-agent="codex"] button.plogout').click();
    flushSync();
    q(".pconfirm button.no").click();
    flushSync();
    expect(document.body.querySelector(".pconfirm")).toBeNull();
    expect(api.logout).not.toHaveBeenCalled();
  });
  it("opening_the_provider_tab_reads_every_agent_and_other_tabs_do_not", async () => {
    api.refreshProvider.mockImplementation(async (a: string) => prov(a as never));
    render();
    tab("Phím tắt");
    tab("Chung");
    await flush();
    expect(api.refreshProvider).not.toHaveBeenCalled();
    tab("Provider");
    await flush();
    expect(api.refreshProvider.mock.calls.map((c: unknown[]) => c[0]).sort()).toEqual(["agy", "claude", "codex"]);
    expect(props.onprovider).toHaveBeenCalledTimes(3);
  });
  it("refresh_button_calls_refresh_provider", async () => {
    api.refreshProvider.mockResolvedValue(prov("claude"));
    render();
    tab("Provider");
    q('.pcard[data-agent="claude"] button.prefresh').click();
    await flush();
    expect(api.refreshProvider).toHaveBeenCalledWith("claude");
    expect(props.onprovider).toHaveBeenCalled();
  });
  it("signed_out_card_has_sign_in_button", () => {
    render({ providers: [prov("agy"), prov("codex", { auth_status: "signed_out" }), prov("claude")] });
    tab("Provider");
    expect(q('.pcard[data-agent="claude"] .pstatus').classList.contains("ok")).toBe(true);
    expect(q('.pcard[data-agent="codex"] .pstatus').classList.contains("off")).toBe(true);
    const btn = q('.pcard[data-agent="codex"] button.plogin');
    expect(btn.classList.contains("pri")).toBe(true);
    btn.click();
    expect(props.onlogin).toHaveBeenCalledWith("codex");
  });
  it("no_email_is_ever_rendered", () => {
    render({ providers: [prov("agy"), prov("codex", { plan: "plus", email: "me@example.com", org: "Acme" } as never), prov("claude")] });
    tab("Provider");
    expect(document.body.textContent).not.toMatch(/@|Acme/);
  });
});

describe("Settings permission modes", () => {
  it("each provider card offers its agent's modes, the current one chosen", async () => {
    render({ cfg: cfg({ permissions: { claude: "accept_edits", codex: "full", agy: "full" } }) });
    tab("Provider");
    await flush();
    const modes = (a: string) => [...document.querySelectorAll(`.pcard[data-agent="${a}"] .perm button`)].map((b) => b.getAttribute("data-value"));
    expect(modes("claude")).toEqual(["ask", "accept_edits", "approve_for_me", "full"]);
    expect(modes("codex")).toEqual(["ask", "accept_edits", "approve_for_me", "full"]);
    expect(modes("agy")).toEqual(["ask", "full"]);
    expect(q('.pcard[data-agent="claude"] .perm button[data-value="accept_edits"]').getAttribute("aria-checked")).toBe("true");
  });
  it("a mode Rust refuses says so", async () => {
    api.setPermission.mockRejectedValue("invalid");
    render();
    tab("Provider");
    await flush();
    q<HTMLButtonElement>('.pcard[data-agent="codex"] .perm button[data-value="ask"]').click();
    await flush();
    expect((props.ontoast as ReturnType<typeof vi.fn>).mock.calls.at(-1)![0]).toBe("Không lưu được quyền");
  });
  it("picking a mode saves only that agent's mode", async () => {
    api.setPermission.mockImplementation(async (a: string, m: string) => ({ ...(props.cfg as AppConfig), permissions: { ...(props.cfg as AppConfig).permissions, [a]: m } }));
    render();
    tab("Provider");
    await flush();
    q<HTMLButtonElement>('.pcard[data-agent="codex"] .perm button[data-value="ask"]').click();
    await flush();
    expect(api.setPermission).toHaveBeenCalledWith("codex", "ask");
    expect((props.onconfig as ReturnType<typeof vi.fn>).mock.calls.at(-1)![0].permissions.codex).toBe("ask");
  });
});
