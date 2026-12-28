import {
  AppWindow,
  Columns2,
  Copy,
  CornerLeftUp,
  FileText,
  FolderOpen,
  ListTree,
  Network,
  RefreshCw,
  Zap,
} from "lucide-react";

import type { MenuEntry } from "../components/Menu";
import type { ProcessInfo } from "../ipc/bindings/ProcessInfo";
import { openBeside, openEvents, openFile, openProcess, processInput } from "../stores/navigation";
import { confirmDone, notify } from "../stores/notifications";
import { childrenOf, parentOf, refreshProcesses, useProcessStore } from "../stores/processes";
import { evidenceEntry } from "./evidence";
import { copy } from "./copy";
import { revealFile } from "./fileMenu";

async function refresh() {
  await refreshProcesses();
  const { error } = useProcessStore.getState();
  if (error) notify(error.message);
  else confirmDone("Refreshed");
}

/** Actions for one process. Those that do not apply to it are left out. */
export function processMenu(process: ProcessInfo): MenuEntry[] {
  const running = useProcessStore.getState().data;
  const parent = parentOf(process, running);
  const { path, key, name } = process;

  const entries: MenuEntry[] = [
    { label: "View properties", icon: AppWindow, run: () => openProcess(process) },
    { label: "Open to the side", icon: Columns2, run: () => openBeside(processInput(process)) },
    "separator",
  ];
  if (parent) {
    entries.push({ label: "View parent", icon: CornerLeftUp, run: () => openProcess(parent) });
  }
  if (childrenOf(process, running ?? []).length > 0) {
    entries.push({
      label: "View children",
      icon: ListTree,
      run: () => openProcess(process, "children"),
    });
  }
  entries.push(
    {
      label: "View related events",
      icon: Zap,
      run: () =>
        openEvents({ kind: "process", id: `${key.pid}:${key.created_filetime}`, label: name }),
    },
    evidenceEntry({ kind: "process", key }, name),
    {
      label: "View network connections",
      icon: Network,
      run: () => openProcess(process, "connections"),
    },
    "separator",
  );
  if (path.state === "known") {
    entries.push(
      { label: "View file properties", icon: FileText, run: () => openFile(path.path) },
      { label: "Open file location", icon: FolderOpen, run: () => revealFile(path.path) },
      "separator",
    );
  }
  entries.push(
    { label: "Copy name", icon: Copy, run: () => copy(name, "name") },
    { label: "Copy process ID", icon: Copy, run: () => copy(String(key.pid), "process ID") },
  );
  if (path.state === "known") {
    entries.push({ label: "Copy path", icon: Copy, run: () => copy(path.path, "path") });
  }
  entries.push("separator", { label: "Refresh", icon: RefreshCw, run: () => void refresh() });
  return entries;
}
