import "./usage.css";

import { Pause, Play } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { Pick } from "../components/DataTable";
import { Hint } from "../components/Hint";
import { EVENT_KIND } from "../events/describe";
import type { EventActivity } from "../ipc/bindings/EventActivity";
import type { EventKind } from "../ipc/bindings/EventKind";
import type { HardwareReport } from "../ipc/bindings/HardwareReport";
import type { ProcessInfo } from "../ipc/bindings/ProcessInfo";
import { request } from "../ipc/client";
import { useEditors } from "../stores/editors";
import { useHardware } from "../stores/hardware";
import { useProcesses } from "../stores/processes";
import { useProcessView } from "../stores/processView";
import { formatBytes, formatCount, formatRate } from "../utils/format";
import { useScrollMemory } from "../utils/scrollMemory";
import { useRequest } from "../utils/useRequest";
import { Donut, largest, type Part } from "./Donut";
import { HeatMap, type HeatRow } from "./HeatMap";
import { byProgram, type ProgramSample, useHistory } from "./history";
import { LineChart } from "./LineChart";

const RANGES = [
  ["5", "Last 5 minutes"],
  ["15", "Last 15 minutes"],
  ["60", "Last hour"],
] as const;
const DAYS = [
  ["7", "Last 7 days"],
  ["30", "Last 30 days"],
] as const;
const COLUMNS = 60;
const PROGRAMS = 10;
const DAY_MS = 86_400_000;

const percent = (value: number) => `${value.toFixed(value < 10 ? 1 : 0)}%`;
const clock = new Intl.DateTimeFormat("en-CA", { timeStyle: "medium", hourCycle: "h23" });
const day = new Intl.DateTimeFormat("en", { weekday: "short", day: "numeric", month: "short" });

/** The value while running, and the last one while paused. */
function useFrozen<T>(value: T, paused: boolean): T {
  const [kept, setKept] = useState(value);
  if (!paused && kept !== value) setKept(value);
  return paused ? kept : value;
}

export default function UsageEditor() {
  const [paused, setPaused] = useState(false);
  const [range, setRange] = useState<(typeof RANGES)[number][0]>("5");
  const { data: hardware } = useHardware();
  const { data: processes } = useProcesses();
  const history = useFrozen(useHistory(), paused);
  const report = useFrozen(hardware, paused);
  const running = useFrozen(processes, paused);
  const scroller = useRef<HTMLDivElement>(null);
  useScrollMemory("usage", scroller);

  const milliseconds = Number(range) * 60_000;
  const end = history.samples.at(-1)?.time ?? 0;
  const samples = history.samples.filter(({ time }) => time >= end - milliseconds);
  const times = samples.map(({ time }) => time);
  const line = { times, range: milliseconds };
  const one = (name: string, values: (number | null)[]) => [
    { name, color: "var(--accent)", values },
  ];

  return (
    <div ref={scroller} className="usage h-full overflow-y-auto px-6 py-5">
      <header className="mb-5 flex flex-wrap items-center gap-3">
        <h1 className="text-lg leading-7 font-semibold">Usage</h1>
        <Pick label="Time shown" value={range} options={RANGES} onChange={setRange} />
        <Hint text={paused ? "Continue" : "Hold the page still"}>
          <button
            type="button"
            aria-label={paused ? "Continue" : "Pause"}
            aria-pressed={paused}
            className="icon-button size-7"
            onClick={() => setPaused(!paused)}
          >
            {paused ? <Play size={16} /> : <Pause size={16} />}
          </button>
        </Hint>
      </header>
      <div className="max-w-6xl space-y-9">
        {report && running && <Shares report={report} processes={running} />}
        <div className="grid grid-cols-[repeat(auto-fit,minmax(min(22rem,100%),1fr))] gap-x-10 gap-y-6">
          <LineChart
            {...line}
            title="Processor"
            max={100}
            format={percent}
            series={one(
              "Processor",
              samples.map(({ cpu }) => cpu),
            )}
          />
          <LineChart
            {...line}
            title="Memory"
            max={100}
            format={percent}
            series={one(
              "Memory",
              samples.map(({ memory }) => memory),
            )}
          />
          <LineChart
            {...line}
            title="Graphics"
            max={100}
            format={percent}
            series={one(
              "Graphics",
              samples.map(({ gpu }) => gpu),
            )}
          />
          <LineChart
            {...line}
            title="Network"
            format={formatRate}
            series={[
              {
                name: "Received",
                color: "var(--series-0)",
                values: samples.map(({ received }) => received),
              },
              { name: "Sent", color: "var(--series-1)", values: samples.map(({ sent }) => sent) },
            ]}
          />
        </div>
        <ProgramHeat programs={history.programs} range={milliseconds} />
        <EventHeat />
      </div>
    </div>
  );
}

function showProgram(name: string) {
  useProcessView.setState({ filter: name, mode: "list" });
  useEditors.getState().open({ type: "processes" });
}

function Shares({ report, processes }: { report: HardwareReport; processes: ProcessInfo[] }) {
  const cpu = byProgram(processes, ({ cpu_percent }) => cpu_percent ?? 0);
  cpu.delete("System Idle Process");
  const cpuUsed = Math.min(
    100,
    [...cpu.values()].reduce((sum, value) => sum + value, 0),
  );
  const memory = report.memory.state === "ready" ? report.memory.value : undefined;
  const used = memory ? memory.total_bytes - memory.available_bytes : 0;
  return (
    <div className="grid grid-cols-[repeat(auto-fit,minmax(min(22rem,100%),1fr))] gap-x-10 gap-y-7">
      <Donut
        title="Processor by program"
        parts={[...largest(cpu), { name: "Idle", value: 100 - cpuUsed, rest: "free" }]}
        format={percent}
        center={{ value: percent(cpuUsed), label: "in use" }}
        onChoose={showProgram}
      />
      {memory && (
        <Donut
          title="Memory by program"
          parts={memoryParts(processes, used, memory.available_bytes)}
          format={formatBytes}
          center={{ value: formatBytes(used), label: `of ${formatBytes(memory.total_bytes)}` }}
          onChoose={showProgram}
        />
      )}
      <div className="col-span-full grid grid-cols-[repeat(auto-fit,minmax(min(16rem,100%),1fr))] gap-x-10 gap-y-7">
        {report.volumes
          .filter(({ total_bytes }) => total_bytes > 0)
          .map(({ mount, label, total_bytes: total, free_bytes: free }) => (
            <Donut
              key={mount}
              title={`Drive ${mount.replace("\\", "")}${label ? ` ${label}` : ""}`}
              parts={[
                { name: "Used", value: total - free },
                { name: "Free", value: free, rest: "free" },
              ]}
              format={formatBytes}
              compact
              center={{ value: percent((100 * (total - free)) / total), label: "full" }}
            />
          ))}
      </div>
    </div>
  );
}

/** Memory that no program has for itself belongs to Windows or is shared. */
export function memoryParts(processes: ProcessInfo[], used: number, free: number): Part[] {
  const totals = byProgram(processes, ({ memory_bytes }) => memory_bytes);
  const parts = largest(totals, "Other programs");
  const sum = parts.reduce((all, { value }) => all + value, 0);
  if (used > sum) parts.push({ name: "Shared and Windows", value: used - sum, rest: "used" });
  parts.push({ name: "Available", value: free, rest: "free" });
  return parts;
}

/** Average use of each program in each column. */
export function programRows(programs: ProgramSample[], range: number): HeatRow[] {
  const end = programs.at(-1)?.time;
  if (end === undefined) return [];
  const step = range / COLUMNS;
  const columns = Array.from({ length: COLUMNS }, (_, i): ProgramSample[] =>
    programs.filter(({ time }) => {
      const from = end - range + i * step;
      return time > from && time <= from + step;
    }),
  );
  const totals = new Map<string, number>();
  for (const { cpu } of columns.flat()) {
    for (const [name, value] of cpu) totals.set(name, (totals.get(name) ?? 0) + value);
  }
  return [...totals]
    .filter(([, total]) => total > 0)
    .toSorted((a, b) => b[1] - a[1])
    .slice(0, PROGRAMS)
    .map(([name]) => ({
      name,
      cells: columns.map((column, i) => ({
        label: clock.format(end - range + i * step),
        value:
          column.length === 0
            ? null
            : column.reduce((sum, { cpu }) => sum + (cpu.get(name) ?? 0), 0) / column.length,
      })),
    }));
}

function ProgramHeat({ programs, range }: { programs: ProgramSample[]; range: number }) {
  const rows = useMemo(() => programRows(programs, range), [programs, range]);
  const max = Math.max(1, ...rows.flatMap(({ cells }) => cells.map(({ value }) => value ?? 0)));
  return (
    <section aria-label="Busiest programs">
      <h2 className="font-semibold">Busiest programs over time</h2>
      <HeatMap
        title="Processor use by program and time"
        rows={rows}
        axis={[`${range / 60_000} min ago`, "Now"]}
        max={max}
        format={percent}
        hint={`Stronger colour means more processor use, up to ${percent(max)}. Measured while this page is open`}
      />
    </section>
  );
}

/** Events by local day and hour. */
export function eventRows(
  activity: EventActivity[],
  kind: string,
  days: number,
  now: number,
): HeatRow[] {
  const counts = new Map<string, number>();
  for (const { from, kind: of, events } of activity) {
    if (kind !== "" && of !== kind) continue;
    const at = new Date(from / 1_000);
    const key = `${at.toDateString()} ${at.getHours()}`;
    counts.set(key, (counts.get(key) ?? 0) + events);
  }
  return Array.from({ length: days }, (_, i) => {
    const date = new Date(now);
    date.setDate(date.getDate() - i);
    return {
      name: day.format(date),
      cells: Array.from({ length: 24 }, (__, hour) => ({
        label: `${String(hour).padStart(2, "0")}:00`,
        value:
          i === 0 && hour > new Date(now).getHours()
            ? null
            : (counts.get(`${date.toDateString()} ${hour}`) ?? 0),
      })),
    };
  });
}

function EventHeat() {
  const [days, setDays] = useState<(typeof DAYS)[number][0]>("7");
  const [kind, setKind] = useState("");
  const load = useCallback(async () => {
    const now = Date.now();
    const start = new Date(now - (Number(days) - 1) * DAY_MS).setHours(0, 0, 0, 0);
    return { now, activity: await request("event.activity", { since: start * 1_000 }) };
  }, [days]);
  const { data, error, reload } = useRequest(load);
  useEffect(() => {
    const timer = setInterval(() => document.hidden || reload(), 60_000);
    return () => clearInterval(timer);
  }, [reload]);
  if (error) return <p className="text-critical">{error}</p>;
  if (!data) return null;

  const { activity, now } = data;
  const rows = eventRows(activity, kind, Number(days), now);
  const totals = new Map<string, number>();
  for (const { kind: of, events } of activity) {
    totals.set(
      EVENT_KIND[of as EventKind],
      (totals.get(EVENT_KIND[of as EventKind]) ?? 0) + events,
    );
  }
  const total = [...totals.values()].reduce((sum, value) => sum + value, 0);
  const max = Math.max(0, ...rows.flatMap(({ cells }) => cells.map(({ value }) => value ?? 0)));
  return (
    <section aria-label="Recorded events">
      <header className="mb-1 flex flex-wrap items-center gap-3">
        <h2 className="font-semibold">Recorded events</h2>
        <Pick label="Days shown" value={days} options={DAYS} onChange={setDays} />
        <Pick
          label="Kind of event"
          value={kind}
          options={[["", "All kinds"], ...Object.entries(EVENT_KIND)]}
          onChange={setKind}
        />
      </header>
      <div className="grid gap-x-10 gap-y-6 xl:grid-cols-[1fr_22rem]">
        <HeatMap
          title="Events by day and hour"
          rows={rows}
          axis={["00:00", "06:00", "12:00", "18:00", "24:00"]}
          max={max}
          format={(value) => (value === 1 ? "1 event" : `${formatCount(value)} events`)}
          hint={`Stronger colour means more events, up to ${formatCount(max)} in an hour`}
        />
        {total > 0 && (
          <Donut
            title="By kind"
            parts={largest(totals)}
            format={formatCount}
            center={{ value: formatCount(total), label: "events" }}
          />
        )}
      </div>
    </section>
  );
}
