import { Bookmark, Search } from "lucide-react";
import { useEffect } from "react";
import { create } from "zustand";

import { Tree, type TreeRow } from "../components/Tree";
import type { SavedSearch } from "../ipc/bindings/SavedSearch";
import { request } from "../ipc/client";
import { deleteEntries } from "../menus/deleteEntries";
import { confirmDeletion } from "../stores/deletion";
import { run } from "../stores/notifications";
import { useOverlay } from "../stores/overlay";

const useSaved = create<{ items: SavedSearch[] }>()(() => ({ items: [] }));

function remove(items: SavedSearch[]) {
  confirmDeletion({
    items,
    names: ["saved search", "saved searches"],
    message: "Only the search itself is forgotten, not what it finds.",
    nameOf: ({ name }) => name,
    remove: async ({ name }) =>
      useSaved.setState({ items: await request("search.delete", { name }) }),
  });
}

export function SavedSearches({ onChoose }: { onChoose: (query: string) => void }) {
  const items = useSaved((state) => state.items);
  useEffect(() => run(async () => useSaved.setState({ items: await request("search.saved") })), []);
  if (items.length === 0) return null;
  const rows = items.map(({ name, query }) => ({
    id: name,
    label: name,
    detail: query,
    keepLabel: true,
    depth: 0,
    icon: Bookmark,
  }));
  const itemsOf = (chosen: TreeRow[]) =>
    items.filter(({ name }) => chosen.some(({ id }) => id === name));
  const onOpen = (row: TreeRow) => itemsOf([row]).forEach(({ query }) => onChoose(query));
  return (
    <Tree
      label="Saved searches"
      rows={rows}
      onOpen={onOpen}
      onToggle={() => undefined}
      selectable={() => true}
      onDelete={(chosen) => remove(itemsOf(chosen))}
      menu={(row, all) => [
        ...(all.length > 1
          ? []
          : [{ label: "Search", icon: Search, run: () => onOpen(row) }, "separator" as const]),
        ...deleteEntries(all, rows, (chosen) => remove(itemsOf(chosen))),
      ]}
    />
  );
}

export function SaveSearch({ query }: { query: string }) {
  const save = () =>
    useOverlay.getState().show({
      kind: "prompt",
      title: "Save search",
      value: query.slice(0, 60),
      action: "Save",
      submit: async (name) =>
        useSaved.setState({ items: await request("search.save", { name, query }) }),
    });
  return (
    <button
      type="button"
      className="px-3 pb-1 text-left text-secondary hover:text-primary"
      onClick={save}
    >
      Save this search
    </button>
  );
}
