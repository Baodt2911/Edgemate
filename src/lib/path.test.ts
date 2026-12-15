import { describe, expect, it } from "vitest";
import { folderName } from "./path";

describe("folderName", () => {
  it("folder_name_splits_windows_and_posix", () => {
    expect(folderName("C:\\Users\\a\\proj")).toBe("proj");
    expect(folderName("C:\\Users\\a\\proj\\")).toBe("proj");
    expect(folderName("/home/u/p/")).toBe("p");
    expect(folderName("")).toBeNull();
    expect(folderName("///")).toBeNull();
  });
});
