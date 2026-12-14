import { expect, test } from "vitest";
import { allKeys, detectLanguage, t } from "./i18n";

test("detectLanguage", () => {
  expect(detectLanguage("vi-VN")).toBe("vi");
  expect(detectLanguage("en-US")).toBe("en");
  expect(detectLanguage("fr")).toBe("en");
});

test("t has both languages for every key", () => {
  for (const k of allKeys) {
    expect(t(k, "vi")).not.toBe(k);
    expect(t(k, "en")).not.toBe(k);
  }
});

test("t fills variables", () => {
  expect(t("newChatWith", "en", { agent: "Codex" })).toContain("Codex");
});

import { noticeText as nt } from "./i18n";
import { it as it2, expect as ex2 } from "vitest";
it2("switch and moved notices have their own text", () => {
  ex2(nt("switched:claude", "vi", (a) => (a === "claude" ? "Claude" : a))).toBe("Đã chuyển sang Claude");
  ex2(nt("switched:codex", "en", () => "Codex")).toBe("Switched to Codex");
  ex2(nt("context_moved", "en")).toContain("new session");
});

test("err_quota_exceeded exists in both languages", () => {
  expect(t("err_quota_exceeded", "vi")).toBe("Tài khoản đã hết quota của khung giới hạn hiện tại.");
  expect(t("err_quota_exceeded", "en")).toBe("The account has used up the current quota window.");
});
