import {
  Check,
  CircleDot,
  CircleOff,
  Columns2,
  Copy,
  Eye,
  FileSearch,
  ScrollText,
  Zap,
} from "lucide-react";

import type { MenuEntry } from "../components/Menu";
import type { Alert } from "../ipc/bindings/Alert";
import type { AlertStatus } from "../ipc/bindings/AlertStatus";
import type { StoredEvent } from "../ipc/bindings/StoredEvent";
import { request } from "../ipc/client";
import { useEditors } from "../stores/editors";
import { openBeside, openEvents, openRule } from "../stores/navigation";
import { confirmDone, run } from "../stores/notifications";
import { refreshAlerts } from "../stores/alerts";
import { formatTimestamp } from "../utils/format";
import { copy } from "./copy";
import { openEntity } from "./entityMenu";
import { evidenceEntry } from "./evidence";
import { eventProcess } from "../events/describe";

export function eventMenu(event: StoredEvent): MenuEntry[] {
  const process = eventProcess(event);
  const entries: MenuEntry[] = [
    {
      label: "Open",
      icon: FileSearch,
      run: () => useEditors.getState().open({ type: "event", id: event.id }),
    },
    {
      label: "Open to the side",
      icon: Columns2,
      run: () => openBeside({ type: "event", id: event.id }),
    },
    "separator",
  ];
  if (process) {
    entries.push(
      { label: `Open ${process.label}`, icon: Eye, run: () => openEntity(process) },
      { label: "View events of this process", icon: Zap, run: () => openEvents(process) },
      "separator",
    );
  }
  entries.push(
    evidenceEntry({ kind: "event", id: event.id }),
    "separator",
    { label: "Copy summary", icon: Copy, run: () => copy(event.summary, "summary") },
    {
      label: "Copy event ID",
      icon: Copy,
      run: () => copy(String(event.source.event_id), "event ID"),
    },
    { label: "Copy time", icon: Copy, run: () => copy(formatTimestamp(event.occurred_at), "time") },
    {
      label: "Copy details",
      icon: Copy,
      run: () => copy(JSON.stringify(event, null, 2), "details"),
    },
  );
  return entries;
}

export function setAlertStatus(id: number, status: AlertStatus) {
  run(async () => {
    await request("alert.status", { id, status });
    await refreshAlerts();
    confirmDone("Status changed");
  });
}

const STATUS_ACTIONS: [AlertStatus, string, MenuIcon][] = [
  ["investigating", "Mark as investigating", Eye],
  ["false_positive", "Mark as false alarm", CircleOff],
  ["closed", "Close", Check],
  ["new", "Mark as new", CircleDot],
];
type MenuIcon = Exclude<MenuEntry, "separator">["icon"];

export function alertMenu(alert: Alert): MenuEntry[] {
  return [
    {
      label: "Open",
      icon: FileSearch,
      run: () => useEditors.getState().open({ type: "alert", id: alert.id, name: alert.rule_name }),
    },
    ...(alert.rule_id === "indicator"
      ? []
      : [{ label: "View rule", icon: ScrollText, run: () => openRule(alert.rule_id) }]),
    "separator",
    evidenceEntry({ kind: "alert", id: alert.id }, alert.rule_name),
    "separator",
    ...STATUS_ACTIONS.filter(([status]) => status !== alert.status).map(
      ([status, label, icon]): MenuEntry => ({
        label,
        icon,
        run: () => setAlertStatus(alert.id, status),
      }),
    ),
    "separator",
    { label: "Copy summary", icon: Copy, run: () => copy(alert.summary, "summary") },
  ];
}
