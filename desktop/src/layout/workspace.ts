import {
  type EditorInput,
  type EditorLayout,
  type Group,
  type LayoutNode,
  type Tab,
  editorId,
  groupOrder,
  singleGroup,
} from "./editors";
import {
  clamp,
  DEFAULT_SHELL,
  PANEL_HEIGHT,
  type PanelId,
  PANELS,
  newSection,
  type Section,
  type ShellLayout,
  STATUS_ITEMS,
  type StatusItem,
  SIDEBAR_WIDTH,
  type ViewId,
  VIEWS,
  withNewViews,
} from "./shell";

/** Increase when an older version could not read the saved form. */
const VERSION = 1;

/** The part of the interface that a named workspace remembers. */
export interface WorkspaceLayout {
  version: number;
  editors: EditorLayout;
  shell: ShellLayout;
}

export function defaultWorkspace(): WorkspaceLayout {
  return { version: VERSION, editors: singleGroup({ type: "overview" }), shell: DEFAULT_SHELL };
}

export function workspaceOf(editors: EditorLayout, shell: ShellLayout): WorkspaceLayout {
  return { version: VERSION, editors, shell };
}

/**
 * Reads a saved layout. Returns `undefined` if any part is not what this version writes,
 * because a partly valid layout could leave editors that cannot be reached.
 */
export function parseWorkspace(value: unknown): WorkspaceLayout | undefined {
  try {
    const { version, editors, shell } = object(value);
    if (version !== VERSION) return undefined;
    return { version: VERSION, editors: parseEditors(editors), shell: parseShell(shell) };
  } catch (error) {
    if (error instanceof LayoutError) return undefined;
    throw error;
  }
}

class LayoutError extends Error {}

function object(value: unknown): Record<string, unknown> {
  if (typeof value !== "object" || value === null || Array.isArray(value)) throw new LayoutError();
  return value as Record<string, unknown>;
}

function array(value: unknown): unknown[] {
  if (!Array.isArray(value)) throw new LayoutError();
  return value;
}

function number(value: unknown): number {
  if (typeof value !== "number" || !Number.isFinite(value)) throw new LayoutError();
  return value;
}

function string(value: unknown): string {
  if (typeof value !== "string") throw new LayoutError();
  return value;
}

function oneOf<T extends string>(value: unknown, allowed: readonly T[]): T {
  const match = allowed.find((candidate) => candidate === value);
  if (match === undefined) throw new LayoutError();
  return match;
}

function parseEditors(value: unknown): EditorLayout {
  const saved = object(value);
  const groups: Record<string, Group> = {};
  for (const [id, group] of Object.entries(object(saved.groups))) {
    if (!/^\d+$/.test(id)) throw new LayoutError();
    groups[id] = parseGroup(group);
  }
  const root = parseNode(saved.root);
  const shown = groupOrder(root);
  const activeGroup = string(saved.activeGroup);
  const complete =
    shown.length === Object.keys(groups).length &&
    new Set(shown).size === shown.length &&
    shown.every((id) => id in groups) &&
    activeGroup in groups;
  if (!complete) throw new LayoutError();
  return { groups, root, activeGroup };
}

function parseGroup(value: unknown): Group {
  const saved = object(value);
  const tabs: Tab[] = [];
  let active: string | undefined;
  for (const item of array(saved.tabs)) {
    const tab = object(item);
    const input = parseInput(tab.input);
    const id = editorId(input);
    if (tab.id === saved.active) active = id;
    // Several old settings tabs become the same one.
    if (!tabs.some((other) => other.id === id)) {
      tabs.push({ id, input, pinned: tab.pinned === true });
    }
  }
  return { tabs, active: active ?? tabs[0]?.id ?? null };
}

/** Editors that need nothing but their type. */
const PLACES = [
  "overview",
  "usage",
  "processes",
  "network",
  "services",
  "events",
  "alerts",
  "rules",
  "http",
  "http_rules",
  "packets",
  "settings",
] as const;

function parseInput(value: unknown): EditorInput {
  const input = object(value);
  if (input.type === "file") return { type: "file", path: string(input.path) };
  // These were separate editors before they became sections of the settings.
  if (input.type === "database" || input.type === "shortcuts") return { type: "settings" };
  switch (input.type) {
    case "process":
      break;
    case "event":
      return { type: "event", id: number(input.id) };
    case "alert":
    case "investigation":
      return { type: input.type, id: number(input.id), name: string(input.name) };
    case "rule":
      return { type: "rule", id: input.id === null ? null : string(input.id) };
    default:
      return { type: oneOf(input.type, PLACES) };
  }
  const key = object(input.key);
  const created = key.created_filetime;
  return {
    type: "process",
    key: { pid: number(key.pid), created_filetime: created === null ? null : string(created) },
    name: string(input.name),
  };
}

function parseNode(value: unknown): LayoutNode {
  const node = object(value);
  if ("group" in node) return { group: string(node.group) };
  const children = array(node.children).map(parseNode);
  const sizes = array(node.sizes).map(number);
  if (children.length < 2 || sizes.length !== children.length || sizes.some((size) => size <= 0)) {
    throw new LayoutError();
  }
  return { direction: oneOf(node.direction, ["row", "column"]), children, sizes };
}

function parseShell(value: unknown): ShellLayout {
  const saved = object(value);
  const sidebar = object(saved.sidebar);
  const panel = object(saved.panel);
  const activity = object(saved.activity);
  const order = parseViews(activity.order);
  return {
    sidebar: {
      visible: sidebar.visible === true,
      width: clamp(number(sidebar.width), SIDEBAR_WIDTH),
      sections: parseSections(sidebar),
    },
    panel: {
      visible: panel.visible === true,
      height: clamp(number(panel.height), PANEL_HEIGHT),
      view: oneOf<PanelId>(panel.view, PANELS),
      maximized: panel.maximized === true,
    },
    activity: {
      order: withNewViews(order),
      hidden: parseViews(activity.hidden),
    },
    // Layouts saved before the status bar could be changed do not have this.
    status: saved.status === undefined ? DEFAULT_SHELL.status : parseStatus(saved.status),
  };
}

function parseStatus(value: unknown): ShellLayout["status"] {
  const saved = object(value);
  return {
    hidden: array(saved.hidden).map((item) => oneOf<StatusItem>(item, STATUS_ITEMS)),
    labels: saved.labels === true,
  };
}

function parseSections({ sections, view }: Record<string, unknown>): Section[] {
  // The sidebar used to show one view at a time.
  if (sections === undefined) return [newSection(parseViews([view])[0] ?? "explorer")];
  const parsed = array(sections).map((item) => {
    const section = object(item);
    const size = number(section.size);
    if (size <= 0) throw new LayoutError();
    return {
      view: oneOf<ViewId>(section.view, VIEWS),
      size,
      collapsed: section.collapsed === true,
    };
  });
  const views = new Set(parsed.map((section) => section.view));
  if (parsed.length === 0 || views.size !== parsed.length) throw new LayoutError();
  return parsed;
}

function parseViews(value: unknown): ViewId[] {
  return (
    array(value)
      // The process tree was a view before it became part of the Processes editor.
      .filter((view) => view !== "processes")
      .map((view) => oneOf<ViewId>(view, VIEWS))
  );
}
