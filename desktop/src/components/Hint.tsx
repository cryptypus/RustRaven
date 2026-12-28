import { Tooltip } from "radix-ui";
import type { ReactNode } from "react";

import { useShortcut } from "../commands/shortcuts";

interface HintProps {
  text: string;
  command?: string;
  side?: "top" | "right" | "bottom";
  children: ReactNode;
}

/** Names an icon button on hover and keyboard focus. */
export function Hint({ text, command = "", side = "bottom", children }: HintProps) {
  const shortcut = useShortcut(command);
  return (
    <Tooltip.Root>
      <Tooltip.Trigger asChild>{children}</Tooltip.Trigger>
      <Tooltip.Portal>
        <Tooltip.Content side={side} sideOffset={6} className="overlay z-50 px-2 py-1">
          {text}
          {shortcut && <span className="ml-3 text-secondary">{shortcut}</span>}
        </Tooltip.Content>
      </Tooltip.Portal>
    </Tooltip.Root>
  );
}
