import { type KeyboardEvent, useEffect, useState } from "react";

import { COMMANDS, type Command } from "../commands/commands";
import { chordOf } from "../commands/keys";
import { commandFor, setRecording, shortcutFor, useOverrides } from "../commands/shortcuts";
import { useSystem } from "../stores/system";
import { SaveError } from "./Choice";
import { useSave } from "./useSave";

export function ShortcutSettings() {
  const overrides = useOverrides();
  const locked = useSystem((state) => (state.settings?.problem ?? null) !== null);
  const { apply, error } = useSave();
  const [filter, setFilter] = useState("");
  const [recording, setRecordingFor] = useState<string>();
  const [taken, setTaken] = useState<string>();

  useEffect(() => {
    setRecording(recording !== undefined);
    return () => setRecording(false);
  }, [recording]);

  const stop = () => {
    setRecordingFor(undefined);
    setTaken(undefined);
  };

  /** Saves a shortcut, or removes the user's choice when `keys` is `undefined`. */
  const assign = (command: Command, keys: string | undefined) =>
    void apply((config) => {
      const { [command.id]: _previous, ...keybindings } = config.keybindings;
      if (keys !== undefined && keys !== command.keys) keybindings[command.id] = keys;
      return { ...config, keybindings };
    });

  const onKeyDown = (event: KeyboardEvent, command: Command) => {
    event.preventDefault();
    if (event.key === "Escape") return stop();
    const chord = chordOf(event.nativeEvent);
    if (!chord) return;
    const other = commandFor(chord, overrides);
    if (other && other !== command.id) {
      const title = COMMANDS.find((candidate) => candidate.id === other)?.title;
      setTaken(`${chord} is used by “${title}”`);
      return;
    }
    assign(command, chord);
    stop();
  };

  const text = filter.trim().toLowerCase();
  const shown = COMMANDS.filter((command) =>
    `${command.title} ${shortcutFor(command.id, overrides) ?? ""}`.toLowerCase().includes(text),
  );

  return (
    <>
      <input
        type="search"
        aria-label="Filter commands"
        placeholder="Filter by command or key"
        className="field w-full max-w-72"
        value={filter}
        onChange={(event) => setFilter(event.target.value)}
      />
      <SaveError error={error} />
      <ul className="-mx-2">
        {shown.map((command) => {
          const keys = shortcutFor(command.id, overrides);
          return (
            <li
              key={command.id}
              className="group flex min-h-8 items-center gap-2 rounded-[3px] px-2 hover:bg-hover"
            >
              <span className="min-w-0 flex-1">{command.title}</span>
              {recording === command.id ? (
                <button
                  type="button"
                  // The button that was clicked is replaced by this one.
                  ref={(element) => element?.focus()}
                  className="text-accent outline-none"
                  onKeyDown={(event) => onKeyDown(event, command)}
                  onBlur={stop}
                >
                  {taken ?? "Press the new shortcut, or Esc"}
                </button>
              ) : (
                <>
                  {!locked && (
                    <span className="flex gap-3 text-secondary opacity-0 group-focus-within:opacity-100 group-hover:opacity-100">
                      <Action
                        label="Change"
                        command={command}
                        onClick={() => setRecordingFor(command.id)}
                      />
                      {keys && (
                        <Action
                          label="Remove"
                          command={command}
                          onClick={() => assign(command, "")}
                        />
                      )}
                      {command.id in overrides && (
                        <Action
                          label="Reset"
                          command={command}
                          onClick={() => assign(command, undefined)}
                        />
                      )}
                    </span>
                  )}
                  <span className="w-36 text-right">{keys}</span>
                </>
              )}
            </li>
          );
        })}
      </ul>
      {shown.length === 0 && <p className="text-secondary">No command matches</p>}
    </>
  );
}

interface ActionProps {
  label: string;
  command: Command;
  onClick: () => void;
}

function Action({ label, command, onClick }: ActionProps) {
  return (
    <button
      type="button"
      aria-label={`${label} shortcut for ${command.title}`}
      className="hover:text-primary"
      onClick={onClick}
    >
      {label}
    </button>
  );
}
