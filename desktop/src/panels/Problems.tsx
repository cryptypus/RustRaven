import { Copy, FileText, FolderOpen } from "lucide-react";

import { Menu, type MenuEntry } from "../components/Menu";
import { copy } from "../menus/copy";
import { revealFile } from "../menus/fileMenu";
import { openFile } from "../stores/navigation";
import { useSystem } from "../stores/system";

export function Problems() {
  const { status, error } = useSystem();
  const problems = status?.problems ?? [];
  return (
    <div className="min-h-0 flex-1 space-y-3 overflow-y-auto px-4 pb-3 select-text">
      {error && <Problem source="Status" message={error.message} />}
      {problems.map(({ source, message }) => (
        <Problem key={`${source}:${message}`} source={source} message={message} />
      ))}
      {!error && problems.length === 0 && <p className="text-secondary">No problems</p>}
    </div>
  );
}

function Problem({ source, message }: { source: string; message: string }) {
  const settingsFile = useSystem((state) => state.settings?.path);
  const entries = (): MenuEntry[] => {
    const all: MenuEntry[] = [
      { label: "Copy problem", icon: Copy, run: () => copy(`${source}\n${message}`, "problem") },
    ];
    if (source === "configuration" && settingsFile) {
      all.push(
        "separator",
        { label: "View settings file", icon: FileText, run: () => openFile(settingsFile) },
        { label: "Open file location", icon: FolderOpen, run: () => revealFile(settingsFile) },
      );
    }
    return all;
  };
  return (
    <Menu entries={entries}>
      <div>
        <p className="text-critical capitalize">{source}</p>
        <pre className="data leading-5 whitespace-pre-wrap">{message}</pre>
      </div>
    </Menu>
  );
}
