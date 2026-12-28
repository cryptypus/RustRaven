import { create } from "zustand";

import type { HardwareReport } from "../ipc/bindings/HardwareReport";
import type { ProcessInfo } from "../ipc/bindings/ProcessInfo";
import type { Reading } from "../ipc/bindings/Reading";
import { useHardwareStore } from "../stores/hardware";
import { useProcessStore } from "../stores/processes";

const HOUR_MS = 3_600_000;

export interface Sample {
  time: number;
  cpu: number | null;
  memory: number | null;
  gpu: number | null;
  received: number;
  sent: number;
}

/** Processor use by program at one moment, in percent of the computer. */
export interface ProgramSample {
  time: number;
  cpu: Map<string, number>;
}

/** Readings of the last hour. Nothing is stored, so it begins when RustRaven starts. */
export const useHistory = create<{ samples: Sample[]; programs: ProgramSample[] }>()(() => ({
  samples: [],
  programs: [],
}));

const ready = <T>(reading: Reading<T>) => (reading.state === "ready" ? reading.value : undefined);

const recent = <T extends { time: number }>(items: T[], item: T) => [
  ...items.filter(({ time }) => time > item.time - HOUR_MS),
  item,
];

export function sampleOf(report: HardwareReport, time: number): Sample {
  const memory = ready(report.memory);
  const uses = (ready(report.gpus) ?? []).flatMap(({ usage_percent: use }) => use ?? []);
  const adapters = (ready(report.adapters) ?? []).filter(({ kind }) => kind !== "virtual");
  return {
    time,
    cpu: ready(report.cpu)?.usage_percent ?? null,
    memory: memory ? 100 * (1 - memory.available_bytes / memory.total_bytes) : null,
    gpu: uses.length > 0 ? Math.max(...uses) : null,
    received: adapters.reduce((sum, a) => sum + (a.received_bytes_per_second ?? 0), 0),
    sent: adapters.reduce((sum, a) => sum + (a.sent_bytes_per_second ?? 0), 0),
  };
}

/** Adds up what all processes of the same program use. */
export function byProgram(
  processes: ProcessInfo[],
  value: (process: ProcessInfo) => number,
): Map<string, number> {
  const totals = new Map<string, number>();
  for (const process of processes) {
    totals.set(process.name, (totals.get(process.name) ?? 0) + value(process));
  }
  return totals;
}

useHardwareStore.subscribe(({ data }, { data: before }) => {
  if (!data || data === before) return;
  const sample = sampleOf(data, Date.now());
  useHistory.setState(({ samples }) => ({ samples: recent(samples, sample) }));
});

useProcessStore.subscribe(({ data }, { data: before }) => {
  if (!data || data === before) return;
  const cpu = byProgram(data, ({ cpu_percent }) => cpu_percent ?? 0);
  // The process that stands for idle time is not a program.
  cpu.delete("System Idle Process");
  useHistory.setState(({ programs }) => ({
    programs: recent(programs, { time: Date.now(), cpu }),
  }));
});
