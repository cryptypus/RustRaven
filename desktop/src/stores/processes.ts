import type { ProcessInfo } from "../ipc/bindings/ProcessInfo";
import type { ProcessKey } from "../ipc/bindings/ProcessKey";
import { request } from "../ipc/client";
import { createPolled } from "./polled";

/** Running processes, oldest first. */
const polled = createPolled<ProcessInfo[]>(
  async () => (await request("process.list")).processes,
  2_000,
  (previous, next) => reuseUnchanged(previous ?? [], next),
);

export const useProcessStore = polled.store;
export const useProcesses = polled.use;
export const refreshProcesses = polled.refresh;

export function sameProcess(a: ProcessKey, b: ProcessKey): boolean {
  return a.pid === b.pid && a.created_filetime === b.created_filetime;
}

export function keyId(key: ProcessKey): string {
  return `${key.pid}:${key.created_filetime}`;
}

export function parentOf(
  process: ProcessInfo,
  processes: ProcessInfo[] | undefined,
): ProcessInfo | undefined {
  const { parent } = process;
  if (parent.state !== "running") return undefined;
  return processes?.find((candidate) => sameProcess(candidate.key, parent.key));
}

export function childrenOf(process: ProcessInfo, processes: ProcessInfo[]): ProcessInfo[] {
  return processes.filter(
    ({ parent }) => parent.state === "running" && sameProcess(parent.key, process.key),
  );
}

/** Keeps the previous object for unchanged processes, so that only changed rows render. */
export function reuseUnchanged(previous: ProcessInfo[], next: ProcessInfo[]): ProcessInfo[] {
  const known = new Map(previous.map((process) => [process.key.pid, process]));
  return next.map((process) => {
    const old = known.get(process.key.pid);
    return old && JSON.stringify(old) === JSON.stringify(process) ? old : process;
  });
}
