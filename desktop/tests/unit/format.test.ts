import { describe, expect, it } from "vitest";

import { formatBytes, formatTimestamp } from "../../src/utils/format";

describe("formatBytes", () => {
  it.each([
    [0, "0 bytes"],
    [1023, "1,023 bytes"],
    [1024, "1 KB"],
    [5_452_595, "5.2 MB"],
    [2 ** 50, "1,024 TB"],
  ])("formats %d", (bytes, expected) => {
    expect(formatBytes(bytes)).toBe(expected);
  });
});

describe("formatTimestamp", () => {
  it("reads backend microseconds", () => {
    const micros = new Date(2026, 0, 2, 3, 4, 5).getTime() * 1000;
    expect(formatTimestamp(micros)).toBe("2026-01-02 03:04:05");
  });
});
