import { ExternalLink, Zap } from "lucide-react";
import { useCallback } from "react";

import { type Column, DataTable } from "../components/DataTable";
import type { ProcessRecord } from "../ipc/bindings/ProcessRecord";
import { request } from "../ipc/client";
import { evidenceEntry } from "../menus/evidence";
import { useEditors } from "../stores/editors";
import { openEvents } from "../stores/navigation";
import { formatStarted } from "../utils/format";
import { useRequest } from "../utils/useRequest";

const COLUMNS: Column<ProcessRecord>[] = [
  {
    title: "Name",
    width: "minmax(13rem, 1fr)",
    main: true,
    cell: (r) => r.name,
    sort: (r) => r.name.toLowerCase(),
  },
  {
    title: "ID",
    width: "3.5rem",
    numeric: true,
    data: true,
    cell: (r) => r.key.pid,
    sort: (r) => r.key.pid,
  },
  {
    title: "Started",
    width: "5.5rem",
    data: true,
    cell: (r) => formatStarted(r.started_at),
    sort: (r) => r.started_at,
  },
  {
    title: "Ended",
    width: "5.5rem",
    data: true,
    cell: (r) => (r.ended_at === null ? "Unknown" : formatStarted(r.ended_at)),
    sort: (r) => r.ended_at ?? 0,
  },
  {
    title: "Command line",
    width: "minmax(14rem, 2fr)",
    cell: (r) => r.command_line ?? r.path ?? "",
  },
];

const idOf = ({ key }: ProcessRecord) => `${key.pid}:${key.created_filetime}`;

/** Processes that ran earlier, latest first. */
export function EndedList({ filter }: { filter: string }) {
  const load = useCallback(
    () => request("process.ended", { text: filter.trim(), limit: 1_000 }),
    [filter],
  );
  const { data, error } = useRequest(load);
  const open = useEditors((state) => state.open);
  if (error) return <p className="px-4 text-critical">{error}</p>;
  return (
    <DataTable
      label="Ended processes"
      rows={data ?? []}
      id={idOf}
      columns={COLUMNS}
      onOpen={({ key, name }) => open({ type: "process", key, name })}
      menu={(record) => [
        {
          label: "Open",
          icon: ExternalLink,
          run: () => open({ type: "process", key: record.key, name: record.name }),
        },
        {
          label: "View related events",
          icon: Zap,
          run: () => openEvents({ kind: "process", id: idOf(record), label: record.name }),
        },
        "separator",
        evidenceEntry({ kind: "process", key: record.key }, record.name),
      ]}
    />
  );
}
