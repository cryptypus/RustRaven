export const VIEWS = [
  "explorer",
  "monitoring",
  "http",
  "investigations",
  "workspaces",
  "search",
] as const;
export type ViewId = (typeof VIEWS)[number];

export const PANELS = ["terminal", "output", "problems"] as const;
export type PanelId = (typeof PANELS)[number];

/** What the user can hide in the status bar. Problems always show. */
export const STATUS_ITEMS = ["cpu", "memory", "gpu", "network", "drive", "privileges"] as const;
export type StatusItem = (typeof STATUS_ITEMS)[number];

/** One open view in the sidebar. */
export interface Section {
  view: ViewId;
  /** Share of the height, relative to the other expanded sections. */
  size: number;
  collapsed: boolean;
}

/** Height of a section's header in pixels. */
export const SECTION_HEADER = 30;

/** Everything around the editors. */
export interface ShellLayout {
  /** Sections are listed from top to bottom. A visible sidebar has at least one. */
  sidebar: { visible: boolean; width: number; sections: Section[] };
  panel: { visible: boolean; height: number; view: PanelId; maximized: boolean };
  activity: { order: ViewId[]; hidden: ViewId[] };
  status: { hidden: StatusItem[]; labels: boolean };
}

export const SIDEBAR_WIDTH = { min: 170, max: 600 };
export const PANEL_HEIGHT = { min: 100, max: 900 };

export const DEFAULT_SHELL: ShellLayout = {
  sidebar: { visible: true, width: 240, sections: [newSection("explorer")] },
  panel: { visible: false, height: 200, view: "terminal", maximized: false },
  activity: { order: [...VIEWS], hidden: [] },
  status: { hidden: [], labels: false },
};

export function clamp(value: number, { min, max }: { min: number; max: number }): number {
  return Math.min(max, Math.max(min, Math.round(value)));
}

export function newSection(view: ViewId): Section {
  return { view, size: 1, collapsed: false };
}

/** Opens a view below the ones already open, or expands it where it is. */
export function openSection(sections: Section[], view: ViewId): Section[] {
  if (!sections.some((section) => section.view === view)) return [...sections, newSection(view)];
  return sections.map((section) =>
    section.view === view ? { ...section, collapsed: false } : section,
  );
}

/** Moves a section to a position, counted before it is taken out. */
export function moveSection(sections: Section[], view: ViewId, index: number): Section[] {
  const from = sections.findIndex((section) => section.view === view);
  const moved = sections[from];
  const target = index > from ? index - 1 : index;
  if (!moved || target === from || target < 0 || target >= sections.length) return sections;
  return sections.toSpliced(from, 1).toSpliced(target, 0, moved);
}

const MIN_SECTION_SHARE = 0.1;

/**
 * Moves the border above a section by a share of the height. The nearest expanded section
 * above it gains what this one loses.
 */
export function resizeSection(sections: Section[], view: ViewId, share: number): Section[] {
  const index = sections.findIndex((section) => section.view === view);
  const above = sections.findLastIndex((section, i) => i < index && !section.collapsed);
  const total = sections.reduce((sum, { size, collapsed }) => sum + (collapsed ? 0 : size), 0);
  const [upper, lower] = [sections[above], sections[index]];
  if (!upper || !lower) return sections;
  const grown = upper.size + share * total;
  const shrunk = lower.size - share * total;
  const least = MIN_SECTION_SHARE * total;
  if (grown < least || shrunk < least) return sections;
  return sections.with(above, { ...upper, size: grown }).with(index, { ...lower, size: shrunk });
}

/** Puts views that a saved order does not know yet after the one they normally follow. */
export function withNewViews(order: ViewId[]): ViewId[] {
  const complete = [...new Set(order)];
  VIEWS.forEach((view, index) => {
    if (complete.includes(view)) return;
    const before = VIEWS[index - 1];
    complete.splice(before ? complete.indexOf(before) + 1 : 0, 0, view);
  });
  return complete;
}

/** Moves a view to the place of another one. */
export function reorder(order: ViewId[], moved: ViewId, target: ViewId): ViewId[] {
  const index = order.indexOf(target);
  return order.filter((view) => view !== moved).toSpliced(index, 0, moved);
}
