import type { ProcessKey } from "../ipc/bindings/ProcessKey";

/** What a tab shows. Saved with the workspace, so it must stay plain data. */
export type EditorInput =
  | { type: "overview" }
  | { type: "usage" }
  | { type: "processes" }
  | { type: "settings" }
  | { type: "process"; key: ProcessKey; name: string }
  | { type: "file"; path: string }
  | { type: "network" }
  | { type: "services" }
  | { type: "events" }
  | { type: "event"; id: number }
  | { type: "alerts" }
  | { type: "alert"; id: number; name: string }
  | { type: "rules" }
  | { type: "http" }
  | { type: "http_rules" }
  | { type: "packets" }
  /** `null` is a rule that was not saved yet. */
  | { type: "rule"; id: string | null }
  | { type: "investigation"; id: number; name: string };

export interface Tab {
  id: string;
  input: EditorInput;
  pinned: boolean;
}

export interface Group {
  /** Pinned tabs always come first. */
  tabs: Tab[];
  /** `null` only when the group has no tabs. */
  active: string | null;
}

export type Direction = "row" | "column";
export type Side = "left" | "right" | "top" | "bottom";

export interface Split {
  direction: Direction;
  children: LayoutNode[];
  /** One fraction per child, adding up to 1. */
  sizes: number[];
}

export type LayoutNode = { group: string } | Split;

export interface EditorLayout {
  groups: Record<string, Group>;
  root: LayoutNode;
  activeGroup: string;
}

export const EMPTY_GROUP: Group = { tabs: [], active: null };

export function editorId(input: EditorInput): string {
  switch (input.type) {
    case "process":
      return `process:${input.key.pid}:${input.key.created_filetime ?? "unknown"}`;
    case "file":
      // Windows paths ignore case.
      return `file:${input.path.toLowerCase()}`;
    case "event":
    case "alert":
    case "rule":
    case "investigation":
      return `${input.type}:${input.id}`;
    default:
      return input.type;
  }
}

export function singleGroup(...inputs: EditorInput[]): EditorLayout {
  const tabs = inputs.map((input) => ({ id: editorId(input), input, pinned: false }));
  return {
    groups: { "1": { tabs, active: tabs[0]?.id ?? null } },
    root: { group: "1" },
    activeGroup: "1",
  };
}

export function groupOf(layout: EditorLayout, id: string): Group {
  return layout.groups[id] ?? EMPTY_GROUP;
}

export function activeTab(layout: EditorLayout): Tab | undefined {
  const group = groupOf(layout, layout.activeGroup);
  return group.tabs.find((tab) => tab.id === group.active);
}

/** Group ids in reading order. */
export function groupOrder(node: LayoutNode): string[] {
  return "group" in node ? [node.group] : node.children.flatMap(groupOrder);
}

function withGroup(layout: EditorLayout, id: string, group: Group): EditorLayout {
  return { ...layout, groups: { ...layout.groups, [id]: group } };
}

/**
 * Shows an editor. An editor that is already open is activated instead of opened again,
 * looking in the active group first. With `group`, only that group is considered.
 */
export function openEditor(layout: EditorLayout, input: EditorInput, group?: string): EditorLayout {
  const id = editorId(input);
  const candidates = group ? [group] : [layout.activeGroup, ...groupOrder(layout.root)];
  const existing = candidates.find((g) => groupOf(layout, g).tabs.some((tab) => tab.id === id));
  if (existing) return activate(layout, existing, id);

  const target = group ?? layout.activeGroup;
  const { tabs, active } = groupOf(layout, target);
  // Next to the current tab, but never among pinned tabs.
  const position = Math.max(
    tabs.findIndex((tab) => tab.id === active) + 1,
    tabs.filter((tab) => tab.pinned).length,
  );
  const next = { ...layout, activeGroup: target };
  return withGroup(next, target, {
    tabs: tabs.toSpliced(position, 0, { id, input, pinned: false }),
    active: id,
  });
}

export function activate(layout: EditorLayout, group: string, tab: string): EditorLayout {
  const current = groupOf(layout, group);
  if (!current.tabs.some((candidate) => candidate.id === tab)) return layout;
  return withGroup({ ...layout, activeGroup: group }, group, { ...current, active: tab });
}

export function focusGroup(layout: EditorLayout, group: string): EditorLayout {
  if (group === layout.activeGroup || !layout.groups[group]) return layout;
  return { ...layout, activeGroup: group };
}

/** Activates the next (`1`) or previous (`-1`) tab in the active group, wrapping around. */
export function cycleTab(layout: EditorLayout, step: 1 | -1): EditorLayout {
  const { tabs, active } = groupOf(layout, layout.activeGroup);
  const index = tabs.findIndex((tab) => tab.id === active);
  const next = tabs[(index + step + tabs.length) % tabs.length];
  return next ? activate(layout, layout.activeGroup, next.id) : layout;
}

/** Closes tabs that match. A group left empty disappears unless it is the only one. */
export function closeTabs(
  layout: EditorLayout,
  group: string,
  shouldClose: (tab: Tab, index: number) => boolean,
): EditorLayout {
  const { tabs, active } = groupOf(layout, group);
  const kept = tabs.filter((tab, index) => !shouldClose(tab, index));
  if (kept.length === tabs.length) return layout;

  let nextActive = active;
  if (!kept.some((tab) => tab.id === active)) {
    // Prefer the tab that moves into the closed tab's place, then the one before it.
    const index = tabs.findIndex((tab) => tab.id === active);
    const after = tabs.slice(index).find((tab) => kept.includes(tab));
    const before = tabs.slice(0, index).findLast((tab) => kept.includes(tab));
    nextActive = (after ?? before)?.id ?? null;
  }
  return dropEmptyGroup(withGroup(layout, group, { tabs: kept, active: nextActive }), group);
}

export function togglePin(layout: EditorLayout, group: string, tab: string): EditorLayout {
  const current = groupOf(layout, group);
  const tabs = current.tabs.map((candidate) =>
    candidate.id === tab ? { ...candidate, pinned: !candidate.pinned } : candidate,
  );
  return withGroup(layout, group, { ...current, tabs: pinnedFirst(tabs) });
}

function pinnedFirst(tabs: Tab[]): Tab[] {
  return [...tabs.filter((tab) => tab.pinned), ...tabs.filter((tab) => !tab.pinned)];
}

/** Moves a tab to a position in the same or another group and activates it. */
export function moveTab(
  layout: EditorLayout,
  from: string,
  tab: string,
  to: string,
  index: number,
): EditorLayout {
  const source = groupOf(layout, from);
  const position = source.tabs.findIndex((candidate) => candidate.id === tab);
  const moved = source.tabs[position];
  if (!moved || !layout.groups[to]) return layout;

  if (from === to) {
    const target = index > position ? index - 1 : index;
    const tabs = source.tabs.toSpliced(position, 1).toSpliced(target, 0, moved);
    return activate(withGroup(layout, from, { ...source, tabs: pinnedFirst(tabs) }), to, tab);
  }
  const target = groupOf(layout, to);
  const next = target.tabs.some((candidate) => candidate.id === tab)
    ? layout
    : withGroup(layout, to, {
        ...target,
        tabs: pinnedFirst(target.tabs.toSpliced(index, 0, moved)),
      });
  return closeTabs(activate(next, to, tab), from, (candidate) => candidate.id === tab);
}

/** Creates a group beside another one. Without `input` it copies the active editor. */
export function splitGroup(
  layout: EditorLayout,
  group: string,
  side: Side,
  input = groupOf(layout, group).tabs.find((tab) => tab.id === groupOf(layout, group).active)
    ?.input,
): EditorLayout {
  if (!layout.groups[group]) return layout;
  const id = String(Math.max(...Object.keys(layout.groups).map(Number)) + 1);
  const next: EditorLayout = {
    groups: { ...layout.groups, [id]: EMPTY_GROUP },
    root: insertBeside(layout.root, group, id, side),
    activeGroup: id,
  };
  return input ? openEditor(next, input, id) : next;
}

/** Moves a tab into a new group at the given side of `target`. */
export function splitWithTab(
  layout: EditorLayout,
  from: string,
  tab: string,
  target: string,
  side: Side,
): EditorLayout {
  const source = groupOf(layout, from);
  const moved = source.tabs.find((candidate) => candidate.id === tab);
  // Splitting a group with its only tab would recreate the same layout.
  if (!moved || (from === target && source.tabs.length === 1)) return layout;
  return closeTabs(
    splitGroup(layout, target, side, moved.input),
    from,
    (candidate) => candidate.id === tab,
  );
}

function insertBeside(node: LayoutNode, target: string, added: string, side: Side): LayoutNode {
  const direction: Direction = side === "left" || side === "right" ? "row" : "column";
  const first = side === "left" || side === "top";
  if ("group" in node) {
    if (node.group !== target) return node;
    const children = first ? [{ group: added }, node] : [node, { group: added }];
    return { direction, children, sizes: [0.5, 0.5] };
  }
  const index = node.children.findIndex((child) => "group" in child && child.group === target);
  if (index >= 0 && node.direction === direction) {
    const half = (node.sizes[index] ?? 0) / 2;
    return {
      direction,
      children: node.children.toSpliced(first ? index : index + 1, 0, { group: added }),
      sizes: node.sizes.toSpliced(index, 1, half, half),
    };
  }
  return {
    ...node,
    children: node.children.map((child) => insertBeside(child, target, added, side)),
  };
}

function dropEmptyGroup(layout: EditorLayout, id: string): EditorLayout {
  if (groupOf(layout, id).tabs.length > 0 || Object.keys(layout.groups).length === 1) return layout;
  const order = groupOrder(layout.root);
  const { [id]: _removed, ...groups } = layout.groups;
  const neighbour = order[order.indexOf(id) - 1] ?? order[1] ?? id;
  return {
    groups,
    root: removeGroup(layout.root, id) ?? layout.root,
    activeGroup: layout.activeGroup === id ? neighbour : layout.activeGroup,
  };
}

function removeGroup(node: LayoutNode, id: string): LayoutNode | undefined {
  if ("group" in node) return node.group === id ? undefined : node;
  const children: LayoutNode[] = [];
  const sizes: number[] = [];
  node.children.forEach((child, index) => {
    const kept = removeGroup(child, id);
    const size = node.sizes[index] ?? 0;
    if (!kept) return;
    if (!("group" in kept) && kept.direction === node.direction) {
      // A nested split in the same direction is the same as being part of this one.
      children.push(...kept.children);
      sizes.push(...kept.sizes.map((inner) => inner * size));
    } else {
      children.push(kept);
      sizes.push(size);
    }
  });
  if (children.length <= 1) return children[0];
  const total = sizes.reduce((sum, size) => sum + size, 0);
  return { ...node, children, sizes: sizes.map((size) => size / total) };
}

/** Sets the sizes of the split found by following child indexes from the root. */
export function resizeSplit(layout: EditorLayout, path: number[], sizes: number[]): EditorLayout {
  const update = (node: LayoutNode, [index, ...rest]: number[]): LayoutNode => {
    if ("group" in node) return node;
    if (index === undefined) return { ...node, sizes };
    return {
      ...node,
      children: node.children.map((child, i) => (i === index ? update(child, rest) : child)),
    };
  };
  return { ...layout, root: update(layout.root, path) };
}
