import { create } from "zustand";

import {
  activeTab,
  closeTabs,
  type EditorInput,
  type EditorLayout,
  editorId,
  groupOrder,
  openEditor,
  singleGroup,
} from "../layout/editors";

const HISTORY_LIMIT = 100;

interface EditorState {
  layout: EditorLayout;
  /** Editors in the order they were shown. */
  history: EditorInput[];
  position: number;
  /** Applies a change to the layout and records the editor it leads to. */
  update: (change: (layout: EditorLayout) => EditorLayout) => void;
  open: (input: EditorInput) => void;
  /** Closes an editor in every group, when what it shows was deleted. */
  close: (input: EditorInput) => void;
  /** Goes back (`-1`) or forward (`1`), opening the editor again if it was closed. */
  navigate: (step: 1 | -1) => void;
  load: (layout: EditorLayout) => void;
}

export const useEditors = create<EditorState>()((set, get) => ({
  layout: singleGroup(),
  history: [],
  position: -1,

  update: (change) => {
    const state = get();
    const layout = change(state.layout);
    if (layout === state.layout) return;
    const shown = activeTab(layout)?.input;
    const current = state.history[state.position];
    if (!shown || (current && editorId(current) === editorId(shown))) {
      set({ layout });
      return;
    }
    const history = [...state.history.slice(0, state.position + 1), shown].slice(-HISTORY_LIMIT);
    set({ layout, history, position: history.length - 1 });
  },

  open: (input) => get().update((layout) => openEditor(layout, input)),

  close: (input) =>
    get().update((layout) =>
      groupOrder(layout.root).reduce(
        (current, group) => closeTabs(current, group, ({ id }) => id === editorId(input)),
        layout,
      ),
    ),

  navigate: (step) => {
    const { history, position, layout } = get();
    const target = history[position + step];
    if (target) set({ layout: openEditor(layout, target), position: position + step });
  },

  load: (layout) => {
    const shown = activeTab(layout)?.input;
    set({ layout, history: shown ? [shown] : [], position: shown ? 0 : -1 });
  },
}));
