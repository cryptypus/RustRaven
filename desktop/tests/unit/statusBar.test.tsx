import { act, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { mockIPC } from "@tauri-apps/api/mocks";
import { Tooltip } from "radix-ui";
import { expect, it } from "vitest";

import { StatusBar } from "../../src/components/StatusBar";
import type { HardwareReport } from "../../src/ipc/bindings/HardwareReport";
import { useEditors } from "../../src/stores/editors";
import { useOverlay } from "../../src/stores/overlay";
import { useShell } from "../../src/stores/shell";
import { useSystem } from "../../src/stores/system";
import { hardwareFixture, statusFixture } from "./fixtures";

function show(hardware: HardwareReport, lost = 0) {
  const status = statusFixture();
  status.database.path = "C:\\test\\rustraven.db";
  status.database.lost_events = lost;
  useSystem.setState({ status });
  mockIPC(() => ({ method: "hardware.read", result: hardware }));
  render(
    <Tooltip.Provider>
      <StatusBar />
    </Tooltip.Provider>,
  );
}

it("shows live use and opens the overview", async () => {
  show(hardwareFixture());
  await userEvent.click(await screen.findByRole("button", { name: "25%" }));
  expect(useEditors.getState().layout.groups["1"]?.active).toBe("overview");
  expect(screen.getByRole("button", { name: "75%" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "2 KB/s" })).toBeTruthy();
});

it("marks a drive that is nearly full, and lost events", async () => {
  show(hardwareFixture(), 1_200);
  const drive = await screen.findByRole("button", { name: "C: 50 GB free" });
  expect(drive.className).toContain("text-high");
  expect(screen.getByRole("button", { name: "1,200 lost events" })).toBeTruthy();
});

it("leaves out what could not be read", async () => {
  const failed = { state: "failed", reason: "no access" } as const;
  show(hardwareFixture({ cpu: failed, gpus: failed, adapters: failed }));
  await screen.findByRole("button", { name: "75%" });
  expect(screen.queryByRole("button", { name: /25%|50%|KB\/s/ })).toBeNull();
});

it("can be customized from its context menu", async () => {
  show(hardwareFixture());
  const choose = async (name: string) => {
    await userEvent.pointer({ keys: "[MouseRight]", target: screen.getByRole("contentinfo") });
    await userEvent.click(await screen.findByRole("menuitem", { name }));
  };
  await screen.findByRole("button", { name: "25%" });
  await choose("Hide processor");
  expect(screen.queryByRole("button", { name: "25%" })).toBeNull();
  await choose("Show labels");
  expect(screen.getByRole("button", { name: "Memory 75%" })).toBeTruthy();
  expect(useShell.getState().layout.status).toEqual({ hidden: ["cpu"], labels: true });
  await choose("Reset status bar");
  expect(screen.getByRole("button", { name: "25%" })).toBeTruthy();
});

it("offers the other rights and asks first", async () => {
  show(hardwareFixture());
  await userEvent.click(screen.getByRole("button", { name: "Standard user" }));
  expect(useOverlay.getState().overlay).toMatchObject({ title: "Restart as administrator?" });

  act(() => useSystem.setState({ status: { ...statusFixture(), elevated: true } }));
  await userEvent.click(screen.getByRole("button", { name: "Administrator" }));
  expect(useOverlay.getState().overlay).toMatchObject({ title: "Restart as standard user?" });
});
