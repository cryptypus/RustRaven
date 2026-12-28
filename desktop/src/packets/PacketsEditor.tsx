import { Copy, Filter, Play, Square, Trash2, X } from "lucide-react";
import { useCallback, useEffect, useState } from "react";

import { type Column, DataTable, FilterField, Pick, Toolbar } from "../components/DataTable";
import { HexView } from "../components/HexView";
import type { MenuEntry } from "../components/Menu";
import { SplitView } from "../components/SplitView";
import type { PacketDetail } from "../ipc/bindings/PacketDetail";
import type { PacketField } from "../ipc/bindings/PacketField";
import type { PacketRow } from "../ipc/bindings/PacketRow";
import { request, toBackendError } from "../ipc/client";
import { copy } from "../menus/copy";
import { confirmDone, run } from "../stores/notifications";
import { useOverlay } from "../stores/overlay";
import { createPolled } from "../stores/polled";
import { promptRestart } from "../stores/restart";
import { useSystem } from "../stores/system";
import { chooseFolder } from "../utils/choosePath";
import { formatBytes, formatCount, formatTimestamp } from "../utils/format";
import { useRequest } from "../utils/useRequest";

const LIVE_MS = 500;
/** Rows kept in the list. A filter finds the others. */
const KEPT = 200_000;
const SIZES = [
  ["50", "50 MB"],
  ["200", "200 MB"],
  ["1000", "1 GB"],
  ["4096", "4 GB"],
] as const;

const status = createPolled(() => request("packet.status"), 1_000);
const captures = createPolled(() => request("packet.sessions"), 3_000);

const time = (micros: number) => {
  const date = new Date(micros / 1_000);
  const clock = date.toLocaleTimeString("en-GB", { hour12: false });
  return `${clock}.${String(Math.floor(micros % 1e6))
    .padStart(6, "0")
    .slice(0, 4)}`;
};

const COLUMNS: Column<PacketRow>[] = [
  { title: "No.", width: "4.5rem", numeric: true, data: true, cell: (p) => p.index + 1 },
  { title: "Time", width: "7rem", data: true, cell: (p) => time(p.time) },
  { title: "", width: "1.5rem", cell: (p) => (p.outgoing ? "Out" : "In") },
  { title: "Source", width: "minmax(8rem, 1fr)", data: true, cell: (p) => p.source },
  { title: "Destination", width: "minmax(8rem, 1fr)", data: true, cell: (p) => p.destination },
  { title: "Protocol", width: "4.5rem", cell: (p) => p.protocol },
  { title: "Length", width: "3.5rem", numeric: true, cell: (p) => p.length },
  { title: "Content", width: "minmax(9rem, 2fr)", main: true, cell: (p) => p.info },
  { title: "Program", width: "minmax(6rem, 11rem)", cell: (p) => p.process ?? "" },
];

const NONE: PacketRow[] = [];

/** The packets of a capture that fit the filter. New ones are added at the end. */
function usePackets(session: number | undefined, filter: string, live: boolean) {
  const key = `${session}:${filter}`;
  const [shown, setShown] = useState({ key, packets: NONE });
  const [failure, setFailure] = useState<{ key: string; error: string }>();
  useEffect(() => {
    if (session === undefined) return;
    let current = true;
    let after = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const poll = async () => {
      let again: number | undefined = live ? LIVE_MS : undefined;
      try {
        const page = await request("packet.list", { session, filter, after });
        if (!current) return;
        const begins = after === 0;
        after = page.next;
        if (begins || page.packets.length > 0) {
          setShown((before) => ({
            key,
            packets: begins ? page.packets : [...before.packets, ...page.packets].slice(-KEPT),
          }));
        }
        if (page.next < page.total) again = 0;
        setFailure(undefined);
      } catch (cause) {
        if (current) setFailure({ key, error: toBackendError(cause).message });
      }
      if (current && again !== undefined) timer = setTimeout(() => void poll(), again);
    };
    // Waits for the end of typing.
    timer = setTimeout(() => void poll(), 120);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [session, filter, key, live]);
  // What belongs to an earlier choice is not shown while the new one loads.
  return {
    packets: shown.key === key ? shown.packets : NONE,
    error: failure?.key === key ? failure.error : undefined,
  };
}

export default function PacketsEditor() {
  const { data } = status.use();
  const { data: sessions } = captures.use();
  const [chosen, setChosen] = useState("");
  const [filter, setFilter] = useState("");
  const [selected, setSelected] = useState<number>();

  const running = data?.running ?? undefined;
  const active = running?.session;
  const session = chosen === "" ? (active ?? sessions?.[0]?.session) : Number(chosen);
  const live = active !== undefined && session === active;
  const { packets, error } = usePackets(session, filter, live);

  const stop = () =>
    run(async () => {
      await request("packet.stop");
      await Promise.all([status.refresh(), captures.refresh()]);
    });
  const save = () =>
    run(async () => {
      const folder = session !== undefined && (await chooseFolder("Export the packets to"));
      if (!folder) return;
      const path = await request("packet.export", { session, filter, folder });
      confirmDone(`Written to ${path}`);
    });
  const remove = () =>
    useOverlay.getState().show({
      kind: "confirm",
      title: "Delete this capture?",
      message: "Its file is deleted. Exported files are not.",
      action: "Delete",
      confirm: async () => {
        if (session === undefined) return;
        await request("packet.delete", { session });
        setChosen("");
        setSelected(undefined);
        await captures.refresh();
      },
    });

  const menu = (packet: PacketRow): MenuEntry[] => {
    const entries: MenuEntry[] = [];
    const only = (label: string, next: string) =>
      entries.push({ label, icon: Filter, run: () => setFilter(next) });
    if (packet.flow !== null) only("Show only this connection", `connection:${packet.flow}`);
    if (packet.process) only("Show only this program", `process:"${packet.process}"`);
    only(`Show only ${packet.protocol}`, `protocol:${packet.protocol}`);
    entries.push(
      "separator",
      { label: "Copy source", icon: Copy, run: () => copy(packet.source, "source") },
      { label: "Copy destination", icon: Copy, run: () => copy(packet.destination, "destination") },
    );
    return entries;
  };

  if (!data) return null;
  return (
    <div className="flex h-full flex-col">
      {running ? (
        <div className="flex flex-none flex-wrap items-center gap-3 px-4 pt-3">
          <span className="size-2 rounded-full bg-accent" />
          <span className="tabular-nums">
            Capturing: {formatCount(running.packets ?? 0)} packets,{" "}
            {formatBytes(running.size_bytes)}
          </span>
          {running.missed > 0 && (
            <span className="text-medium">{formatCount(running.missed)} missed</span>
          )}
          <button type="button" className="button inline-flex items-center gap-1.5" onClick={stop}>
            <Square size={13} /> Stop
          </button>
        </div>
      ) : (
        <Start
          onStart={() => {
            setChosen("");
            setSelected(undefined);
          }}
        />
      )}
      {!running && data.ended && <p className="px-4 pt-1 text-medium">{data.ended}</p>}
      <Toolbar>
        <FilterField
          label="Filter packets"
          placeholder="protocol: ip: port: process: -words"
          value={filter}
          onChange={setFilter}
        />
        <Pick
          label="Capture"
          value={chosen}
          options={[
            ["", running ? "Now" : "Latest capture"],
            ...(sessions ?? []).map(
              ({ session: id, started_at, size_bytes }) =>
                [String(id), `${formatTimestamp(started_at)}, ${formatBytes(size_bytes)}`] as const,
            ),
          ]}
          onChange={(value) => {
            setChosen(value);
            setSelected(undefined);
          }}
        />
        <output className="text-secondary">
          {packets.length === 1 ? "1 packet" : `${formatCount(packets.length)} packets`}
        </output>
        <div className="ml-auto flex gap-2">
          <button type="button" className="button" disabled={packets.length === 0} onClick={save}>
            Export
          </button>
          {!live && session !== undefined && (
            <button
              type="button"
              aria-label="Delete capture"
              className="icon-button size-7"
              onClick={remove}
            >
              <Trash2 size={15} />
            </button>
          )}
        </div>
      </Toolbar>
      {error && <p className="px-4 pb-2 text-critical">{error}</p>}
      <SplitView
        name="packets"
        first={
          <DataTable
            label="Packets"
            rows={packets}
            id={({ index }) => String(index)}
            columns={COLUMNS}
            onOpen={({ index }) => setSelected(index)}
            onSelect={({ index }) => setSelected(index)}
            menu={menu}
            follow={live}
          />
        }
        second={
          selected !== undefined &&
          session !== undefined && (
            <Details
              key={`${session}:${selected}`}
              session={session}
              index={selected}
              onFilter={setFilter}
              onClose={() => setSelected(undefined)}
            />
          )
        }
      />
    </div>
  );
}

function Start({ onStart }: { onStart: () => void }) {
  const elevated = useSystem((state) => state.status?.elevated);
  const load = useCallback(() => request("packet.sources"), []);
  const { data: sources, error } = useRequest(load);
  const [source, setSource] = useState("");
  const [size, setSize] = useState<(typeof SIZES)[number][0]>("200");
  const [starting, setStarting] = useState(false);
  const start = () => {
    setStarting(true);
    run(async () => {
      try {
        await request("packet.start", {
          source: source === "" ? null : Number(source),
          megabytes: Number(size),
        });
        onStart();
        await status.refresh();
      } finally {
        setStarting(false);
      }
    });
  };
  return (
    <div className="flex-none space-y-2 px-4 pt-3">
      {sources && (
        <div className="flex flex-wrap items-center gap-3">
          <Pick
            label="Network interface"
            value={source}
            options={[
              ["", "All network interfaces"],
              ...sources.map(({ id, name }) => [String(id), name] as const),
            ]}
            onChange={setSource}
          />
          <Pick label="Stop at" value={size} options={SIZES} onChange={setSize} />
          <button
            type="button"
            className="button button-primary inline-flex items-center gap-1.5"
            disabled={starting}
            onClick={start}
          >
            <Play size={13} /> Start capture
          </button>
        </div>
      )}
      {error && (
        <div className="flex flex-wrap items-center gap-3">
          <span>
            {elevated === false ? "Capturing packets needs administrator rights." : error}
          </span>
          {elevated === false && (
            <button type="button" className="button" onClick={promptRestart}>
              Restart as administrator
            </button>
          )}
        </div>
      )}
      <p className="max-w-3xl text-secondary">
        Copies the packets of all programs on an interface. Nothing is held back, changed or
        decrypted. Traffic within this computer does not pass an interface and is not seen.
      </p>
    </div>
  );
}

interface DetailsProps {
  session: number;
  index: number;
  onFilter: (filter: string) => void;
  onClose: () => void;
}

function Details({ session, index, onFilter, onClose }: DetailsProps) {
  const load = useCallback(() => request("packet.get", { session, id: index }), [session, index]);
  const { data, error } = useRequest(load);
  const [marked, setMarked] = useState<{ start: number; length: number }>();
  return (
    <section aria-label="Packet details" className="@container flex h-full flex-col">
      <header className="flex flex-none items-center gap-3 px-4 pt-2 pb-1">
        <h2 className="min-w-0 flex-1 truncate">
          Packet {index + 1}
          {data && <span className="text-secondary"> on {data.interface}</span>}
        </h2>
        <button type="button" aria-label="Close details" className="icon-button" onClick={onClose}>
          <X size={15} />
        </button>
      </header>
      {error && <p className="px-4 text-critical">{error}</p>}
      {data && (
        <div className="min-h-0 flex-1 gap-6 overflow-y-auto px-4 pb-2 @3xl:flex @3xl:overflow-visible">
          <div className="min-w-0 flex-1 @3xl:overflow-y-auto">
            <Flow detail={data} onFilter={onFilter} />
            {data.layers.map((layer) => (
              <details key={`${layer.name}:${layer.start}`} open={layer === data.layers.at(-1)}>
                <summary className="py-0.5">{layer.name}</summary>
                <ul>
                  {layer.fields.map((field) => (
                    <FieldRow
                      key={`${field.name}:${field.start}:${field.value}`}
                      field={field}
                      onMark={setMarked}
                    />
                  ))}
                </ul>
              </details>
            ))}
          </div>
          <div className="mt-3 flex-none overflow-auto @3xl:mt-0">
            <HexView bytes={data.bytes} marked={marked} />
          </div>
        </div>
      )}
    </section>
  );
}

function FieldRow(props: {
  field: PacketField;
  onMark: (range: { start: number; length: number } | undefined) => void;
}) {
  const { field, onMark } = props;
  return (
    <li>
      <button
        type="button"
        title="Shows its bytes"
        className="grid w-full grid-cols-[10rem_1fr] gap-3 rounded-[3px] pl-4 text-left leading-5 select-text hover:bg-hover focus:bg-hover"
        onMouseEnter={() => onMark(field)}
        onFocus={() => onMark(field)}
        onMouseLeave={() => onMark(undefined)}
      >
        <span className="truncate text-secondary">{field.name}</span>
        <span className="data wrap-anywhere">{field.value}</span>
      </button>
    </li>
  );
}

function Flow({
  detail: { flow },
  onFilter,
}: {
  detail: PacketDetail;
  onFilter: (f: string) => void;
}) {
  if (!flow) return null;
  const seconds = (flow.last_at - flow.started_at) / 1e6;
  return (
    <div className="pb-2">
      <p className="wrap-anywhere">
        {flow.protocol} connection of {flow.process ?? "an unknown program"} to{" "}
        <span className="data">{flow.server_name ?? flow.server}</span>{" "}
        <button
          type="button"
          className="text-accent hover:underline"
          onClick={() => onFilter(`connection:${flow.id}`)}
        >
          Show only this
        </button>
      </p>
      <p className="text-secondary tabular-nums">
        {formatCount(flow.packets)} packets in {seconds.toFixed(1)} s,{" "}
        {formatBytes(flow.client_bytes)} sent, {formatBytes(flow.server_bytes)} received.{" "}
        <span className="data">
          {flow.client} to {flow.server}
        </span>
      </p>
    </div>
  );
}
