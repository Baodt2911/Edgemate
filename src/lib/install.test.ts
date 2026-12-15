import { describe, expect, it } from "vitest";
import { installLine } from "./install";

describe("installLine", () => {
  it("install_line_shows_command_and_says_node_is_needed", () => {
    const h = { command: "npm install -g @anthropic-ai/claude-code", url: null };
    const en = installLine(h, "en");
    expect(en).toContain("npm install -g @anthropic-ai/claude-code");
    expect(en).toContain("Node.js");
    const vi = installLine(h, "vi");
    expect(vi).toContain("npm install -g @anthropic-ai/claude-code");
    expect(vi).toContain("Node.js");
  });

  it("install_line_for_url_only_agent", () => {
    const h = { command: null, url: "https://antigravity.google/product/antigravity-cli" };
    const en = installLine(h, "en");
    expect(en).toContain("https://antigravity.google/product/antigravity-cli");
    expect(en).toContain("Official download page");
    const vi = installLine(h, "vi");
    expect(vi).toContain("https://antigravity.google/product/antigravity-cli");
    expect(vi).toContain("Trang tải chính chủ");
    expect(installLine({ command: null, url: null }, "en")).toBeNull();
  });
});
