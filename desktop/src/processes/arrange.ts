import type { ProcessInfo } from "../ipc/bindings/ProcessInfo";
import { keyId } from "../stores/processes";

export type SortColumn = "name" | "pid" | "cpu" | "memory" | "started" | "path";

export interface ProcessRow {
  id: string;
  process: ProcessInfo;
  /** Always 0 in the list. */
  depth: number;
  /** `undefined` when nothing is below it. */
  expanded?: boolean;
  /** Shown only because a process below it matches the filter. */
  context?: boolean;
}

export interface Arrangement {
  mode: "list" | "tree" | "ended";
  filter: string;
  sort: { column: SortColumn; descending: boolean };
  collapsed: ReadonlySet<string>;
}

export function pathText({ path }: ProcessInfo): string {
  if (path.state === "known") return path.path;
  return path.state === "access_denied" ? "Access denied" : "";
}

const SORT_VALUE: Record<SortColumn, (process: ProcessInfo) => string | number> = {
  name: ({ name }) => name.toLowerCase(),
  pid: ({ key }) => key.pid,
  cpu: ({ cpu_percent }) => cpu_percent ?? 0,
  memory: ({ memory_bytes }) => memory_bytes,
  started: ({ created_at }) => created_at ?? 0,
  path: (process) => pathText(process).toLowerCase(),
};

export function matches(process: ProcessInfo, filter: string): boolean {
  const text = filter.trim().toLowerCase();
  return (
    process.name.toLowerCase().includes(text) ||
    pathText(process).toLowerCase().includes(text) ||
    String(process.key.pid) === text
  );
}

/**
 * Rows of the Processes page. The tree sorts processes among those with the same parent,
 * and puts those whose parent has ended at the top level. A filtered tree keeps the
 * parents of what matches and ignores what was collapsed.
 */
export function arrange(processes: ProcessInfo[], arrangement: Arrangement): ProcessRow[] {
  const { mode, filter, sort, collapsed } = arrangement;
  const value = SORT_VALUE[sort.column];
  const direction = sort.descending ? -1 : 1;
  const sorted = processes.toSorted((a, b) => {
    const [x, y] = [value(a), value(b)];
    return x === y ? a.key.pid - b.key.pid : (x < y ? -1 : 1) * direction;
  });
  const filtering = filter.trim() !== "";
  if (mode !== "tree") {
    return sorted
      .filter((process) => !filtering || matches(process, filter))
      .map((process) => ({ id: keyId(process.key), process, depth: 0 }));
  }

  const children = new Map<string, ProcessInfo[]>();
  for (const process of sorted) {
    const parent = process.parent.state === "running" ? keyId(process.parent.key) : "";
    const siblings = children.get(parent);
    if (siblings) siblings.push(process);
    else children.set(parent, [process]);
  }

  /** Rows for a process and what is below it, or none if the filter hides them all. */
  const branch = (process: ProcessInfo, depth: number): ProcessRow[] => {
    const id = keyId(process.key);
    const below = children.get(id) ?? [];
    const expanded = filtering || !collapsed.has(id);
    const rows = expanded ? below.flatMap((child) => branch(child, depth + 1)) : [];
    const matching = !filtering || matches(process, filter);
    if (!matching && rows.length === 0) return [];
    const row: ProcessRow = { id, process, depth };
    if (filtering ? rows.length > 0 : below.length > 0) row.expanded = expanded;
    if (!matching) row.context = true;
    return [row, ...rows];
  };
  return (children.get("") ?? []).flatMap((process) => branch(process, 0));
}

/** Running ancestors, oldest first, and the PID of an ended one where the chain stops. */
export function ancestry(process: ProcessInfo, processes: ProcessInfo[]) {
  const byId = new Map(processes.map((candidate) => [keyId(candidate.key), candidate]));
  const ancestors: ProcessInfo[] = [];
  let { parent } = process;
  while (parent.state === "running") {
    const found = byId.get(keyId(parent.key));
    if (!found || ancestors.includes(found)) break;
    ancestors.unshift(found);
    parent = found.parent;
  }
  return { ancestors, endedPid: parent.state === "ended" ? parent.pid : undefined };
}
