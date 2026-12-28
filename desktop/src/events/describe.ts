import type { EntityRef } from "../ipc/bindings/EntityRef";
import type { EventKind } from "../ipc/bindings/EventKind";
import type { StoredEvent } from "../ipc/bindings/StoredEvent";

export const EVENT_KIND: Record<EventKind, string> = {
  process_created: "Process started",
  process_terminated: "Process ended",
  image_loaded: "Library loaded",
  file_changed: "File changed",
  network_connection: "Connection",
  dns_query: "Name lookup",
  registry_changed: "Registry changed",
  service_changed: "Service changed",
  log_record: "Log record",
};

export function fieldsOf(event: StoredEvent): [name: string, value: string][] {
  const { normalized } = event;
  if (typeof normalized !== "object" || normalized === null) return [];
  return Object.entries(normalized).map(([name, value]) => [
    name,
    typeof value === "string" ? value : JSON.stringify(value),
  ]);
}

function field(event: StoredEvent, name: string): string | undefined {
  return fieldsOf(event).find(([candidate]) => candidate === name)?.[1];
}

/** The process an event is about, if it can be told apart from others with its PID. */
export function eventProcess(event: StoredEvent): EntityRef | undefined {
  const created = event.process?.created_filetime;
  if (!event.process || !created) return undefined;
  const id = `${event.process.pid}:${created}`;
  return {
    kind: "process",
    id,
    label: field(event, "process.name") ?? `process ${event.process.pid}`,
  };
}

const NAMED: [field: string, kind: EntityRef["kind"]][] = [
  ["process.path", "file"],
  ["file.path", "file"],
  ["registry.key", "registry_key"],
  ["service.name", "service"],
  ["network.remote_address", "address"],
  ["dns.name", "domain"],
  ["process.user", "user"],
  ["user.name", "user"],
];

/** What an event names, with identities as the backend forms them. */
export function eventEntities(event: StoredEvent): EntityRef[] {
  const found: EntityRef[] = [];
  const process = eventProcess(event);
  if (process) found.push(process);
  const parentPid = field(event, "process.parent_pid");
  const parentTime = field(event, "process.parent_filetime");
  if (parentPid && parentTime) {
    const label = field(event, "process.parent_name") ?? `process ${parentPid}`;
    found.push({ kind: "process", id: `${parentPid}:${parentTime}`, label });
  }
  for (const [name, kind] of NAMED) {
    const label = field(event, name);
    if (label && !found.some((e) => e.kind === kind && e.id === label.toLowerCase())) {
      found.push({ kind, id: label.toLowerCase(), label });
    }
  }
  return found;
}
