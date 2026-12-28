import { useMemo, useState } from "react";

import { type Column, DataTable, FilterField, Toolbar } from "../components/DataTable";
import type { FoundConnection } from "../ipc/bindings/FoundConnection";
import { request } from "../ipc/client";
import { connectionMenu, endpointText } from "../menus/connectionMenu";
import { evidenceEntry } from "../menus/evidence";
import { CONNECTION_STATE } from "../processes/Connections";
import { openProcess } from "../stores/navigation";
import { createPolled } from "../stores/polled";

const connections = createPolled(() => request("network.list"), 2_000);

const stateText = ({ connection: { state, protocol } }: FoundConnection) =>
  state ? CONNECTION_STATE[state] : protocol.toUpperCase();
const remoteText = ({ connection: { remote } }: FoundConnection) =>
  remote ? endpointText(remote) : "";

const COLUMNS: Column<FoundConnection>[] = [
  {
    title: "Process",
    width: "minmax(11rem, 1fr)",
    main: true,
    cell: (f) => f.process?.name ?? "No longer in use",
    sort: (f) => f.process?.name.toLowerCase() ?? "~",
  },
  {
    title: "Remote address",
    width: "minmax(13rem, 1.4fr)",
    data: true,
    cell: remoteText,
    sort: remoteText,
  },
  { title: "State", width: "7rem", cell: stateText, sort: stateText },
  {
    title: "Local address",
    width: "minmax(12rem, 1.2fr)",
    data: true,
    cell: (f) => endpointText(f.connection.local),
    sort: (f) => f.connection.local.port,
  },
];

const idOf = ({ connection: { pid, protocol, local, remote } }: FoundConnection) =>
  `${protocol} ${pid} ${endpointText(local)} ${remote ? endpointText(remote) : ""}`;

export default function NetworkEditor() {
  const { data, error } = connections.use();
  const [filter, setFilter] = useState("");
  const rows = useMemo(() => {
    const text = filter.trim().toLowerCase();
    // Connections to somewhere are more telling than ports that only listen.
    return (data ?? [])
      .filter((found) =>
        `${found.process?.name} ${idOf(found)} ${stateText(found)}`.toLowerCase().includes(text),
      )
      .toSorted(
        (a, b) => Number(b.connection.remote !== null) - Number(a.connection.remote !== null),
      );
  }, [data, filter]);
  return (
    <div className="flex h-full flex-col">
      <Toolbar>
        <FilterField
          label="Filter connections"
          placeholder="Filter by process, address or port"
          value={filter}
          onChange={setFilter}
        />
        <output className="text-secondary">{rows.length} connections</output>
        {error && <span className="text-critical">{error.message}</span>}
      </Toolbar>
      <DataTable
        label="Network connections"
        rows={rows}
        id={idOf}
        columns={COLUMNS}
        onOpen={({ process }) => process && openProcess(process, "connections")}
        menu={({ connection, process }) => [
          ...connectionMenu(connection, process),
          "separator",
          evidenceEntry({ kind: "connection", connection }),
        ]}
      />
    </div>
  );
}
