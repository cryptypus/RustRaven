import { useCallback, useState } from "react";

import { type Column, DataTable, Pick, Toolbar } from "../components/DataTable";
import { Severity, SEVERITY_RANK } from "../components/Severity";
import type { Alert } from "../ipc/bindings/Alert";
import type { AlertStatus } from "../ipc/bindings/AlertStatus";
import { request } from "../ipc/client";
import { alertMenu } from "../menus/eventMenu";
import { useAlerts, whatHappened } from "../stores/alerts";
import { useEditors } from "../stores/editors";
import { formatStarted } from "../utils/format";
import { useRequest } from "../utils/useRequest";

export const STATUS_NAME: Record<AlertStatus, string> = {
  new: "New",
  investigating: "Investigating",
  false_positive: "False alarm",
  closed: "Closed",
};

const COLUMNS: Column<Alert>[] = [
  {
    title: "Severity",
    width: "4.5rem",
    cell: (a) => <Severity level={a.severity} />,
    sort: (a) => -SEVERITY_RANK[a.severity],
  },
  {
    title: "Alert",
    width: "minmax(13rem, 1fr)",
    main: true,
    cell: (a) => a.rule_name,
    sort: (a) => a.rule_name,
  },
  { title: "What happened", width: "minmax(14rem, 1.6fr)", cell: whatHappened },
  { title: "Status", width: "6.5rem", cell: (a) => STATUS_NAME[a.status], sort: (a) => a.status },
  {
    title: "Time",
    width: "6rem",
    data: true,
    cell: (a) => formatStarted(a.occurred_at),
    sort: (a) => a.occurred_at,
  },
];

const VIEWS = [
  ["open", "Open"],
  ["all", "All"],
  ["related", "Belonging together"],
] as const;
type View = (typeof VIEWS)[number][0];

export default function AlertsEditor() {
  const { data: alerts, error } = useAlerts();
  const [view, setView] = useState<View>("open");
  const open = useEditors((state) => state.open);
  if (!alerts) return error ? <p className="p-7 text-critical">{error.message}</p> : null;
  const isOpen = ({ status }: Alert) => status === "new" || status === "investigating";
  const rows = view === "all" ? alerts : alerts.filter(isOpen);
  return (
    <div className="flex h-full flex-col">
      <Toolbar>
        <Pick label="Alerts shown" value={view} options={VIEWS} onChange={setView} />
        <output className="text-secondary">
          {rows.length === 1 ? "1 alert" : `${rows.length} alerts`}
        </output>
      </Toolbar>
      {rows.length === 0 && (
        <p className="px-4 text-secondary">
          No {view === "all" ? "" : "open "}alerts. A rule raises one when recorded events match it.
        </p>
      )}
      {view === "related" ? (
        <Incidents />
      ) : (
        <DataTable
          label="Alerts"
          rows={rows}
          id={(alert) => String(alert.id)}
          columns={COLUMNS}
          onOpen={({ id, rule_name }) => open({ type: "alert", id, name: rule_name })}
          menu={alertMenu}
        />
      )}
    </div>
  );
}

/** Alerts that RustRaven believes to be about the same activity, and why. */
function Incidents() {
  const load = useCallback(() => request("alert.incidents"), []);
  const { data: incidents, error } = useRequest(load);
  const open = useEditors((state) => state.open);
  return (
    <div className="min-h-0 flex-1 space-y-6 overflow-y-auto px-4 py-2">
      {error && <p className="text-critical">{error}</p>}
      {incidents?.length === 0 && <p className="text-secondary">No open alerts belong together</p>}
      {incidents?.map((incident) => (
        <section key={incident.alerts.map((alert) => alert.id).join()}>
          <h2 className="mb-1">{incident.reason}</h2>
          {incident.alerts.map((alert) => (
            <button
              key={alert.id}
              type="button"
              className="flex w-full items-baseline gap-4 rounded-[3px] px-1 py-0.5 text-left hover:bg-hover"
              onClick={() => open({ type: "alert", id: alert.id, name: alert.rule_name })}
            >
              <span className="w-16 flex-none">
                <Severity level={alert.severity} />
              </span>
              <span className="truncate">{alert.rule_name}</span>
              <span className="data ml-auto flex-none text-secondary">
                {formatStarted(alert.occurred_at)}
              </span>
            </button>
          ))}
        </section>
      ))}
    </div>
  );
}
