import { Trash2 } from "lucide-react";

import type { MenuEntry } from "../components/Menu";

/** Deletes what is selected, or everything of its kind. */
export function deleteEntries<T>(
  chosen: T[],
  all: T[],
  remove: (items: T[]) => void,
): Exclude<MenuEntry, "separator">[] {
  const entries: Exclude<MenuEntry, "separator">[] = [
    {
      label: chosen.length > 1 ? `Delete ${chosen.length} selected` : "Delete",
      icon: Trash2,
      run: () => remove(chosen),
    },
  ];
  if (all.length > chosen.length) {
    entries.push({ label: `Delete all ${all.length}`, icon: Trash2, run: () => remove(all) });
  }
  return entries;
}
