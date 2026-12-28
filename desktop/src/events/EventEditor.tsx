import { useCallback, useState } from "react";

import { Fact, Facts, Page, Section, Title } from "../components/Details";
import { ENTITY_ICON } from "../components/Graph";
import { Menu } from "../components/Menu";
import { Severity } from "../components/Severity";
import type { EntityRef } from "../ipc/bindings/EntityRef";
import type { StoredEvent } from "../ipc/bindings/StoredEvent";
import { request } from "../ipc/client";
import { entityMenu, openEntity } from "../menus/entityMenu";
import { addToInvestigation } from "../menus/evidence";
import { eventMenu } from "../menus/eventMenu";
import { formatTimestamp } from "../utils/format";
import { useRequest } from "../utils/useRequest";
import { EVENT_KIND, eventEntities, fieldsOf } from "./describe";

export default function EventEditor({ id }: { id: number }) {
  const load = useCallback(() => request("event.get", { id }), [id]);
  const { data: event, error } = useRequest(load);
  return (
    <Page id={`event:${id}`}>
      {error && <p className="text-critical">{error}</p>}
      {event && <Details event={event} />}
    </Page>
  );
}

function Details({ event }: { event: StoredEvent }) {
  return (
    <>
      <Menu entries={() => eventMenu(event)}>
        <div className="wrap-anywhere">
          <Title detail={EVENT_KIND[event.kind]}>{event.summary}</Title>
        </div>
      </Menu>
      <button
        type="button"
        className="button"
        onClick={() => addToInvestigation({ kind: "event", id: event.id })}
      >
        Add to investigation
      </button>
      <Facts>
        <Fact name="Occurred">
          <span className="data">{formatTimestamp(event.occurred_at)}</span>
        </Fact>
        <Fact name="Severity">
          <Severity level={event.severity} />
        </Fact>
        <Fact name="Source">{event.source.provider}</Fact>
        <Fact name="Event ID">
          <span className="data">{event.source.event_id}</span>
        </Fact>
        <Fact name="Collected by">{event.source.collector}</Fact>
      </Facts>
      <Section title="About">
        <Entities entities={eventEntities(event)} />
      </Section>
      <Section title="Fields">
        <Facts>
          {fieldsOf(event).map(([name, value]) => (
            <Fact key={name} name={name}>
              <span className="data wrap-anywhere whitespace-pre-wrap">{value}</span>
            </Fact>
          ))}
        </Facts>
      </Section>
      {event.raw && <Raw text={event.raw} />}
    </>
  );
}

export function Entities({ entities }: { entities: EntityRef[] }) {
  if (entities.length === 0) return <p className="text-secondary">Nothing is named</p>;
  return entities.map((entity) => {
    const Icon = ENTITY_ICON[entity.kind];
    return (
      <Menu key={`${entity.kind}:${entity.id}`} entries={() => entityMenu(entity)}>
        <button
          type="button"
          className="flex w-full items-center gap-2 rounded-[3px] py-0.5 text-left hover:bg-hover"
          onClick={() => openEntity(entity)}
        >
          <Icon size={14} className="flex-none text-secondary" />
          <span className="truncate">{entity.label}</span>
        </button>
      </Menu>
    );
  });
}

/** The record as Windows delivered it. */
function Raw({ text }: { text: string }) {
  const [shown, setShown] = useState(false);
  return (
    <Section title="Original record">
      {shown ? (
        <pre className="data overflow-x-auto leading-5 whitespace-pre-wrap wrap-anywhere select-text">
          {indentXml(text)}
        </pre>
      ) : (
        <button type="button" className="button mt-1" onClick={() => setShown(true)}>
          Show
        </button>
      )}
    </Section>
  );
}

/** Puts each XML element on its own line. The text itself is not changed. */
function indentXml(text: string): string {
  let depth = 0;
  return text
    .replaceAll(/>\s*</g, ">\n<")
    .split("\n")
    .map((line) => {
      if (line.startsWith("</")) depth = Math.max(0, depth - 1);
      const indented = "  ".repeat(depth) + line;
      const opens = /^<[^/?!]/.test(line) && !line.includes("</") && !line.endsWith("/>");
      if (opens) depth += 1;
      return indented;
    })
    .join("\n");
}
