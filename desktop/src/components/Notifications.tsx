import { Check, CircleAlert, X } from "lucide-react";

import { useNotifications } from "../stores/notifications";
import { sentence } from "../utils/format";

/** Problems, shown until they are dismissed. */
export function Notifications() {
  const { items, dismiss } = useNotifications();
  return (
    <div className="fixed right-3 bottom-9 z-50 flex w-80 flex-col gap-2">
      {items
        .filter(({ kind }) => kind === "error")
        .map(({ id, message }) => (
          <div key={id} role="alert" className="overlay flex items-start gap-2.5 py-2 pr-2 pl-3">
            <CircleAlert size={15} className="mt-1 flex-none text-critical" />
            <p className="min-w-0 flex-1 py-0.5 wrap-anywhere select-text">{sentence(message)}</p>
            <button
              type="button"
              aria-label="Dismiss"
              className="icon-button"
              onClick={() => dismiss(id)}
            >
              <X size={14} />
            </button>
          </div>
        ))}
    </div>
  );
}

/** The latest confirmation, as a quiet part of the status bar. */
export function Confirmation() {
  const latest = useNotifications((state) =>
    state.items.findLast(({ kind }) => kind === "success"),
  );
  return (
    <output className="flex min-w-0 items-center gap-1.5 px-1.5">
      {latest && (
        <>
          <Check size={13} className="flex-none" />
          <span className="truncate">{latest.message}</span>
        </>
      )}
    </output>
  );
}
