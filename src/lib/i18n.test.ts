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
