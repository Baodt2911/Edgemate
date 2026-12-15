import { expect, test } from "vitest";
import { activityLabel, summarizeActivity } from "./activity";

test("summarize counts commands and file edits", () => {
  expect(summarizeActivity([{ kind: "command" }, { kind: "file_edit" }, { kind: "command" }, { kind: "other" }])).toEqual({ commands: 2, files: 1, others: 1 });
});

test("activity label", () => {
  expect(activityLabel({ commands: 3, files: 0, others: 0 }, "vi")).toBe("Đã chạy 3 lệnh");
  expect(activityLabel({ commands: 1, files: 2, others: 0 }, "en")).toBe("Ran 1 command · edited 2 files");
  expect(activityLabel({ commands: 0, files: 0, others: 0 }, "en")).toBe("");
  expect(activityLabel({ commands: 0, files: 0, others: 1 }, "en")).toBe("Used 1 tool");
  expect(activityLabel({ commands: 2, files: 0, others: 3 }, "vi")).toBe("Đã chạy 2 lệnh · đã dùng 3 công cụ");
});
