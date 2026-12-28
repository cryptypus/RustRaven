import { Copy, type LucideIcon } from "lucide-react";
import { ContextMenu } from "radix-ui";
import { type MouseEvent, type ReactNode, useState } from "react";

import { useShortcut } from "../commands/shortcuts";
import { report } from "../stores/activity";
import { copy, selectedText } from "../menus/copy";

export interface MenuAction {
  label: string;
  icon: LucideIcon;
  run: () => void;
  /** Command whose shortcut is shown beside the label. */
  command?: string;
}

export type MenuEntry = MenuAction | "separator";

interface MenuProps {
  /** Entries for what was clicked. An empty list shows no menu. */
  entries: (target: Element) => MenuEntry[];
  children: ReactNode;
}

/** Adds a context menu to a single child element. Highlighted text can always be copied. */
export function Menu({ entries, children }: MenuProps) {
  const [shown, setShown] = useState<MenuEntry[]>([]);
  const prepare = (event: MouseEvent) => {
    // An inner menu has already opened.
    if (event.defaultPrevented) return;
    const target = event.target as Element;
    const next = entries(target);
    const text = selectedText(target);
    if (text) {
      if (next.length > 0) next.unshift("separator");
      next.unshift({ label: "Copy selection", icon: Copy, run: () => copy(text, "selection") });
    }
    setShown(next);
    if (next.length === 0) event.preventDefault();
  };
  return (
    <ContextMenu.Root>
      <ContextMenu.Trigger asChild onContextMenu={prepare}>
        {children}
      </ContextMenu.Trigger>
      <ContextMenu.Portal>
        <ContextMenu.Content className="overlay z-50 min-w-44 p-1">
          {shown.map((entry, index) =>
            entry === "separator" ? (
              // oxlint-disable-next-line react/no-array-index-key -- separators have no identity
              <ContextMenu.Separator key={index} className="mx-2 my-1 h-px bg-border" />
            ) : (
              <Action key={entry.label} action={entry} />
            ),
          )}
        </ContextMenu.Content>
      </ContextMenu.Portal>
    </ContextMenu.Root>
  );
}

function Action({ action }: { action: MenuAction }) {
  const shortcut = useShortcut(action.command ?? "");
  const Icon = action.icon;
  return (
    <ContextMenu.Item
      className="flex h-7 items-center gap-2.5 rounded-[3px] pr-3 pl-2 outline-none data-highlighted:bg-active"
      onSelect={() => {
        report(`Chose “${action.label}”`);
        action.run();
      }}
    >
      <Icon size={14} className="flex-none text-secondary" />
      {action.label}
      {shortcut && <span className="ml-auto pl-6 text-secondary">{shortcut}</span>}
    </ContextMenu.Item>
  );
}
