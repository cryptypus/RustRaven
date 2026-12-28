import type { Exchange } from "../ipc/bindings/Exchange";
import type { HttpTiming } from "../ipc/bindings/HttpTiming";
import { formatBytes, formatCount } from "../utils/format";
import { isError, typeOf, useHttp } from "./store";

const TOP = 10;
/** Rows of the timeline. Older requests are left out. */
const ROWS = 300;

const received = ({ response }: Exchange) => response?.body_bytes ?? 0;
const sum = (values: number[]) => values.reduce((total, value) => total + value, 0);

function groups(exchanges: Exchange[], key: (exchange: Exchange) => string) {
  const found = new Map<string, { name: string; count: number; bytes: number }>();
  for (const exchange of exchanges) {
    const name = key(exchange);
    const group = found.get(name) ?? { name, count: 0, bytes: 0 };
    group.count += 1;
    group.bytes += received(exchange);
    found.set(name, group);
  }
  return [...found.values()]
    .toSorted((a, b) => b.bytes - a.bytes || b.count - a.count)
    .slice(0, TOP);
}

/** Sums over everything in the list. */
export function Statistics({ exchanges, selected }: { exchanges: Exchange[]; selected: boolean }) {
  const finished = exchanges.flatMap(({ timing: { total } }) => (total === null ? [] : [total]));
  const waits = exchanges.flatMap(({ timing: { wait } }) => (wait === null ? [] : [wait]));
  const starts = exchanges.map(({ started_at }) => started_at);
  const span = starts.length > 0 ? (Math.max(...starts) - Math.min(...starts)) / 1e6 : 0;
  const average = (values: number[]) =>
    values.length > 0 ? `${Math.round(sum(values) / values.length / 1_000)} ms` : "none";
  const facts: [string, string][] = [
    [selected ? "Selected requests" : "Requests", formatCount(exchanges.length)],
    ["Failed or refused", formatCount(exchanges.filter(isError).length)],
    ["Sent in bodies", formatBytes(sum(exchanges.map((e) => e.request.body_bytes)))],
    ["Received in bodies", formatBytes(sum(exchanges.map(received)))],
    ["Period", `${span.toFixed(1)} s`],
    ["Average time", average(finished)],
    ["Average wait for the server", average(waits)],
    ["Slowest", finished.length > 0 ? `${Math.round(Math.max(...finished) / 1_000)} ms` : "none"],
  ];
  return (
    <div className="h-full space-y-5 overflow-y-auto p-4">
      <dl className="grid max-w-md grid-cols-[1fr_auto] gap-x-6 gap-y-1 tabular-nums">
        {facts.map(([name, value]) => (
          <div key={name} className="contents">
            <dt className="text-secondary">{name}</dt>
            <dd className="text-right">{value}</dd>
          </div>
        ))}
      </dl>
      <Ranking title="Hosts" rows={groups(exchanges, ({ host }) => host)} />
      <Ranking title="Types" rows={groups(exchanges, (e) => typeOf(e) || "Unknown")} />
      <Ranking title="Programs" rows={groups(exchanges, (e) => e.process ?? "Unknown")} />
    </div>
  );
}

function Ranking({ title, rows }: { title: string; rows: ReturnType<typeof groups> }) {
  const largest = Math.max(1, ...rows.map(({ bytes }) => bytes));
  return (
    <section>
      <h3 className="mb-1 font-semibold">{title}</h3>
      {rows.map(({ name, count, bytes }) => (
        <div
          key={name}
          className="grid grid-cols-[minmax(0,1fr)_minmax(3rem,30%)_4rem_5rem] items-center gap-3 leading-6 tabular-nums"
        >
          <span className="truncate" title={name}>
            {name}
          </span>
          <span className="h-1.5 bg-active">
            <span
              className="block h-full bg-accent"
              style={{ width: `${(bytes / largest) * 100}%` }}
            />
          </span>
          <span className="text-right text-secondary">{formatCount(count)}</span>
          <span className="text-right">{formatBytes(bytes)}</span>
        </div>
      ))}
    </section>
  );
}

const PHASES: [keyof HttpTiming, string, string][] = [
  ["connect", "Connecting", "bg-high"],
  ["tls", "Encryption", "bg-medium"],
  ["wait", "Waiting", "bg-low"],
  ["receive", "Receiving", "bg-accent"],
];

/** When each request ran, and what took its time. */
export function Timeline({ exchanges }: { exchanges: Exchange[] }) {
  const selected = useHttp((state) => state.selected);
  const rows = exchanges.slice(-ROWS);
  const start = Math.min(...rows.map(({ started_at }) => started_at));
  const end = Math.max(...rows.map((e) => e.started_at + (e.timing.total ?? 0)));
  const span = Math.max(1, end - start);
  if (rows.length === 0) return <p className="p-4 text-secondary">There are no requests.</p>;
  return (
    <div className="flex h-full flex-col">
      <div className="flex flex-none flex-wrap gap-4 px-4 py-2 text-secondary">
        {PHASES.map(([id, name, color]) => (
          <span key={id} className="flex items-center gap-1.5">
            <span className={`size-2.5 ${color}`} /> {name}
          </span>
        ))}
        <span className="ml-auto tabular-nums">{(span / 1e6).toFixed(2)} s</span>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto px-2 pb-2">
        {rows.map((exchange) => {
          const total = exchange.timing.total ?? 0;
          return (
            <button
              key={exchange.id}
              type="button"
              title={`${exchange.method} ${exchange.url}\n${Math.round(total / 1_000)} ms`}
              className={`grid w-full grid-cols-[minmax(6rem,38%)_1fr] items-center gap-3 rounded-[3px] px-2 text-left leading-6 hover:bg-hover ${
                exchange.id === selected ? "bg-active" : ""
              }`}
              onClick={() => useHttp.setState({ selected: exchange.id })}
              onDoubleClick={() => useHttp.setState({ tab: "inspectors" })}
            >
              <span className={`truncate ${isError(exchange) ? "text-critical" : ""}`}>
                {exchange.host}
                <span className="text-secondary">{exchange.tunnel ? "" : exchange.path}</span>
              </span>
              <span className="relative block h-3">
                <span
                  className="absolute inset-y-0 flex min-w-0.5 bg-active"
                  style={{
                    left: `${((exchange.started_at - start) / span) * 100}%`,
                    width: `${(total / span) * 100}%`,
                  }}
                >
                  {PHASES.map(([id, , color]) => {
                    const micros = exchange.timing[id];
                    return (
                      micros !== null &&
                      total > 0 && (
                        <span
                          key={id}
                          className={color}
                          style={{ width: `${Math.min(100, (micros / total) * 100)}%` }}
                        />
                      )
                    );
                  })}
                </span>
              </span>
            </button>
          );
        })}
      </div>
    </div>
  );
}
