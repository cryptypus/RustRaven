import { create } from "zustand";

import type { SortColumn } from "../processes/arrange";

interface ProcessViewState {
  mode: "list" | "tree" | "ended";
  filter: string;
  sort: { column: SortColumn; descending: boolean };
  collapsed: ReadonlySet<string>;
  selected: string | undefined;
  /** Whether the selected process is described beside the list. */
  details: boolean;
  toggleCollapsed: (id: string) => void;
}

/** How the Processes page is set up. Kept while its tab is not shown. */
export const useProcessView = create<ProcessViewState>()((set) => ({
  mode: "list",
  filter: "",
  sort: { column: "name", descending: false },
  collapsed: new Set(),
  selected: undefined,
  details: true,
  toggleCollapsed: (id) =>
    set(({ collapsed }) => {
      const next = new Set(collapsed);
      if (!next.delete(id)) next.add(id);
      return { collapsed: next };
    }),
}));
