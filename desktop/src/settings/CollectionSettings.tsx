import { Plus, X } from "lucide-react";
import { type FormEvent, type ReactNode, useCallback, useState } from "react";

import type { CollectorState } from "../ipc/bindings/CollectorState";
import type { CollectorStatus } from "../ipc/bindings/CollectorStatus";
import type { Config } from "../ipc/bindings/Config";
import { request } from "../ipc/client";
import { run } from "../stores/notifications";
import { createPolled } from "../stores/polled";
import { useSystem } from "../stores/system";
import { chooseFolder } from "../utils/choosePath";
import { formatCount } from "../utils/format";
import { useRequest } from "../utils/useRequest";
import { SaveError } from "./Choice";
import { useSave } from "./useSave";

const collectors = createPolled(() => request("collector.list"), 2_000);

export function CollectionSettings() {
  const { data, error } = collectors.use();
  const settings = useSystem((state) => state.settings);
  const { apply, error: saveError } = useSave();
  const loadChannels = useCallback(() => request("collector.channels"), []);
  const { data: channels } = useRequest(loadChannels);
  if (!settings) return null;
  const locked = settings.problem !== null;
  const { collection } = settings.config;
  type List = "channels" | "folders" | "registry_keys";
  const change = (list: List, next: string[]) =>
    void apply((config: Config) => ({
      ...config,
      collection: { ...config.collection, [list]: next },
    }));

  return (
    <>
      {error && <p className="text-critical">{error.message}</p>}
      <ul className="space-y-3">
        {data?.map((collector) => (
          <CollectorRow key={collector.id} collector={collector} locked={locked} />
        ))}
      </ul>
      <SaveError error={saveError} />
      <EditableList
        title="Event log channels"
        entries={collection.channels}
        locked={locked}
        onChange={(next) => change("channels", next)}
        suggestions={channels}
        placeholder="Channel, such as Security"
      />
      <EditableList
        title="Watched folders"
        entries={collection.folders}
        locked={locked}
        onChange={(next) => change("folders", next)}
        placeholder="Complete path"
        browse={() => chooseFolder("Watch a folder")}
      />
      <EditableList
        title="Watched registry keys"
        entries={collection.registry_keys}
        locked={locked}
        onChange={(next) => change("registry_keys", next)}
        placeholder="HKCU\… or HKLM\…"
      />
    </>
  );
}

function stateText(state: CollectorState): ReactNode {
  switch (state.state) {
    case "running":
      return null;
    case "stopped":
      return "Off";
    case "starting":
      return "Starting…";
    case "unavailable":
      return state.reason;
    case "failed":
      return (
        <span className="text-critical">Stopped working and will be restarted: {state.reason}</span>
      );
  }
}

function CollectorRow({ collector, locked }: { collector: CollectorStatus; locked: boolean }) {
  const { id, info, state, events, events_per_second: rate, errors, last_error } = collector;
  const text = stateText(state);
  const toggle = () =>
    run(async () => {
      await request("collector.switch", { id, enabled: state.state === "stopped" });
      await Promise.all([collectors.refresh(), useSystem.getState().refresh()]);
    });
  return (
    <li className="flex items-start gap-3">
      <input
        type="checkbox"
        id={`collector-${id}`}
        className="mt-1 accent-accent"
        checked={state.state !== "stopped"}
        disabled={locked}
        onChange={toggle}
      />
      <div className="min-w-0 flex-1">
        <label htmlFor={`collector-${id}`}>{info.name}</label>
        <p className="text-secondary">{info.description}</p>
        {text && <p>{text}</p>}
        {last_error && state.state === "running" && (
          <p className="text-medium">
            {errors === 1 ? "1 problem" : `${formatCount(errors)} problems`}, the latest:{" "}
            {last_error}
          </p>
        )}
      </div>
      {state.state === "running" && (
        <span className="flex-none text-right text-secondary tabular-nums">
          {events === 1 ? "1 event" : `${formatCount(events)} events`}
          {rate >= 0.1 && <span className="block">{rate.toFixed(1)} per second</span>}
        </span>
      )}
    </li>
  );
}

interface EditableListProps {
  title: string;
  entries: string[];
  locked: boolean;
  placeholder: string;
  suggestions?: string[] | undefined;
  browse?: () => Promise<string | null>;
  onChange: (entries: string[]) => void;
}

function EditableList(props: EditableListProps) {
  const { title, entries, locked, placeholder, suggestions, browse, onChange } = props;
  const [text, setText] = useState("");
  const add = (entry: string) => {
    const value = entry.trim();
    setText("");
    if (value && !entries.some((e) => e.toLowerCase() === value.toLowerCase())) {
      onChange([...entries, value]);
    }
  };
  const listId = `suggestions-${title.replaceAll(" ", "-")}`;
  return (
    <section>
      <h2 className="mb-1 font-semibold">{title}</h2>
      {entries.map((entry) => (
        <div key={entry} className="flex min-h-7 items-center gap-2">
          <span className="min-w-0 flex-1 truncate" title={entry}>
            {entry}
          </span>
          <button
            type="button"
            aria-label={`Remove ${entry}`}
            className="icon-button"
            disabled={locked}
            onClick={() => onChange(entries.filter((other) => other !== entry))}
          >
            <X size={14} />
          </button>
        </div>
      ))}
      <form
        className="mt-1 flex gap-2"
        onSubmit={(event: FormEvent) => {
          event.preventDefault();
          add(text);
        }}
      >
        <input
          aria-label={`Add to ${title.toLowerCase()}`}
          placeholder={placeholder}
          spellCheck={false}
          list={suggestions ? listId : undefined}
          className="field min-w-0 flex-1"
          disabled={locked}
          value={text}
          onChange={(event) => setText(event.target.value)}
        />
        {suggestions && (
          <datalist id={listId}>
            {suggestions.map((suggestion) => (
              <option key={suggestion}>{suggestion}</option>
            ))}
          </datalist>
        )}
        {browse && (
          <button
            type="button"
            className="button"
            disabled={locked}
            onClick={() => run(async () => add((await browse()) ?? ""))}
          >
            Browse
          </button>
        )}
        <button type="submit" aria-label={`Add ${title}`} className="button px-2" disabled={locked}>
          <Plus size={14} />
        </button>
      </form>
    </section>
  );
}
