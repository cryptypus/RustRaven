import { create } from "zustand";

import type { EntityRef } from "../ipc/bindings/EntityRef";
import type { ProcessInfo } from "../ipc/bindings/ProcessInfo";
import { splitGroup } from "../layout/editors";
import type { EditorInput } from "../layout/editors";
import { useEditors } from "./editors";
import { useShell } from "./shell";

export type SettingsSection =
  "general" | "collection" | "library" | "database" | "shortcuts" | "files";
export type ProcessSection = "children" | "connections";

interface NavigationState {
  settingsSection: SettingsSection;
  /** A part of a process page to scroll to once it is shown. */
  processSection: ProcessSection | undefined;
  search: string;
  /** What the Events page is narrowed down to. */
  events: { entity: EntityRef | undefined; words: string };
}

/** Where to go inside a page that is already open or about to open. */
export const useNavigation = create<NavigationState>()(() => ({
  settingsSection: "general",
  processSection: undefined,
  search: "",
  events: { entity: undefined, words: "" },
}));

export function openSettings(settingsSection?: SettingsSection) {
  if (settingsSection) useNavigation.setState({ settingsSection });
  useEditors.getState().open({ type: "settings" });
}

export function processInput({ key, name }: ProcessInfo): EditorInput {
  return { type: "process", key, name };
}

export function openProcess(process: ProcessInfo, processSection?: ProcessSection) {
  useNavigation.setState({ processSection });
  useEditors.getState().open(processInput(process));
}

/** Shows the events that name an entity, or all of them. */
export function openEvents(entity?: EntityRef) {
  useNavigation.setState({ events: { entity, words: "" } });
  useEditors.getState().open({ type: "events" });
}

export function openRule(id: string | undefined) {
  useEditors.getState().open({ type: "rule", id: id ?? null });
}

export function openInvestigation(id: number, name: string) {
  useEditors.getState().open({ type: "investigation", id, name });
}

export function openFile(path: string) {
  useEditors.getState().open({ type: "file", path });
}

export function openBeside(input: EditorInput) {
  useEditors.getState().update((layout) => splitGroup(layout, layout.activeGroup, "right", input));
}

export function searchFor(search: string) {
  useNavigation.setState({ search });
  useShell.getState().showView("search");
}
