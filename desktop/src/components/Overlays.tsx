import { Dialog } from "radix-ui";
import {
  type FormEvent,
  type KeyboardEvent,
  type ReactNode,
  useEffect,
  useMemo,
  useState,
} from "react";

import { COMMANDS } from "../commands/commands";
import { shortcutFor, useOverrides } from "../commands/shortcuts";
import { toBackendError } from "../ipc/client";
import { editorTitle } from "../editors/Editor";
import { useEditors } from "../stores/editors";
import { useInvestigations } from "../stores/investigations";
import { openEvents, openInvestigation, openProcess, openSettings } from "../stores/navigation";
import { type Overlay, type PickItem, useOverlay } from "../stores/overlay";
import { useProcesses } from "../stores/processes";
import { sentence } from "../utils/format";
import { fuzzyFilter } from "../utils/fuzzy";
import { EDITOR_ICON } from "./icons";
import { ProgramIcon } from "./ProgramIcon";

const LIMIT = 60;

type OverlayOf<K extends Overlay["kind"]> = Extract<Overlay, { kind: K }>;

export function Overlays() {
  const { overlay, close } = useOverlay();
  if (!overlay) return null;
  const picker = overlay.kind === "palette" || overlay.kind === "pick";
  return (
    <Dialog.Root open onOpenChange={(open) => !open && close()}>
      <Dialog.Portal>
        <Dialog.Overlay className={`fixed inset-0 z-40 ${picker ? "" : "bg-black/40"}`} />
        <Dialog.Content
          aria-describedby={undefined}
          onOpenAutoFocus={(event) => {
            const field = (event.currentTarget as Element).querySelector("input");
            if (!field) return;
            event.preventDefault();
            field.focus();
            // By default all text is selected, so typing would replace the leading `>`.
            if (picker) field.setSelectionRange(field.value.length, field.value.length);
            else field.select();
          }}
          className={`overlay fixed left-1/2 z-50 w-[min(36rem,calc(100vw-2rem))] -translate-x-1/2 outline-none ${
            picker ? "top-1.5 overflow-hidden" : "top-28 max-w-sm p-5"
          }`}
        >
          {overlay.kind === "palette" && <Palette key={overlay.text} initial={overlay.text} />}
          {overlay.kind === "pick" && (
            <Picker
              placeholder={overlay.placeholder}
              find={(text) => filter(overlay.items, text)}
            />
          )}
          {overlay.kind === "prompt" && <Prompt overlay={overlay} />}
          {overlay.kind === "confirm" && <Confirm overlay={overlay} />}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

function filter<T extends PickItem>(items: T[], text: string): T[] {
  return fuzzyFilter(text, items, (item) => item.label).slice(0, LIMIT);
}

/** Commands run through the palette since startup, most recent first. */
const recentCommands: string[] = [];

function Palette({ initial }: { initial: string }) {
  const overrides = useOverrides();
  const { data: processes } = useProcesses();
  const investigations = useInvestigations((state) => state.items);
  const open = useEditors((state) => state.open);

  const commands = useMemo(() => {
    const offered = COMMANDS.filter(
      ({ id, enabled }) => id !== "palette.commands" && enabled?.() !== false,
    );
    const items = offered.map((command) => ({
      label: command.title,
      detail: shortcutFor(command.id, overrides) ?? "",
      id: command.id,
      run: () => {
        recentCommands.splice(0, recentCommands.length, ...withFirst(recentCommands, command.id));
        command.run();
      },
    }));
    const rank = (id: string) => recentCommands.indexOf(id) + 1 || Infinity;
    return items.toSorted((a, b) => (rank(a.id) === rank(b.id) ? 0 : rank(a.id) - rank(b.id)));
  }, [overrides]);

  const places = useMemo<PickItem[]>(() => {
    const views: PickItem[] = [
      { label: "Usage", icon: EDITOR_ICON.usage, run: () => open({ type: "usage" }) },
      { label: "Overview", icon: EDITOR_ICON.overview, run: () => open({ type: "overview" }) },
      { label: "Processes", icon: EDITOR_ICON.processes, run: () => open({ type: "processes" }) },
      ...(
        [
          "network",
          "services",
          "events",
          "alerts",
          "rules",
          "http",
          "http_rules",
          "packets",
        ] as const
      ).map((type) => ({
        label: editorTitle({ type }),
        icon: EDITOR_ICON[type],
        run: () => (type === "events" ? openEvents() : open({ type })),
      })),
      ...investigations.map(({ id, name }) => ({
        label: name,
        icon: EDITOR_ICON.investigation,
        run: () => openInvestigation(id, name),
      })),
      { label: "Settings", icon: EDITOR_ICON.settings, run: () => openSettings() },
      {
        label: "Database settings",
        icon: EDITOR_ICON.settings,
        run: () => openSettings("database"),
      },
      {
        label: "Keyboard shortcuts",
        icon: EDITOR_ICON.settings,
        run: () => openSettings("shortcuts"),
      },
    ];
    // Newest first, because a process someone looks for has usually just started.
    const running = (processes ?? []).toReversed().map((process) => ({
      label: process.name,
      detail: String(process.key.pid),
      program: process.path,
      run: () => openProcess(process),
    }));
    return [...views, ...running];
  }, [processes, investigations, open]);

  const find = (text: string) => {
    if (text.startsWith(">")) return filter(commands, text.slice(1));
    const exact = places.filter((place) => place.detail === text.trim());
    return [...exact, ...filter(places, text).filter((place) => !exact.includes(place))];
  };

  return (
    <Picker
      initial={initial}
      placeholder="Process name or ID, view, or > for commands"
      find={find}
    />
  );
}

function withFirst(items: string[], first: string): string[] {
  return [first, ...items.filter((item) => item !== first)].slice(0, 8);
}

interface PickerProps {
  initial?: string;
  placeholder: string;
  find: (text: string) => PickItem[];
}

function Picker({ initial = "", placeholder, find }: PickerProps) {
  const close = useOverlay((state) => state.close);
  const [text, setText] = useState(initial);
  const [index, setIndex] = useState(0);
  const items = find(text);
  const selected = Math.min(index, items.length - 1);

  useEffect(() => {
    document.getElementById(`pick-${selected}`)?.scrollIntoView({ block: "nearest" });
  }, [selected]);

  const choose = (item: PickItem | undefined) => {
    if (!item) return;
    // Closed first, because the action may open another dialog.
    close();
    item.run();
  };

  const onKeyDown = (event: KeyboardEvent) => {
    if (event.key === "ArrowDown") setIndex((selected + 1) % Math.max(items.length, 1));
    else if (event.key === "ArrowUp") setIndex((selected - 1 + items.length) % (items.length || 1));
    else if (event.key === "Enter") choose(items[selected]);
    else return;
    event.preventDefault();
  };

  return (
    <>
      <Dialog.Title className="sr-only">{placeholder}</Dialog.Title>
      <input
        role="combobox"
        aria-expanded
        aria-controls="pick-list"
        aria-activedescendant={items.length > 0 ? `pick-${selected}` : undefined}
        aria-label={placeholder}
        placeholder={placeholder}
        spellCheck={false}
        className="h-10 w-full bg-transparent px-3.5 outline-none placeholder:text-secondary"
        value={text}
        onChange={(event) => {
          setText(event.target.value);
          setIndex(0);
        }}
        onKeyDown={onKeyDown}
      />
      <div id="pick-list" role="listbox" className="max-h-80 overflow-y-auto px-1 pb-1">
        {items.map((item, position) => {
          const Icon = item.icon;
          return (
            <div
              key={`${item.label}:${item.detail}`}
              id={`pick-${position}`}
              role="option"
              aria-selected={position === selected}
              tabIndex={-1}
              className={`flex h-7 items-center gap-2.5 rounded-[3px] px-2.5 ${
                position === selected ? "bg-active" : "hover:bg-hover"
              }`}
              onClick={() => choose(item)}
            >
              {item.program && <ProgramIcon path={item.program} />}
              {Icon && <Icon size={14} className="flex-none text-secondary" />}
              <span className="truncate">{item.label}</span>
              {item.detail && <span className="ml-auto pl-4 text-secondary">{item.detail}</span>}
            </div>
          );
        })}
        {items.length === 0 && <p className="px-2.5 py-1 text-secondary">Nothing matches</p>}
      </div>
    </>
  );
}

function Prompt({ overlay }: { overlay: OverlayOf<"prompt"> }) {
  const [text, setText] = useState(overlay.value);
  return (
    <ActionForm
      title={overlay.title}
      action={overlay.action}
      disabled={text.trim() === ""}
      submit={() => overlay.submit(text)}
    >
      {overlay.message && <p>{overlay.message}</p>}
      <input
        aria-label="Name"
        className="field w-full"
        maxLength={overlay.message ? 500 : 60}
        value={text}
        onChange={(event) => setText(event.target.value)}
      />
    </ActionForm>
  );
}

function Confirm({ overlay }: { overlay: OverlayOf<"confirm"> }) {
  return (
    <ActionForm
      title={overlay.title}
      action={overlay.action}
      submit={overlay.confirm}
      other={overlay.other}
    >
      <p>{overlay.message}</p>
    </ActionForm>
  );
}

interface ActionFormProps {
  title: string;
  action: string;
  disabled?: boolean;
  submit: () => Promise<void>;
  other?: { label: string; run: () => void } | undefined;
  children: ReactNode;
}

function ActionForm({ title, action, disabled = false, submit, other, children }: ActionFormProps) {
  const close = useOverlay((state) => state.close);
  const [error, setError] = useState<string>();
  const onSubmit = async (event: FormEvent) => {
    event.preventDefault();
    try {
      await submit();
      close();
    } catch (cause) {
      setError(toBackendError(cause).message);
    }
  };
  return (
    <form className="space-y-4" onSubmit={(event) => void onSubmit(event)}>
      <Dialog.Title className="font-semibold">{title}</Dialog.Title>
      {children}
      {error && (
        <p role="alert" className="text-critical">
          {sentence(error)}
        </p>
      )}
      <div className="flex justify-end gap-2">
        <button type="button" className="button" onClick={close}>
          Cancel
        </button>
        {other && (
          <button
            type="button"
            className="button"
            onClick={() => {
              close();
              other.run();
            }}
          >
            {other.label}
          </button>
        )}
        <button type="submit" className="button button-primary" disabled={disabled}>
          {action}
        </button>
      </div>
    </form>
  );
}
