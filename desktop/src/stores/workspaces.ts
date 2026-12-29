import { create } from "zustand";

import { request } from "../ipc/client";
import { defaultWorkspace, parseWorkspace, workspaceOf } from "../layout/workspace";
import { confirmDeletion } from "./deletion";
import { useEditors } from "./editors";
import { notify, run } from "./notifications";
import { useShell } from "./shell";

const SAVE_DELAY_MS = 250;

interface WorkspaceState {
  names: string[];
  /** `undefined` until the first workspace is loaded. */
  current: string | undefined;
}

export const useWorkspaces = create<WorkspaceState>()(() => ({ names: [], current: undefined }));

let saveTimer: ReturnType<typeof setTimeout> | undefined;

function currentLayout() {
  return workspaceOf(useEditors.getState().layout, useShell.getState().layout);
}

/** Saves the layout of the current workspace now if a change is waiting. */
export async function flushWorkspace() {
  if (saveTimer === undefined) return;
  clearTimeout(saveTimer);
  saveTimer = undefined;
  const name = useWorkspaces.getState().current;
  if (name !== undefined) await request("workspace.save", { name, layout: currentLayout() });
}

function scheduleSave() {
  clearTimeout(saveTimer);
  saveTimer = setTimeout(() => run(flushWorkspace), SAVE_DELAY_MS);
}

function show(layout: ReturnType<typeof defaultWorkspace>) {
  useEditors.getState().load(layout.editors);
  useShell.getState().load(layout.shell);
}

/** Opens a workspace, or the one used last when no name is given. */
export async function openWorkspace(name: string | null) {
  await flushWorkspace();
  const workspace = await request("workspace.open", { name });
  const saved = workspace.layout === null ? defaultWorkspace() : parseWorkspace(workspace.layout);
  if (!saved) notify(`The layout of “${workspace.name}” could not be read, so it was reset.`);
  show(saved ?? defaultWorkspace());
  // Loading is not a change that needs saving.
  clearTimeout(saveTimer);
  saveTimer = undefined;
  const list = await request("workspace.list");
  useWorkspaces.setState({ current: workspace.name, names: list.map((item) => item.name) });
}

/** Creates a workspace with the layout currently on screen and switches to it. */
export async function createWorkspace(name: string) {
  await request("workspace.create", { name, layout: currentLayout() });
  await openWorkspace(name.trim());
}

export async function renameWorkspace(from: string, to: string) {
  await flushWorkspace();
  const list = await request("workspace.rename", { from, to });
  useWorkspaces.setState(({ current }) => ({
    names: list.map((item) => item.name),
    current: current === from ? to.trim() : current,
  }));
}

export async function deleteWorkspace(name: string) {
  const list = await request("workspace.delete", { name });
  if (useWorkspaces.getState().current === name) {
    // The deleted layout must not be saved again.
    clearTimeout(saveTimer);
    saveTimer = undefined;
    await openWorkspace(null);
  } else {
    useWorkspaces.setState({ names: list.map((item) => item.name) });
  }
}

export function resetLayout() {
  show(defaultWorkspace());
}

/** Loads the last workspace and saves later changes. Returns a function that stops it. */
export function startWorkspaces(): () => void {
  run(() => openWorkspace(null));
  const saveOnChange = (state: { layout: unknown }, previous: { layout: unknown }) => {
    if (state.layout !== previous.layout) scheduleSave();
  };
  const stops = [useEditors.subscribe(saveOnChange), useShell.subscribe(saveOnChange)];
  return () => stops.forEach((stop) => stop());
}

/** One workspace always stays: the current one, if all are chosen. */
export function deleteWorkspaces(chosen: string[]) {
  const { names, current } = useWorkspaces.getState();
  const all = chosen.length === names.length;
  const items = all ? chosen.filter((name) => name !== current) : chosen;
  confirmDeletion({
    // Deleting the current one opens another, which should not be deleted right after.
    items: items.toSorted((a, b) => Number(a === current) - Number(b === current)),
    names: ["workspace", "workspaces"],
    message: all
      ? `The layouts are removed. “${current}” stays, because one is always needed. Collected data is not affected.`
      : "The layout is removed. Collected data is not affected.",
    nameOf: (name) => name,
    remove: deleteWorkspace,
  });
}
