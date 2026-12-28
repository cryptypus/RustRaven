import { useEffect } from "react";

import { useOverlay } from "../stores/overlay";
import { useSystem } from "../stores/system";
import { COMMANDS, runCommand } from "./commands";
import { chordOf } from "./keys";

type Overrides = Record<string, string | undefined>;

const NO_OVERRIDES: Overrides = {};

/** The shortcut in use for a command: the user's choice, or else the default. */
export function shortcutFor(id: string, overrides: Overrides): string | undefined {
  const keys = overrides[id] ?? COMMANDS.find((command) => command.id === id)?.keys;
  return keys === "" ? undefined : keys;
}

export function commandFor(chord: string, overrides: Overrides): string | undefined {
  return COMMANDS.find((command) => shortcutFor(command.id, overrides) === chord)?.id;
}

export function useOverrides(): Overrides {
  return useSystem((state) => state.settings?.config.keybindings ?? NO_OVERRIDES);
}

export function useShortcut(id: string): string | undefined {
  return shortcutFor(id, useOverrides());
}

let recording = false;

/** While the user is choosing a new shortcut, key presses must not run commands. */
export function setRecording(active: boolean) {
  recording = active;
}

export function useGlobalShortcuts() {
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (recording) return;
      const chord = chordOf(event);
      if (!chord) return;
      const overrides = useSystem.getState().settings?.config.keybindings ?? NO_OVERRIDES;
      const id = commandFor(chord, overrides);
      if (!id) return;
      event.preventDefault();
      event.stopPropagation();
      // Behind an open dialog only the palette commands make sense.
      if (useOverlay.getState().overlay && !id.startsWith("palette.")) return;
      runCommand(id);
    };
    window.addEventListener("keydown", onKeyDown, { capture: true });
    return () => window.removeEventListener("keydown", onKeyDown, { capture: true });
  }, []);
}
