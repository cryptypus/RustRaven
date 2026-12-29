import { toBackendError } from "../ipc/client";
import { confirmDone, notify } from "./notifications";
import { useOverlay } from "./overlay";

interface Deletion<T> {
  items: T[];
  /** One and several of them, such as "session" and "sessions". */
  names: [one: string, many: string];
  /** What is lost with them. */
  message: string;
  nameOf: (item: T) => string;
  remove: (item: T) => Promise<unknown>;
  /** Afterwards, also if something failed. */
  done?: () => Promise<unknown>;
}

/** Asks once and deletes them all. If one fails, the others still are, and it is named. */
export function confirmDeletion<T>(deletion: Deletion<T>) {
  const { items, names, message, nameOf, remove, done } = deletion;
  const [first] = items;
  if (first === undefined) return;
  const count = (n: number) => (n === 1 ? `1 ${names[0]}` : `${n} ${names[1]}`);
  useOverlay.getState().show({
    kind: "confirm",
    title: items.length === 1 ? `Delete “${nameOf(first)}”?` : `Delete ${count(items.length)}?`,
    message,
    action: "Delete",
    confirm: async () => {
      const failures: string[] = [];
      for (const item of items) {
        try {
          await remove(item);
        } catch (error) {
          failures.push(`${nameOf(item)} was not deleted: ${toBackendError(error).message}`);
        }
      }
      await done?.();
      if (failures.length > 0) notify(failures.join("\n"));
      if (items.length > failures.length) {
        confirmDone(`Deleted ${count(items.length - failures.length)}`);
      }
    },
  });
}
