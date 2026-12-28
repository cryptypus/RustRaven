import { Bookmark, X } from "lucide-react";
import { useEffect } from "react";
import { create } from "zustand";

import type { SavedSearch } from "../ipc/bindings/SavedSearch";
import { request } from "../ipc/client";
import { run } from "../stores/notifications";
import { useOverlay } from "../stores/overlay";

const useSaved = create<{ items: SavedSearch[] }>()(() => ({ items: [] }));

export function SavedSearches({ onChoose }: { onChoose: (query: string) => void }) {
  const items = useSaved((state) => state.items);
  useEffect(() => run(async () => useSaved.setState({ items: await request("search.saved") })), []);
  return (
    <ul>
      {items.map(({ name, query }) => (
        <li key={name} className="flex items-center gap-2 px-3 hover:bg-hover" title={query}>
          <Bookmark size={14} className="flex-none text-secondary" />
          <button
            type="button"
            className="h-6 min-w-0 flex-1 truncate text-left"
            onClick={() => onChoose(query)}
          >
            {name}
          </button>
          <button
            type="button"
            aria-label={`Forget ${name}`}
            className="icon-button size-5"
            onClick={() =>
              run(async () =>
                useSaved.setState({ items: await request("search.delete", { name }) }),
              )
            }
          >
            <X size={13} />
          </button>
        </li>
      ))}
    </ul>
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
