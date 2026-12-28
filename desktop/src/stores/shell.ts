import { create } from "zustand";

import {
  clamp,
  DEFAULT_SHELL,
  PANEL_HEIGHT,
  moveSection,
  openSection,
  type PanelId,
  reorder,
  resizeSection,
  type ShellLayout,
  type StatusItem,
  SIDEBAR_WIDTH,
  type ViewId,
} from "../layout/shell";

interface ShellState {
  layout: ShellLayout;
  load: (layout: ShellLayout) => void;
  toggleSidebar: () => void;
  showView: (view: ViewId) => void;
  closeView: (view: ViewId) => void;
  toggleSection: (view: ViewId) => void;
  moveSection: (view: ViewId, index: number) => void;
  /** Moves the border above a section by a share of the sidebar. */
  resizeSections: (view: ViewId, share: number) => void;
  resizeSidebar: (width: number) => void;
  moveView: (view: ViewId, target: ViewId) => void;
  toggleViewHidden: (view: ViewId) => void;
  toggleStatusItem: (item: StatusItem) => void;
  toggleStatusLabels: () => void;
  resetStatus: () => void;
  togglePanel: () => void;
  showPanel: (view: PanelId) => void;
  resizePanel: (height: number) => void;
  togglePanelMaximized: () => void;
}

export const useShell = create<ShellState>()((set) => {
  const change = (update: (layout: ShellLayout) => Partial<ShellLayout>) =>
    set(({ layout }) => ({ layout: { ...layout, ...update(layout) } }));

  return {
    layout: DEFAULT_SHELL,
    load: (layout) => set({ layout }),
    toggleSidebar: () =>
      change(({ sidebar }) => ({ sidebar: { ...sidebar, visible: !sidebar.visible } })),
    showView: (view) =>
      change(({ sidebar }) => ({
        sidebar: { ...sidebar, sections: openSection(sidebar.sections, view), visible: true },
      })),
    closeView: (view) =>
      change(({ sidebar }) => {
        const sections = sidebar.sections.filter((section) => section.view !== view);
        // The last view stays for when the sidebar is shown again.
        if (sections.length === 0) return { sidebar: { ...sidebar, visible: false } };
        return { sidebar: { ...sidebar, sections } };
      }),
    toggleSection: (view) =>
      change(({ sidebar }) => ({
        sidebar: {
          ...sidebar,
          sections: sidebar.sections.map((section) =>
            section.view === view ? { ...section, collapsed: !section.collapsed } : section,
          ),
        },
      })),
    moveSection: (view, index) =>
      change(({ sidebar }) => ({
        sidebar: { ...sidebar, sections: moveSection(sidebar.sections, view, index) },
      })),
    resizeSections: (view, share) =>
      change(({ sidebar }) => ({
        sidebar: { ...sidebar, sections: resizeSection(sidebar.sections, view, share) },
      })),
    resizeSidebar: (width) =>
      change(({ sidebar }) => ({ sidebar: { ...sidebar, width: clamp(width, SIDEBAR_WIDTH) } })),
    moveView: (view, target) =>
      change(({ activity }) => ({
        activity: { ...activity, order: reorder(activity.order, view, target) },
      })),
    toggleViewHidden: (view) =>
      change(({ activity }) => ({
        activity: {
          ...activity,
          hidden: activity.hidden.includes(view)
            ? activity.hidden.filter((hidden) => hidden !== view)
            : [...activity.hidden, view],
        },
      })),
    toggleStatusItem: (item) =>
      change(({ status }) => ({
        status: {
          ...status,
          hidden: status.hidden.includes(item)
            ? status.hidden.filter((hidden) => hidden !== item)
            : [...status.hidden, item],
        },
      })),
    toggleStatusLabels: () =>
      change(({ status }) => ({ status: { ...status, labels: !status.labels } })),
    resetStatus: () => change(() => ({ status: DEFAULT_SHELL.status })),
    togglePanel: () =>
      change(({ panel }) => ({ panel: { ...panel, visible: !panel.visible, maximized: false } })),
    showPanel: (view) => change(({ panel }) => ({ panel: { ...panel, view, visible: true } })),
    resizePanel: (height) =>
      change(({ panel }) => ({
        panel: { ...panel, height: clamp(height, PANEL_HEIGHT), maximized: false },
      })),
    togglePanelMaximized: () =>
      change(({ panel }) => ({ panel: { ...panel, visible: true, maximized: !panel.maximized } })),
  };
});
