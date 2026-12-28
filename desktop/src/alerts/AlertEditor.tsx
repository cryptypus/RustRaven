import { useCallback } from "react";

import { Pick } from "../components/DataTable";
import { Fact, Facts, Page, Section, Title } from "../components/Details";
import { Graph } from "../components/Graph";
import { Menu } from "../components/Menu";
import { Severity } from "../components/Severity";
import { Entities } from "../events/EventEditor";
import type { AlertDetail } from "../ipc/bindings/AlertDetail";
import type { AlertStatus } from "../ipc/bindings/AlertStatus";
import type { Finding } from "../ipc/bindings/Finding";
import { request } from "../ipc/client";
import { addToInvestigation } from "../menus/evidence";
import { alertMenu, eventMenu, setAlertStatus } from "../menus/eventMenu";
import { useAlertStore, whatHappened } from "../stores/alerts";
import { useEditors } from "../stores/editors";
import { openRule } from "../stores/navigation";
import { formatTimestamp } from "../utils/format";
import { useRequest } from "../utils/useRequest";
import { STATUS_NAME } from "./AlertsEditor";

const STATUSES = Object.entries(STATUS_NAME) as [AlertStatus, string][];

export default function AlertEditor({ id }: { id: number }) {
  const load = useCallback(() => request("alert.get", { id }), [id]);
  const { data, error } = useRequest(load);
  return (
    <Page id={`alert:${id}`}>
      {error && <p className="text-critical">{error}</p>}
      {data && <Details detail={data} />}
    </Page>
  );
}

function Details({ detail: { alert, events } }: { detail: AlertDetail }) {
  // The backend stores exactly what the detection engine returned.
  const finding = alert.finding as Finding;
  const status = useAlertStore(
    ({ data }) => data?.find((other) => other.id === alert.id)?.status ?? alert.status,
  );
  const open = useEditors((state) => state.open);
  return (
    <>
      <Menu entries={() => alertMenu({ ...alert, status })}>
        <div className="wrap-anywhere">
          <Title detail={whatHappened(alert)}>{alert.rule_name}</Title>
        </div>
      </Menu>
      <div className="flex flex-wrap gap-2">
        <Pick
          label="Status"
          value={status}
          options={STATUSES}
          onChange={(next) => setAlertStatus(alert.id, next)}
        />
        <button
          type="button"
          className="button"
          onClick={() => addToInvestigation({ kind: "alert", id: alert.id }, alert.rule_name)}
        >
          Add to investigation
        </button>
        {alert.rule_id !== "indicator" && (
          <button type="button" className="button" onClick={() => openRule(alert.rule_id)}>
            View rule
          </button>
        )}
      </div>
      <Facts>
        <Fact name="Severity">
          <Severity level={alert.severity} />. {finding.severity_reason}
        </Fact>
        <Fact name="Confidence">{alert.confidence} of 100</Fact>
        <Fact name="Occurred">
          <span className="data">{formatTimestamp(alert.occurred_at)}</span>
        </Fact>
        <Fact name="Harmless causes">{finding.false_positives}</Fact>
      </Facts>

      <Section title="Why this was raised">
        <table className="text-left">
          <tbody>
            {finding.matched.map((match) => (
              <tr key={`${match.event_id}:${match.field}:${match.expected}`} className="align-top">
                <td className="data py-1 pr-8 text-secondary">{match.field}</td>
                <td className="py-1 pr-8 whitespace-nowrap text-secondary">
                  {match.operator.replaceAll("_", " ")}
                </td>
                <td className="data py-1 wrap-anywhere select-text">{match.actual}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </Section>

      <Section title={events.length === 1 ? "1 event" : `${events.length} events`}>
        {events.map((event) => (
          <Menu key={event.id} entries={() => eventMenu(event)}>
            <button
              type="button"
              className="flex w-full items-baseline gap-4 rounded-[3px] py-0.5 text-left hover:bg-hover"
              onClick={() => open({ type: "event", id: event.id })}
            >
              <span className="data flex-none text-secondary">
                {formatTimestamp(event.occurred_at)}
              </span>
              <span className="truncate">{event.summary}</span>
            </button>
          </Menu>
        ))}
      </Section>
      <Section title="About">
        <Entities entities={finding.entities} />
      </Section>
      <Section title="Relationships">
        <EntityGraph id={alert.id} name={alert.rule_name} />
      </Section>
    </>
  );
}

function EntityGraph({ id, name }: { id: number; name: string }) {
  const load = useCallback(
    () =>
      request("graph.around", { entity: { kind: "alert", id: String(id), label: name }, depth: 2 }),
    [id, name],
  );
  const { data, error } = useRequest(load);
  if (error) return <p className="text-critical">{error}</p>;
  return data ? <Graph graph={data} /> : null;
}
