import { describe, expect, it } from "vitest";

import {
  activate,
  activeTab,
  closeTabs,
  cycleTab,
  type EditorInput,
  type EditorLayout,
  groupOrder,
  moveTab,
  openEditor,
  resizeSplit,
  singleGroup,
  splitGroup,
  splitWithTab,
  togglePin,
} from "../../src/layout/editors";
import { parseWorkspace, workspaceOf } from "../../src/layout/workspace";
import {
  DEFAULT_SHELL,
  moveSection,
  newSection,
  openSection,
  resizeSection,
} from "../../src/layout/shell";

const overview: EditorInput = { type: "overview" };
const processes: EditorInput = { type: "processes" };
const settings: EditorInput = { type: "settings" };
const file: EditorInput = { type: "file", path: "C:\\Notes.txt" };
const FILE = "file:c:\\notes.txt";

const ids = (layout: EditorLayout, group = "1") => layout.groups[group]?.tabs.map((tab) => tab.id);
const three = () => singleGroup(overview, processes, file);
const close = (layout: EditorLayout, group: string, id: string) =>
  closeTabs(layout, group, (tab) => tab.id === id);

/** Every change must leave a layout that can be saved and loaded unchanged. */
function valid(layout: EditorLayout): EditorLayout {
  const saved = JSON.parse(JSON.stringify(workspaceOf(layout, DEFAULT_SHELL))) as unknown;
  expect(parseWorkspace(saved)?.editors).toEqual(layout);
  return layout;
}

describe("opening editors", () => {
  it("adds a tab after the active one", () => {
    const layout = valid(openEditor(three(), settings));
    expect(ids(layout)).toEqual(["overview", "settings", "processes", FILE]);
    expect(activeTab(layout)?.id).toBe("settings");
  });

  it("activates an editor that is already open, even in another group", () => {
    const split = splitGroup(three(), "1", "right", settings);
    const layout = valid(openEditor(split, file));
    expect(layout.activeGroup).toBe("1");
    expect(activeTab(layout)?.id).toBe(FILE);
    expect(ids(layout, "2")).toEqual(["settings"]);
  });

  it("distinguishes processes that reused a PID", () => {
    const process = (created: string): EditorInput => ({
      type: "process",
      key: { pid: 7, created_filetime: created },
      name: "a.exe",
    });
    const layout = valid(openEditor(singleGroup(process("1")), process("2")));
    expect(ids(layout)).toHaveLength(2);
  });
});

describe("closing editors", () => {
  it("activates the tab that takes the closed one's place", () => {
    expect(activeTab(close(activate(three(), "1", "processes"), "1", "processes"))?.id).toBe(FILE);
    expect(activeTab(close(activate(three(), "1", FILE), "1", FILE))?.id).toBe("processes");
  });

  it("keeps one empty group", () => {
    const layout = valid(close(singleGroup(overview), "1", "overview"));
    expect(layout.groups).toEqual({ "1": { tabs: [], active: null } });
  });

  it("removes other empty groups and gives their space to the rest", () => {
    let layout = splitGroup(singleGroup(overview), "1", "right", processes);
    layout = valid(splitGroup(layout, "2", "right", file));
    layout = valid(close(layout, "2", "processes"));
    expect(groupOrder(layout.root)).toEqual(["1", "3"]);
    const sizes = "sizes" in layout.root ? layout.root.sizes : [];
    expect(sizes[0]).toBeCloseTo(2 / 3);
    expect(sizes[1]).toBeCloseTo(1 / 3);
  });

  it("flattens nested splits that end up in the same direction", () => {
    let layout = splitGroup(singleGroup(overview), "1", "right", processes);
    layout = splitGroup(layout, "2", "bottom", file);
    layout = splitGroup(layout, "3", "right", settings);
    layout = valid(close(layout, "2", "processes"));
    expect(layout.root).toMatchObject({ direction: "row" });
    expect("children" in layout.root && layout.root.children).toHaveLength(3);
  });
});

describe("pinned tabs", () => {
  it("stay first when tabs are opened, moved or pinned", () => {
    let layout = valid(togglePin(three(), "1", FILE));
    expect(ids(layout)).toEqual([FILE, "overview", "processes"]);
    layout = valid(moveTab(layout, "1", "processes", "1", 0));
    expect(ids(layout)?.[0]).toBe(FILE);
    layout = valid(openEditor(activate(layout, "1", FILE), settings));
    expect(ids(layout)?.slice(0, 2)).toEqual([FILE, "settings"]);
  });
});

describe("moving tabs", () => {
  it("reorders within a group", () => {
    expect(ids(valid(moveTab(three(), "1", "overview", "1", 3)))).toEqual([
      "processes",
      FILE,
      "overview",
    ]);
    expect(ids(valid(moveTab(three(), "1", FILE, "1", 0)))).toEqual([
      FILE,
      "overview",
      "processes",
    ]);
  });

  it("does not duplicate an editor that the target already shows", () => {
    const split = splitGroup(three(), "1", "right", overview);
    const layout = valid(moveTab(split, "1", "overview", "2", 0));
    expect(ids(layout, "2")).toEqual(["overview"]);
    expect(ids(layout)).toEqual(["processes", FILE]);
  });

  it("closes a group when its last tab leaves", () => {
    const split = splitGroup(three(), "1", "right", settings);
    const layout = valid(moveTab(split, "2", "settings", "1", 0));
    expect(layout.root).toEqual({ group: "1" });
    expect(layout.activeGroup).toBe("1");
  });
});

describe("splitting", () => {
  it("places the new group on the requested side", () => {
    expect(groupOrder(valid(splitGroup(three(), "1", "left")).root)).toEqual(["2", "1"]);
    expect(groupOrder(valid(splitGroup(three(), "1", "bottom")).root)).toEqual(["1", "2"]);
  });

  it("moves a dragged tab into the new group", () => {
    const layout = valid(splitWithTab(three(), "1", FILE, "1", "right"));
    expect(ids(layout)).toEqual(["overview", "processes"]);
    expect(ids(layout, "2")).toEqual([FILE]);
  });

  it("does nothing when a group's only tab is dropped on its own edge", () => {
    const layout = singleGroup(overview);
    expect(splitWithTab(layout, "1", "overview", "1", "right")).toBe(layout);
  });

  it("resizes a nested split", () => {
    let layout = splitGroup(singleGroup(overview), "1", "right", processes);
    layout = splitGroup(layout, "2", "bottom", file);
    layout = valid(resizeSplit(layout, [1], [0.3, 0.7]));
    expect(layout.root).toMatchObject({ sizes: [0.5, 0.5], children: [{}, { sizes: [0.3, 0.7] }] });
  });
});

it("cycles through tabs in both directions", () => {
  const layout = activate(three(), "1", FILE);
  expect(activeTab(cycleTab(layout, 1))?.id).toBe("overview");
  expect(activeTab(cycleTab(layout, -1))?.id).toBe("processes");
});

// oxlint-disable-next-line typescript/no-explicit-any -- these tests break the structure on purpose
type Damaged = Record<string, any>;

describe("saved workspaces", () => {
  const saved = () => structuredClone(workspaceOf(three(), DEFAULT_SHELL)) as never;

  it.each<[string, (layout: Damaged) => unknown]>([
    ["nothing", () => null],
    ["another version", (w) => ({ ...w, version: 99 })],
    ["an unknown editor", (w) => (w.editors.groups["1"].tabs[0].input.type = "gone")],
    ["a group that is not shown", (w) => (w.editors.groups["2"] = { tabs: [], active: null })],
    ["a missing group", (w) => (w.editors.root = { group: "5" })],
    ["a missing active group", (w) => (w.editors.activeGroup = "5")],
    ["mismatched sizes", (w) => (w.editors.root = { direction: "row", children: [], sizes: [1] })],
    ["a width that is not a number", (w) => (w.shell.sidebar.width = "wide")],
  ])("rejects %s", (_name, damage) => {
    const layout = saved();
    const result = damage(layout);
    const replaced = result === null || (result as { version?: number })?.version === 99;
    expect(parseWorkspace(replaced ? result : layout)).toBeUndefined();
  });

  it("loads a layout from before settings and processes were merged", () => {
    const layout = saved() as Damaged;
    const tab = (type: string) => ({ id: type, input: { type }, pinned: false });
    layout.editors.groups["1"] = {
      tabs: [tab("overview"), tab("database"), tab("settings"), tab("shortcuts")],
      active: "shortcuts",
    };
    layout.shell.sidebar.view = "processes";
    layout.shell.activity = { order: ["search", "processes", "explorer"], hidden: ["processes"] };
    delete layout.shell.status;
    const loaded = parseWorkspace(layout);
    expect(loaded?.shell.status).toEqual(DEFAULT_SHELL.status);
    expect(loaded?.editors.groups["1"]).toEqual({
      tabs: [
        { id: "overview", input: { type: "overview" }, pinned: false },
        { id: "settings", input: { type: "settings" }, pinned: false },
      ],
      active: "settings",
    });
    expect(loaded?.shell.sidebar.sections).toEqual([newSection("explorer")]);
    expect(loaded?.shell.activity).toEqual({
      order: ["search", "explorer", "monitoring", "http", "investigations", "workspaces"],
      hidden: [],
    });
  });

  it("limits sizes that no longer fit", () => {
    const layout = saved() as Damaged;
    layout.shell.sidebar.width = 99_999;
    expect(parseWorkspace(layout)?.shell.sidebar.width).toBe(600);
  });
});

describe("sidebar sections", () => {
  const two = openSection([newSection("explorer")], "monitoring");

  it("open below the others, and only once", () => {
    expect(two.map(({ view }) => view)).toEqual(["explorer", "monitoring"]);
    const collapsed = two.map((section) => ({ ...section, collapsed: true }));
    expect(openSection(collapsed, "explorer")).toEqual([
      { view: "explorer", size: 1, collapsed: false },
      { view: "monitoring", size: 1, collapsed: true },
    ]);
  });

  it("trade height with the nearest expanded section above", () => {
    const sizes = (share: number) =>
      resizeSection(two, "monitoring", share).map(({ size }) => size);
    expect(sizes(0.25)).toEqual([1.5, 0.5]);
    expect(sizes(0.6)).toEqual([1, 1]);
    expect(resizeSection(two, "explorer", 0.1)).toBe(two);
  });

  it("move up and down, but not past the ends", () => {
    const stack = openSection(two, "search");
    const order = (view: "explorer" | "search", index: number) =>
      moveSection(stack, view, index).map((section) => section.view);
    expect(order("search", 0)).toEqual(["search", "explorer", "monitoring"]);
    expect(order("explorer", 2)).toEqual(["monitoring", "explorer", "search"]);
    expect(moveSection(stack, "explorer", -1)).toBe(stack);
    expect(moveSection(stack, "search", 4)).toBe(stack);
  });
});
