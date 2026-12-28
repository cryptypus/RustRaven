import { AppWindow, Copy, FileText, RefreshCw, Zap } from "lucide-react";
import { useCallback, useMemo, useState } from "react";

import { type Column, DataTable, FilterField, Pick, Toolbar } from "../components/DataTable";
import type { MenuEntry } from "../components/Menu";
import type { ServiceInfo } from "../ipc/bindings/ServiceInfo";
import type { ServiceState } from "../ipc/bindings/ServiceState";
import type { StartType } from "../ipc/bindings/StartType";
import { request } from "../ipc/client";
import { copy } from "../menus/copy";
import { openEvents, openFile, openProcess } from "../stores/navigation";
import { notify } from "../stores/notifications";
import { refreshProcesses, useProcessStore } from "../stores/processes";
import { useRequest } from "../utils/useRequest";

const STATE: Record<ServiceState, string> = {
  running: "Running",
  stopped: "Stopped",
  paused: "Paused",
  changing: "Changing",
};
const START: Record<StartType, string> = {
  boot: "Boot",
  system: "System",
  automatic: "Automatic",
  automatic_delayed: "Automatic, delayed",
  manual: "Manual",
  disabled: "Disabled",
};

/** A value, or why there is none. */
function known<T>(
  detail: { state: "known"; value: T } | { state: "access_denied" } | { state: "unknown" },
  text: (value: T) => string,
): string {
  if (detail.state === "known") return text(detail.value);
  return detail.state === "access_denied" ? "Access denied" : "Unknown";
}

const nameOf = (s: ServiceInfo) => s.display_name || s.name;
const startText = (s: ServiceInfo) => known(s.start, (start) => START[start]);
const commandText = (s: ServiceInfo) => known(s.command, (command) => command ?? "");

const COLUMNS: Column<ServiceInfo>[] = [
  {
    title: "Name",
    width: "minmax(14rem, 1.3fr)",
    main: true,
    cell: (s) => s.display_name || s.name,
    sort: (s) => nameOf(s).toLowerCase(),
  },
  { title: "State", width: "5rem", cell: (s) => STATE[s.state], sort: (s) => s.state },
  { title: "Start", width: "8.5rem", cell: startText, sort: startText },
  {
    title: "Account",
    width: "9rem",
    cell: (s) => known(s.account, (a) => a ?? ""),
    sort: (s) => known(s.account, (a) => a ?? ""),
  },
  {
    title: "Command",
    width: "minmax(14rem, 2fr)",
    data: true,
    cell: commandText,
    sort: commandText,
  },
];

const KINDS = [
  ["service", "Services"],
  ["driver", "Drivers"],
] as const;

/** The program in a service's command, without its arguments. */
function programOf(command: string): string | undefined {
  const quoted = /^"([^"]+)"/.exec(command)?.[1];
  const path = quoted ?? /^[A-Z]:\\.*?\.(?:exe|sys)/i.exec(command)?.[0];
  return path && /^[A-Z]:\\/i.test(path) ? path : undefined;
}

async function showProcess(pid: number) {
  await refreshProcesses();
  const process = useProcessStore.getState().data?.find(({ key }) => key.pid === pid);
  if (process) openProcess(process);
  else notify("The process of this service has ended");
}

export default function ServicesEditor() {
  const load = useCallback(() => request("service.list"), []);
  const { data, error, reload } = useRequest(load);
  const [filter, setFilter] = useState("");
  const [kind, setKind] = useState<"service" | "driver">("service");
  const rows = useMemo(() => {
    const text = filter.trim().toLowerCase();
    return (data ?? [])
      .filter(
        (s) =>
          s.kind === kind &&
          `${s.name} ${s.display_name} ${commandText(s)}`.toLowerCase().includes(text),
      )
      .toSorted((a, b) => nameOf(a).localeCompare(nameOf(b)));
  }, [data, filter, kind]);

  const menu = (service: ServiceInfo): MenuEntry[] => {
    const program = programOf(commandText(service));
    const { pid, name } = service;
    const entries: MenuEntry[] = [];
    if (pid !== null) {
      entries.push({ label: "Open process", icon: AppWindow, run: () => void showProcess(pid) });
    }
    if (program) {
      entries.push({ label: "View file properties", icon: FileText, run: () => openFile(program) });
    }
    entries.push(
      {
        label: "View related events",
        icon: Zap,
        run: () => openEvents({ kind: "service", id: name.toLowerCase(), label: name }),
      },
      "separator",
      { label: "Copy name", icon: Copy, run: () => copy(name, "name") },
      { label: "Copy command", icon: Copy, run: () => copy(commandText(service), "command") },
      "separator",
      { label: "Refresh", icon: RefreshCw, run: reload },
    );
    return entries;
  };

  return (
    <div className="flex h-full flex-col">
      <Toolbar>
        <FilterField
          label="Filter services"
          placeholder="Filter by name or command"
          value={filter}
          onChange={setFilter}
        />
        <Pick label="Kind" value={kind} options={KINDS} onChange={setKind} />
        <output className="text-secondary">{data ? rows.length : "Reading services…"}</output>
        {error && <span className="text-critical">{error}</span>}
      </Toolbar>
      <DataTable
        label="Services"
        rows={rows}
        id={(service) => service.name}
        columns={COLUMNS}
        onOpen={({ pid, command }) => {
          const program = command.state === "known" && command.value && programOf(command.value);
          if (pid !== null) void showProcess(pid);
          else if (program) openFile(program);
        }}
        menu={menu}
      />
    </div>
  );
}
