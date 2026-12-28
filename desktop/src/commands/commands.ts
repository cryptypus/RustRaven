import {
  activeTab,
  closeTabs,
  cycleTab,
  focusGroup,
  groupOrder,
  splitGroup,
  togglePin,
} from "../layout/editors";
import type { PanelId, ViewId } from "../layout/shell";
import { copy } from "../menus/copy";
import { createInvestigation } from "../menus/evidence";
import { useEditors } from "../stores/editors";
import { openEvents, openRule, openSettings } from "../stores/navigation";
import { run } from "../stores/notifications";
import { useOverlay } from "../stores/overlay";
import { useProcessView } from "../stores/processView";
import { promptRestart } from "../stores/restart";
import { useShell } from "../stores/shell";
import { useSystem } from "../stores/system";
import {
  createWorkspace,
  deleteWorkspace,
  openWorkspace,
  renameWorkspace,
  resetLayout,
  useWorkspaces,
} from "../stores/workspaces";
import { cycleRegion, reveal } from "./regions";

export interface Command {
  id: string;
  title: string;
  /** Default shortcut. */
  keys?: string;
  /** Commands that do not apply right now are not offered. */
  enabled?: () => boolean;
  run: () => void;
}

const editors = () => useEditors.getState();
const shell = () => useShell.getState();
const hasEditor = () => activeTab(editors().layout) !== undefined;

function showView(view: ViewId) {
  reveal("sidebar", () => shell().showView(view), `[data-view="${view}"]`);
}

function showPanel(panel: PanelId) {
  reveal("panel", () => shell().showPanel(panel));
}

/** Hides the panel if it already shows this view, as the shortcut's second press. */
function togglePanelView(panel: PanelId) {
  const { visible, view } = shell().layout.panel;
  if (visible && view === panel) shell().togglePanel();
  else showPanel(panel);
}

function currentWorkspace(): string {
  return useWorkspaces.getState().current ?? "";
}

export const COMMANDS: Command[] = [
  {
    id: "palette.commands",
    title: "Show All Commands",
    keys: "Ctrl+Shift+P",
    run: () => useOverlay.getState().show({ kind: "palette", text: ">" }),
  },
  {
    id: "palette.open",
    title: "Go to Process or View",
    keys: "Ctrl+P",
    run: () => useOverlay.getState().show({ kind: "palette", text: "" }),
  },
  { id: "open.usage", title: "Open Usage", run: () => editors().open({ type: "usage" }) },
  { id: "open.overview", title: "Open Overview", run: () => editors().open({ type: "overview" }) },
  {
    id: "open.processes",
    title: "Open Processes",
    run: () => editors().open({ type: "processes" }),
  },
  { id: "open.network", title: "Open Network", run: () => editors().open({ type: "network" }) },
  { id: "open.services", title: "Open Services", run: () => editors().open({ type: "services" }) },
  {
    id: "open.events",
    title: "Open Events",
    keys: "Ctrl+Shift+L",
    run: () => openEvents(),
  },
  { id: "open.alerts", title: "Open Alerts", run: () => editors().open({ type: "alerts" }) },
  {
    id: "open.rules",
    title: "Open Detection Rules",
    keys: "Ctrl+Shift+D",
    run: () => editors().open({ type: "rules" }),
  },
  { id: "open.http", title: "Open HTTP Capture", run: () => editors().open({ type: "http" }) },
  {
    id: "open.http_rules",
    title: "Open HTTP Rules",
    run: () => editors().open({ type: "http_rules" }),
  },
  {
    id: "open.packets",
    title: "Open Packet Capture",
    run: () => editors().open({ type: "packets" }),
  },
  { id: "rule.new", title: "New Detection Rule", run: () => openRule(undefined) },
  {
    id: "investigation.new",
    title: "New Investigation",
    keys: "Ctrl+Shift+N",
    run: () => createInvestigation(),
  },
  {
    id: "open.collection",
    title: "Open Collection Settings",
    run: () => openSettings("collection"),
  },
  {
    id: "open.library",
    title: "Open Lists and Extensions",
    run: () => openSettings("library"),
  },
  {
    id: "open.settings",
    title: "Open Settings",
    keys: "Ctrl+,",
    run: () => openSettings(),
  },
  { id: "open.database", title: "Open Database Settings", run: () => openSettings("database") },
  { id: "open.shortcuts", title: "Open Keyboard Shortcuts", run: () => openSettings("shortcuts") },
  {
    id: "view.explorer",
    title: "Show Explorer",
    keys: "Ctrl+Shift+E",
    run: () => showView("explorer"),
  },
  { id: "view.monitoring", title: "Show Monitoring", run: () => showView("monitoring") },
  { id: "view.http", title: "Show HTTP Inspector", run: () => showView("http") },
  {
    id: "view.investigations",
    title: "Show Investigations",
    keys: "Ctrl+Shift+G",
    run: () => showView("investigations"),
  },
  { id: "view.workspaces", title: "Show Workspaces", run: () => showView("workspaces") },
  {
    id: "view.processes",
    title: "Show Processes as Tree",
    run: () => {
      useProcessView.setState({ mode: "tree" });
      editors().open({ type: "processes" });
    },
  },
  {
    id: "view.search",
    title: "Search",
    keys: "Ctrl+Shift+F",
    run: () => showView("search"),
  },
  {
    id: "view.sidebar",
    title: "Toggle Sidebar",
    keys: "Ctrl+B",
    run: () => shell().toggleSidebar(),
  },
  {
    id: "view.panel",
    title: "Toggle Bottom Panel",
    keys: "Ctrl+J",
    run: () => shell().togglePanel(),
  },
  {
    id: "panel.maximize",
    title: "Maximize or Restore Bottom Panel",
    run: () => shell().togglePanelMaximized(),
  },
  {
    id: "panel.terminal",
    title: "Toggle Terminal",
    keys: "Ctrl+`",
    run: () => togglePanelView("terminal"),
  },
  { id: "panel.output", title: "Show Output", run: () => showPanel("output") },
  { id: "panel.problems", title: "Show Problems", run: () => showPanel("problems") },
  {
    id: "region.next",
    title: "Focus Next Area",
    keys: "F6",
    run: () => cycleRegion(1),
  },
  {
    id: "region.previous",
    title: "Focus Previous Area",
    keys: "Shift+F6",
    run: () => cycleRegion(-1),
  },
  {
    id: "editor.close",
    title: "Close Editor",
    keys: "Ctrl+W",
    enabled: hasEditor,
    run: () =>
      editors().update((layout) =>
        closeTabs(layout, layout.activeGroup, (tab) => tab.id === activeTab(layout)?.id),
      ),
  },
  {
    id: "editor.closeOthers",
    title: "Close Other Editors",
    enabled: hasEditor,
    run: () =>
      editors().update((layout) =>
        closeTabs(
          layout,
          layout.activeGroup,
          (tab) => tab.id !== activeTab(layout)?.id && !tab.pinned,
        ),
      ),
  },
  {
    id: "editor.pin",
    title: "Pin or Unpin Editor",
    enabled: hasEditor,
    run: () =>
      editors().update((layout) =>
        togglePin(layout, layout.activeGroup, activeTab(layout)?.id ?? ""),
      ),
  },
  {
    id: "editor.next",
    title: "Next Editor",
    keys: "Ctrl+Tab",
    enabled: hasEditor,
    run: () => editors().update((layout) => cycleTab(layout, 1)),
  },
  {
    id: "editor.previous",
    title: "Previous Editor",
    keys: "Ctrl+Shift+Tab",
    enabled: hasEditor,
    run: () => editors().update((layout) => cycleTab(layout, -1)),
  },
  {
    id: "editor.splitRight",
    title: "Split Editor Right",
    keys: "Ctrl+\\",
    enabled: hasEditor,
    run: () => editors().update((layout) => splitGroup(layout, layout.activeGroup, "right")),
  },
  {
    id: "editor.splitDown",
    title: "Split Editor Down",
    keys: "Ctrl+Shift+\\",
    enabled: hasEditor,
    run: () => editors().update((layout) => splitGroup(layout, layout.activeGroup, "bottom")),
  },
  {
    id: "editor.nextGroup",
    title: "Focus Next Editor Group",
    enabled: () => Object.keys(editors().layout.groups).length > 1,
    run: () =>
      editors().update((layout) => {
        const order = groupOrder(layout.root);
        const next = order[(order.indexOf(layout.activeGroup) + 1) % order.length];
        return next ? focusGroup(layout, next) : layout;
      }),
  },
  {
    id: "history.back",
    title: "Go Back",
    keys: "Alt+Left",
    enabled: () => editors().position > 0,
    run: () => editors().navigate(-1),
  },
  {
    id: "history.forward",
    title: "Go Forward",
    keys: "Alt+Right",
    enabled: () => editors().position < editors().history.length - 1,
    run: () => editors().navigate(1),
  },
  {
    id: "workspace.switch",
    title: "Switch Workspace",
    enabled: () => useWorkspaces.getState().names.length > 1,
    run: () => {
      const { names, current } = useWorkspaces.getState();
      useOverlay.getState().show({
        kind: "pick",
        placeholder: "Workspace",
        items: names
          .filter((name) => name !== current)
          .map((name) => ({ label: name, run: () => run(() => openWorkspace(name)) })),
      });
    },
  },
  {
    id: "workspace.new",
    title: "New Workspace from Current Layout",
    run: () =>
      useOverlay.getState().show({
        kind: "prompt",
        title: "New workspace",
        value: "",
        action: "Create",
        submit: createWorkspace,
      }),
  },
  {
    id: "workspace.rename",
    title: "Rename Workspace",
    run: () => promptRename(currentWorkspace()),
  },
  {
    id: "workspace.delete",
    title: "Delete Workspace",
    enabled: () => useWorkspaces.getState().names.length > 1,
    run: () => confirmDelete(currentWorkspace()),
  },
  { id: "workspace.reset", title: "Reset Layout", run: resetLayout },
  {
    id: "app.restart",
    title: "Restart as Administrator or Standard User",
    run: promptRestart,
  },
  {
    id: "system.refresh",
    title: "Refresh System Status",
    run: () => void useSystem.getState().refresh(),
  },
  {
    id: "system.copyVersion",
    title: "Copy Version and System Details",
    enabled: () => useSystem.getState().status !== undefined,
    run: () => {
      const status = useSystem.getState().status;
      const host = status?.host;
      const system = host ? `${host.os_name} ${host.os_build} ${host.architecture}` : "unknown";
      copy(`RustRaven ${status?.version}\n${system}`, "details");
    },
  },
];

export function promptRename(name: string) {
  useOverlay.getState().show({
    kind: "prompt",
    title: "Rename workspace",
    value: name,
    action: "Rename",
    submit: (to) => renameWorkspace(name, to),
  });
}

export function confirmDelete(name: string) {
  useOverlay.getState().show({
    kind: "confirm",
    title: `Delete “${name}”?`,
    message: "Its layout is removed. Collected data is not affected.",
    action: "Delete",
    confirm: () => deleteWorkspace(name),
  });
}

export function runCommand(id: string) {
  const command = COMMANDS.find((candidate) => candidate.id === id);
  if (command && command.enabled?.() !== false) command.run();
}
