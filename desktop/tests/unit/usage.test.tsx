import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";

import { App } from "../../src/app/App";
import { useEditors } from "../../src/stores/editors";
import { assignSlots, largest } from "../../src/usage/Donut";
import { sampleOf } from "../../src/usage/history";
import { eventRows, memoryParts, programRows } from "../../src/usage/UsageEditor";
import { mockBackend } from "./backend";
import { hardwareFixture, processFixture } from "./fixtures";

describe("usage charts", () => {
  it("fold small parts together without losing any", () => {
    const totals = new Map(Array.from({ length: 8 }, (_, i) => [`p${i}`, i + 1]));
    const parts = largest(totals);
    expect(parts.map(({ name }) => name)).toEqual(["p7", "p6", "p5", "p4", "p3", "Other"]);
    expect(parts.reduce((sum, { value }) => sum + value, 0)).toBe(36);
  });

  it("keep a colour while a program is shown", () => {
    const before = assignSlots(new Map(), ["a", "b", "c"]);
    const after = assignSlots(before, ["d", "c", "a"]);
    expect([after.get("a"), after.get("c"), after.get("d")]).toEqual([0, 2, 1]);
  });

  it("account for all memory", () => {
    const processes = [processFixture(1, "a.exe", { memory_bytes: 30 })];
    const parts = memoryParts(processes, 100, 50);
    expect(parts.map(({ value }) => value)).toEqual([30, 70, 50]);
  });

  it("average each program, and tell nothing measured from nothing used", () => {
    const at = (time: number, cpu: number) => ({ time, cpu: new Map([["a", cpu]]) });
    const cells = programRows([at(59_500, 10), at(60_000, 20)], 60_000)[0]?.cells;
    expect(cells?.at(-1)?.value).toBe(15);
    expect(cells?.[0]?.value).toBeNull();
  });

  it("put events into the local day and hour", () => {
    const now = new Date(2026, 5, 10, 12).getTime();
    const from = new Date(2026, 5, 9, 8, 45).getTime() * 1_000;
    const activity = [{ from, kind: "dns_query", events: 4 }];
    const rows = eventRows(activity, "", 2, now);
    expect(rows[1]?.cells[8]?.value).toBe(4);
    expect(rows[0]?.cells[12]?.value).toBe(0);
    expect(rows[0]?.cells[13]?.value).toBeNull();
    expect(eventRows(activity, "log_record", 2, now)[1]?.cells[8]?.value).toBe(0);
  });

  it("read the hardware report", () => {
    expect(sampleOf(hardwareFixture(), 1)).toMatchObject({ cpu: 25.4, memory: 75 });
  });

  it("lead from a program to its processes", async () => {
    mockBackend({ processes: [processFixture(20, "busy.exe", { cpu_percent: 12 })] });
    render(<App />);
    await screen.findByRole("tree", { name: "Explorer" });
    useEditors.getState().open({ type: "usage" });
    const [program] = await screen.findAllByRole("button", { name: /busy\.exe ?12%/ });
    if (program) await userEvent.click(program);
    expect(await screen.findByLabelText("Filter processes")).toHaveProperty("value", "busy.exe");
  });
});
