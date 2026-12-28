import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";

import { App } from "../../src/app/App";
import type { Request } from "../../src/ipc/bindings/Request";
import type { EditorInput } from "../../src/layout/editors";
import { useEditors } from "../../src/stores/editors";
import { openSettings, type SettingsSection } from "../../src/stores/navigation";
import { FILE, mockBackend } from "./backend";
import { childOf, configFixture, hardwareFixture, processFixture, statusFixture } from "./fixtures";

async function start(...editors: EditorInput[]) {
  render(<App />);
  await screen.findByRole("tree", { name: "Explorer" });
  const { open } = useEditors.getState();
  editors.forEach(open);
}

async function startSettings(section: SettingsSection) {
  await start();
  openSettings(section);
}

/** Opens the context menu and returns the names of its actions. */
async function menuOf(element: Element): Promise<string[]> {
  await userEvent.pointer({ keys: "[MouseRight]", target: element });
  const menu = await screen.findByRole("menu");
  return within(menu)
    .getAllByRole("menuitem")
    .map((item) => item.textContent ?? "");
}

const config = (request: Request | undefined) =>
  request?.method === "config.update" ? request.params : undefined;

describe("starting", () => {
  it("shows the overview with what the backend reported", async () => {
    mockBackend();
    await start();
    expect(await screen.findByRole("heading", { name: "TEST-PC" })).toBeTruthy();
    expect(await screen.findByText("Needs Administrator")).toBeTruthy();
    expect(screen.getByText("Standard user")).toBeTruthy();
  });

  it("does not guess when the host or privileges are unknown", async () => {
    mockBackend({ status: statusFixture({ host: null, elevated: null }) });
    await start();
    expect(await screen.findByText("Unknown computer")).toBeTruthy();
    expect(screen.getByText("Privileges unknown")).toBeTruthy();
  });

  it("explains a startup failure without offering a retry that cannot help", async () => {
    mockBackend({ failWith: { code: "startup", message: "could not open the database" } });
    render(<App />);
    const alert = await screen.findByRole("alert");
    expect(within(alert).getByText("RustRaven could not start")).toBeTruthy();
    expect(within(alert).queryByRole("button")).toBeNull();
  });

  it("recovers when a retry succeeds", async () => {
    const { backend } = mockBackend({ failWith: { code: "storage", message: "locked" } });
    render(<App />);
    const retry = await screen.findByRole("button", { name: "Try again" });
    delete backend.failWith;
    await userEvent.click(retry);
    expect(await screen.findByRole("heading", { name: "TEST-PC" })).toBeTruthy();
  });

  it("falls back to the default layout and says so when the saved one is damaged", async () => {
    mockBackend({ workspaces: { Default: { version: 1, editors: "?" } } });
    await start();
    expect(await screen.findByText(/could not be read, so it was reset/)).toBeTruthy();
    expect(screen.getByRole("tab", { name: /Overview/ })).toBeTruthy();
  });
});

describe("workspaces", () => {
  it("saves a changed layout, but not one that was only loaded", async () => {
    const { sent } = mockBackend();
    await start();
    await new Promise((resolve) => setTimeout(resolve, 350));
    expect(sent("workspace.save")).toHaveLength(0);
    await userEvent.keyboard("{Control>}b{/Control}");
    await waitFor(() => expect(sent("workspace.save")).toHaveLength(1));
    expect(screen.queryByRole("tree", { name: "Explorer" })).toBeNull();
  });

  it("creates one from the current layout", async () => {
    const { backend } = mockBackend();
    await start();
    await userEvent.keyboard("{Control>}{Shift>}p{/Shift}{/Control}");
    await userEvent.type(await screen.findByRole("combobox"), "new work{Enter}");
    await userEvent.type(await screen.findByLabelText("Name"), "Triage{Enter}");
    await waitFor(() => expect(backend.workspaces.Triage).toMatchObject({ version: 1 }));
    await userEvent.click(screen.getByRole("button", { name: "Workspaces" }));
    expect(await screen.findByRole("treeitem", { name: "Triage" })).toBeTruthy();
  });
});

describe("overview", () => {
  const card = (name: string) => screen.findByRole("region", { name });

  it("shows live hardware values", async () => {
    mockBackend();
    await start();
    const gpu = await card("Graphics: Test GPU");
    expect(within(gpu).getByText("3,840")).toBeTruthy();
    expect(within(gpu).getByText("61 °C")).toBeTruthy();
    expect(within(gpu).getByText("2 GB of 8 GB")).toBeTruthy();
    expect(within(await card("Processor: Test CPU")).getByText("25%")).toBeTruthy();
    expect(within(await card("Memory: 16 GB")).getByText("75%")).toBeTruthy();
    expect(within(await card("NVMe SSD: Test disk")).getByText(/50 GB free/)).toBeTruthy();
    expect(within(await card("Virtual drive: Cloud")).getByText("G:")).toBeTruthy();
    expect(within(await card("Windows: Windows 11 Pro")).getByText("1 d 2 h")).toBeTruthy();
  });

  it("says when a value is not available and never makes one up", async () => {
    const hardware = hardwareFixture({ disks: { state: "failed", reason: "WMI is stopped" } });
    if (hardware.gpus.state !== "ready" || !hardware.gpus.value[0]) throw new Error("fixture");
    Object.assign(hardware.gpus.value[0], {
      vendor: "amd",
      temperature_celsius: null,
      cuda_cores: null,
      usage_percent: null,
    });
    mockBackend({ hardware });
    await start();
    const gpu = await card("Graphics: Test GPU");
    expect(within(gpu).getByText("Not available")).toBeTruthy();
    expect(within(gpu).queryByText("CUDA cores")).toBeNull();
    expect(within(gpu).queryByRole("meter")).toBeNull();
    expect(screen.getByText("WMI is stopped")).toBeTruthy();
  });

  it("shows IPv4 first, and further addresses on hover or click", async () => {
    const hardware = hardwareFixture();
    if (hardware.adapters.state !== "ready" || !hardware.adapters.value[0])
      throw new Error("fixture");
    hardware.adapters.value[0].addresses = ["2001:db8::1", "2001:db8::2", "192.0.2.5"];
    mockBackend({ hardware });
    await start();
    const adapter = await card("Ethernet: Test adapter");
    expect(within(adapter).getByText("192.0.2.5")).toBeTruthy();
    const second = () => within(adapter).queryByText("2001:db8::2");
    expect(second()).toBeNull();

    await userEvent.hover(adapter);
    await waitFor(() => expect(second()).toBeTruthy());
    await userEvent.unhover(adapter);
    expect(second()).toBeNull();

    await userEvent.click(within(adapter).getByRole("button", { name: "1 more" }));
    await userEvent.unhover(adapter);
    expect(second()).toBeTruthy();
    await userEvent.click(within(adapter).getByRole("button", { name: "Show less" }));
    await userEvent.unhover(adapter);
    expect(second()).toBeNull();
  });

  it("offers only values that exist for copying", async () => {
    mockBackend();
    await start();
    expect(await menuOf(await card("Memory: 16 GB"))).toEqual(["Refresh"]);
  });
});

describe("processes", () => {
  const names = () =>
    screen
      .queryAllByRole("gridcell", { name: /\.exe$/ })
      .filter((cell) => cell.title !== "")
      .map((cell) => cell.title);

  it("sorts, filters and switches between list and tree in one place", async () => {
    mockBackend();
    await start({ type: "processes" });
    await waitFor(() => expect(names()).toEqual(["child.exe", "parent.exe"]));
    await userEvent.click(screen.getByRole("button", { name: "Name" }));
    expect(names()).toEqual(["parent.exe", "child.exe"]);

    await userEvent.click(screen.getByRole("button", { name: "Tree" }));
    expect(await screen.findByRole("treegrid", { name: "Processes" })).toBeTruthy();
    await userEvent.type(screen.getByLabelText("Filter processes"), "child");
    expect(names()).toEqual(["parent.exe", "child.exe"]);
    expect(screen.getByText("1 of 2 processes")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "List" }));
    expect(names()).toEqual(["child.exe"]);
  });

  it("shows a program's own icon, or a general one", async () => {
    const { sent } = mockBackend();
    await start({ type: "processes" });
    const child = await screen.findByTitle("child.exe");
    await waitFor(() => expect(child.querySelector("img")?.src).toContain("data:image/png"));
    expect(screen.getByTitle("parent.exe").querySelector("img")).toBeNull();
    expect(screen.getByTitle("parent.exe").querySelector("svg")).toBeTruthy();
    expect(sent("file.icon").length).toBeLessThanOrEqual(2);
  });

  it("describes the selected process beside the list", async () => {
    mockBackend();
    await start({ type: "processes" });
    await userEvent.click(await screen.findByTitle("child.exe"));
    const details = await screen.findByRole("complementary", { name: "Process details" });
    expect(within(details).getByText("Process 20")).toBeTruthy();
    expect(await within(details).findByText("[2001:db8::7]:443")).toBeTruthy();
    await userEvent.click(within(details).getByRole("button", { name: "Close details" }));
    expect(screen.queryByRole("complementary", { name: "Process details" })).toBeNull();
  });

  it("opens a process and moves to its parent", async () => {
    mockBackend();
    await start();
    await userEvent.keyboard("{Control>}p{/Control}");
    const input = await screen.findByRole("combobox");
    await screen.findByRole("option", { name: /child/ });
    await userEvent.type(input, "20{Enter}");
    expect(await screen.findByRole("heading", { name: "child.exe" })).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: /parent\.exe 10/ }));
    expect(await screen.findByRole("heading", { name: "parent.exe" })).toBeTruthy();
    expect(screen.getByRole("heading", { name: "1 child" })).toBeTruthy();
  });

  it("says when a process in a restored tab has ended", async () => {
    mockBackend();
    const key = { pid: 10, created_filetime: "an earlier process" };
    await start({ type: "process", key, name: "old.exe" });
    expect(await screen.findByText("RustRaven has no record of this process.")).toBeTruthy();
  });
});

describe("context menus", () => {
  it("fit the process", async () => {
    const hidden = processFixture(30, "hidden.exe", { path: { state: "access_denied" } });
    const parent = processFixture(10, "parent.exe");
    const child = processFixture(20, "child.exe", childOf(parent));
    mockBackend({ processes: [parent, child, hidden] });
    await start({ type: "processes" });

    const forChild = await menuOf(await screen.findByTitle("child.exe"));
    expect(forChild).toContain("View parent");
    expect(forChild).not.toContain("View children");
    expect(forChild).toContain("Open file location");
    await userEvent.keyboard("{Escape}");

    const forHidden = await menuOf(screen.getByTitle("hidden.exe"));
    expect(forHidden).not.toContain("View parent");
    expect(forHidden).not.toContain("Open file location");
    expect(forHidden).not.toContain("Copy path");
    expect(forHidden).toContain("Copy process ID");
  });

  it("confirm what was done, and can be used with the keyboard", async () => {
    // Provides a clipboard for the page.
    userEvent.setup();
    mockBackend();
    await start({ type: "processes" });
    await menuOf(await screen.findByTitle("child.exe"));
    await userEvent.keyboard("{End}{ArrowUp}{ArrowUp}{Enter}");
    expect(await screen.findByText("Copied process ID")).toBeTruthy();
    expect(await navigator.clipboard.readText()).toBe("20");
  });

  it("offer to copy highlighted text anywhere", async () => {
    userEvent.setup();
    mockBackend();
    await start();
    // The computer name has no menu of its own.
    const heading = await screen.findByRole("heading", { name: "TEST-PC" });
    window.getSelection()?.selectAllChildren(heading);
    // A simulated right-click would clear the selection first, which browsers do not do.
    fireEvent.contextMenu(heading);
    const items = await screen.findAllByRole("menuitem");
    expect(items.map((item) => item.textContent)).toEqual(["Copy selection"]);
    await userEvent.keyboard("{ArrowDown}{Enter}");
    expect(await navigator.clipboard.readText()).toBe("TEST-PC");
    window.getSelection()?.removeAllRanges();
  });

  it("have a keyboard shortcut for the selected process", async () => {
    userEvent.setup();
    mockBackend();
    await start({ type: "processes" });
    await userEvent.click(await screen.findByTitle("child.exe"));
    screen.getByRole("grid", { name: "Processes" }).focus();
    await userEvent.keyboard("{Control>}c{/Control}");
    expect(await screen.findByText("Copied child.exe")).toBeTruthy();
    expect(await navigator.clipboard.readText()).toBe("child.exe\t20\tC:\\test\\child.exe");
  });

  it("report a failure", async () => {
    const { backend } = mockBackend();
    await start({ type: "file", path: FILE.path });
    await menuOf(await screen.findByRole("heading", { name: "child.exe" }));
    backend.failWith = { code: "not_found", message: "the file does not exist" };
    await userEvent.click(screen.getByRole("menuitem", { name: "Open file location" }));
    expect(await screen.findByText("The file does not exist")).toBeTruthy();
  });
});

it("shows a file, its hash and the processes running from it", async () => {
  mockBackend();
  await start({ type: "file", path: FILE.path });
  expect(await screen.findByText("Windows program")).toBeTruthy();
  expect(screen.getByText("The file contains no version information")).toBeTruthy();
  await userEvent.click(screen.getByRole("button", { name: "Analyze" }));
  expect(await screen.findByText("abc123")).toBeTruthy();
  expect(screen.getByText("Not signed")).toBeTruthy();
  expect(screen.getByText("Can write and run the same memory")).toBeTruthy();
  expect(await screen.findByRole("button", { name: /child\.exe 20/ })).toBeTruthy();
});

it("searches processes and connections together", async () => {
  mockBackend();
  await start();
  await userEvent.keyboard("{Control>}{Shift>}f{/Shift}{/Control}");
  await userEvent.type(screen.getByRole("searchbox", { name: "Search" }), "exe");
  expect(await screen.findByRole("treeitem", { name: /Connections/ })).toBeTruthy();
  await userEvent.click(screen.getByRole("treeitem", { name: /2001:db8::7/ }));
  expect(await screen.findByRole("heading", { name: "child.exe" })).toBeTruthy();
});

describe("panels", () => {
  it("runs terminal commands and recalls them", async () => {
    mockBackend();
    await start();
    await userEvent.keyboard("{Control>}j{/Control}");
    const input = await screen.findByLabelText<HTMLInputElement>("RustRaven command");
    await userEvent.type(input, "status{Enter}");
    expect(await screen.findByText("ran status")).toBeTruthy();
    await userEvent.type(input, "{ArrowUp}");
    expect(input.value).toBe("status");
    await userEvent.clear(input);
    await userEvent.type(input, "clear{Enter}");
    expect(screen.queryByText("ran status")).toBeNull();
  });

  it("counts problems and shows them", async () => {
    mockBackend({
      status: statusFixture({ problems: [{ source: "storage", message: "disk is full" }] }),
    });
    await start();
    await userEvent.click(screen.getByRole("button", { name: "1 problem" }));
    expect(await screen.findByText("disk is full")).toBeTruthy();
  });

  it("checks the database", async () => {
    mockBackend();
    await startSettings("database");
    await userEvent.click(await screen.findByRole("button", { name: "Check database" }));
    expect(await screen.findByText("No damage found (4 ms)")).toBeTruthy();
  });
});

describe("settings", () => {
  it("applies and saves the theme", async () => {
    const { sent } = mockBackend();
    await start();
    await userEvent.click(screen.getByRole("button", { name: "Settings" }));
    await userEvent.selectOptions(await screen.findByLabelText("Theme"), "light");
    await waitFor(() => expect(document.documentElement.dataset.theme).toBe("light"));
    expect(sent("config.update")).toHaveLength(1);
  });

  it("asks before a shorter retention deletes stored events", async () => {
    vi.spyOn(Date, "now").mockReturnValue(1_700_000_000_000);
    const status = statusFixture();
    status.database.oldest_event = (1_700_000_000 - 20 * 86_400) * 1_000_000;
    const { sent } = mockBackend({ status });
    await startSettings("database");

    const retention = await screen.findByLabelText<HTMLSelectElement>("Keep events for");
    await userEvent.selectOptions(retention, "7");
    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(sent("config.update")).toHaveLength(0);
    expect(retention.value).toBe("30");

    await userEvent.selectOptions(retention, "7");
    await userEvent.click(screen.getByRole("button", { name: "Delete older events" }));
    expect(sent("config.update")).toHaveLength(1);
  });

  it("is locked while the file needs repair", async () => {
    mockBackend({ settings: configFixture({ problem: "expected `]` at line 1" }) });
    await start({ type: "settings" });
    expect((await screen.findByLabelText<HTMLSelectElement>("Theme")).disabled).toBe(true);
  });
});

describe("keyboard shortcuts", () => {
  const change = async (command: string, keys: string) => {
    await userEvent.click(
      await screen.findByRole("button", { name: `Change shortcut for ${command}` }),
    );
    await userEvent.keyboard(keys);
  };

  it("can be changed, and the new one works at once", async () => {
    const { sent } = mockBackend();
    await startSettings("shortcuts");
    await change("Toggle Sidebar", "{Control>}{Alt>}k{/Alt}{/Control}");
    await waitFor(() =>
      expect(config(sent("config.update")[0])?.keybindings).toEqual({
        "view.sidebar": "Ctrl+Alt+K",
      }),
    );
    await userEvent.keyboard("{Control>}b{/Control}");
    expect(screen.getByRole("tree", { name: "Explorer" })).toBeTruthy();
    await userEvent.keyboard("{Control>}{Alt>}k{/Alt}{/Control}");
    expect(screen.queryByRole("tree", { name: "Explorer" })).toBeNull();
  });

  it("refuses one that is taken", async () => {
    const { sent } = mockBackend();
    await startSettings("shortcuts");
    await change("Toggle Sidebar", "{Control>}j{/Control}");
    expect(screen.getByText("Ctrl+J is used by “Toggle Bottom Panel”")).toBeTruthy();
    expect(sent("config.update")).toHaveLength(0);
  });
});

it("stacks sidebar views below the ones already open", async () => {
  mockBackend();
  await start();
  const sidebar = screen.getByRole("complementary", { name: "Sidebar" });
  const open = () =>
    within(sidebar)
      .getAllByRole("region")
      .map((section) => section.getAttribute("aria-label"));
  await userEvent.click(screen.getByRole("button", { name: "Monitoring" }));
  await userEvent.click(screen.getByRole("button", { name: "Workspaces" }));
  expect(open()).toEqual(["Explorer", "Monitoring", "Workspaces"]);

  await userEvent.click(within(sidebar).getByRole("button", { name: "Monitoring" }));
  expect(screen.queryByRole("tree", { name: "Monitoring" })).toBeNull();
  await userEvent.click(within(sidebar).getByRole("button", { name: "Close Explorer" }));
  expect(open()).toEqual(["Monitoring", "Workspaces"]);
});
