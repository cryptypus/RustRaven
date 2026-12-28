import {
  Database,
  FolderOpen,
  Keyboard,
  Library,
  type LucideIcon,
  Radio,
  SlidersHorizontal,
} from "lucide-react";
import { type ComponentType, type KeyboardEvent, useRef } from "react";

import { type SettingsSection, useNavigation } from "../stores/navigation";
import { useSystem } from "../stores/system";
import { useScrollMemory } from "../utils/scrollMemory";
import { CollectionSettings } from "./CollectionSettings";
import { DatabaseSettings } from "./DatabaseSettings";
import { FileSettings } from "./FileSettings";
import { GeneralSettings } from "./GeneralSettings";
import { LibrarySettings } from "./LibrarySettings";
import { ShortcutSettings } from "./ShortcutSettings";

interface Section {
  id: SettingsSection;
  title: string;
  icon: LucideIcon;
  content: ComponentType;
}

const SECTIONS: [Section, ...Section[]] = [
  { id: "general", title: "General", icon: SlidersHorizontal, content: GeneralSettings },
  { id: "collection", title: "Collection", icon: Radio, content: CollectionSettings },
  { id: "library", title: "Lists and extensions", icon: Library, content: LibrarySettings },
  { id: "database", title: "Database", icon: Database, content: DatabaseSettings },
  { id: "shortcuts", title: "Keyboard shortcuts", icon: Keyboard, content: ShortcutSettings },
  { id: "files", title: "Files", icon: FolderOpen, content: FileSettings },
];

export default function SettingsEditor() {
  const selected = useNavigation((state) => state.settingsSection);
  const locked = useSystem((state) => (state.settings?.problem ?? null) !== null);
  const scroller = useRef<HTMLDivElement>(null);
  useScrollMemory(`settings:${selected}`, scroller);
  const section = SECTIONS.find(({ id }) => id === selected) ?? SECTIONS[0];
  const Content = section.content;

  const onKeyDown = (event: KeyboardEvent) => {
    const step = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[event.key];
    if (step === undefined) return;
    const index = SECTIONS.indexOf(section) + step;
    const next = SECTIONS[(index + SECTIONS.length) % SECTIONS.length];
    if (!next) return;
    event.preventDefault();
    useNavigation.setState({ settingsSection: next.id });
    document.getElementById(`settings-${next.id}`)?.focus();
  };

  return (
    <div className="@container h-full">
      <div className="flex h-full flex-col @2xl:flex-row">
        <div
          role="tablist"
          aria-label="Settings"
          className="flex flex-none gap-0.5 overflow-x-auto p-3 @2xl:w-52 @2xl:flex-col @2xl:py-5"
          onKeyDown={onKeyDown}
        >
          {SECTIONS.map(({ id, title, icon: Icon }) => (
            <button
              key={id}
              id={`settings-${id}`}
              type="button"
              role="tab"
              aria-selected={id === section.id}
              aria-label={title}
              tabIndex={id === section.id ? 0 : -1}
              className={`flex h-8 flex-none items-center gap-2.5 rounded-[3px] px-2.5 ${
                id === section.id ? "bg-active" : "text-secondary hover:bg-hover hover:text-primary"
              }`}
              onClick={() => useNavigation.setState({ settingsSection: id })}
            >
              <Icon size={15} />
              {title}
            </button>
          ))}
        </div>
        <div
          ref={scroller}
          role="tabpanel"
          aria-label={section.title}
          className="min-h-0 min-w-0 flex-1 overflow-y-auto px-6 pt-3 pb-6 @2xl:pt-6"
        >
          <div className="max-w-2xl space-y-6">
            {locked && (
              <p className="text-medium">
                Settings are locked until the settings file is repaired. Defaults are in use, and no
                events are deleted.
              </p>
            )}
            <Content />
          </div>
        </div>
      </div>
    </div>
  );
}
