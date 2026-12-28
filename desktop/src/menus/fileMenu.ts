import { Columns2, Copy, FileText, FolderOpen, Hash, Zap } from "lucide-react";

import type { MenuEntry } from "../components/Menu";
import { request } from "../ipc/client";
import { openBeside, openEvents, openFile } from "../stores/navigation";
import { confirmDone, run } from "../stores/notifications";
import { copy } from "./copy";
import { evidenceEntry } from "./evidence";

export function revealFile(path: string) {
  run(async () => {
    await request("file.reveal", { path });
    confirmDone("Opened file location");
  });
}

/** Reads the whole file, so this can take a while for large ones. */
function copyHash(path: string) {
  run(async () => {
    const hash = await request("file.hash", { path });
    await navigator.clipboard.writeText(hash);
    confirmDone("Copied SHA-256");
  });
}

interface FileMenuOptions {
  folder?: boolean;
  /** Set on the file's own page, where opening it would do nothing. */
  open?: boolean;
}

export function fileMenu(
  path: string,
  { folder = false, open = false }: FileMenuOptions = {},
): MenuEntry[] {
  const opening: MenuEntry[] = open
    ? []
    : [
        { label: "View properties", icon: FileText, run: () => openFile(path) },
        {
          label: "Open to the side",
          icon: Columns2,
          run: () => openBeside({ type: "file", path }),
        },
      ];
  return [
    ...opening,
    { label: "Open file location", icon: FolderOpen, run: () => revealFile(path) },
    {
      label: "View related events",
      icon: Zap,
      run: () => openEvents({ kind: "file", id: path.toLowerCase(), label: path }),
    },
    evidenceEntry({ kind: "file", path }, fileName(path)),
    "separator",
    { label: "Copy name", icon: Copy, run: () => copy(fileName(path), "name") },
    { label: "Copy full path", icon: Copy, run: () => copy(path, "path") },
    ...(folder
      ? []
      : [{ label: "Copy SHA-256", icon: Hash, run: () => copyHash(path) } satisfies MenuEntry]),
  ];
}

export function fileName(path: string): string {
  return path.split("\\").findLast((part) => part !== "") ?? path;
}
