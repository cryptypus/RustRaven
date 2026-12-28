import { Pause, Play, X } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";

import { type Column, DataTable, FilterField, Pick, Toolbar } from "../components/DataTable";
import { Hint } from "../components/Hint";
import { Severity, SEVERITY_NAME } from "../components/Severity";
import type { EntityRef } from "../ipc/bindings/EntityRef";
import type { EventCursor } from "../ipc/bindings/EventCursor";
import type { EventFilter } from "../ipc/bindings/EventFilter";
import type { EventKind } from "../ipc/bindings/EventKind";
import type { Severity as Level } from "../ipc/bindings/Severity";
import type { StoredEvent } from "../ipc/bindings/StoredEvent";
import { request, toBackendError } from "../ipc/client";
import { eventMenu } from "../menus/eventMenu";
import { useEditors } from "../stores/editors";
import { useNavigation } from "../stores/navigation";
import { formatStarted } from "../utils/format";
import { EVENT_KIND } from "./describe";

const PAGE = 200;
/** Rows kept in memory. Older ones are read again when they are scrolled to. */
const KEPT = 5_000;
const LIVE_MS = 1_500;

const COLUMNS: Column<StoredEvent>[] = [
  { title: "Time", width: "6rem", data: true, cell: (e) => formatStarted(e.occurred_at) },
  { title: "Kind", width: "8rem", cell: (e) => EVENT_KIND[e.kind] },
  { title: "Summary", width: "minmax(16rem, 1fr)", main: true, cell: (e) => e.summary },
  { title: "Severity", width: "4.5rem", cell: (e) => <Severity level={e.severity} /> },
  { title: "Source", width: "minmax(8rem, 14rem)", cell: (e) => e.source.provider },
  { title: "ID", width: "3.5rem", numeric: true, data: true, cell: (e) => e.source.event_id },
];

const KINDS = [
  ["", "All kinds"],
  ...(Object.entries(EVENT_KIND) as [EventKind, string][]),
] as const;
const LEVELS = [
  ["", "Any severity"],
  ...(["low", "medium", "high"] as const).map((l) => [l, `${SEVERITY_NAME[l]} and above`] as const),
] as const;

export default function EventsEditor() {
  const { entity, words } = useNavigation((state) => state.events);
  const [text, setText] = useState(words);
  const [kind, setKind] = useState<EventKind | "">("");
  const [level, setLevel] = useState<Level | "">("");
  const [live, setLive] = useState(true);
  const filter = useMemo<EventFilter>(
    () => ({
      kinds: kind ? [kind] : [],
      min_severity: level || null,
      pid: null,
      from: null,
      to: null,
      collector: null,
      event_id: null,
      text: text.trim() || null,
      entity: entity ? { kind: entity.kind, id: entity.id } : null,
    }),
    [text, kind, level, entity],
  );
  const { events, more, error } = useEvents(filter, live);
  const open = useEditors((state) => state.open);

  return (
    <div className="flex h-full flex-col">
      <Toolbar>
        <FilterField
          label="Search events"
          placeholder="Words to find"
          value={text}
          onChange={setText}
        />
        <Pick label="Kind" value={kind} options={KINDS} onChange={setKind} />
        <Pick label="Severity" value={level} options={LEVELS} onChange={setLevel} />
        {entity && <EntityChoice entity={entity} />}
        <Hint text={live ? "Pause the display. Recording continues" : "Show new events"}>
          <button
            type="button"
            aria-label={live ? "Pause" : "Resume"}
            aria-pressed={live}
            className={`icon-button ml-auto size-7 ${live ? "text-accent" : ""}`}
            onClick={() => setLive(!live)}
          >
            {live ? <Pause size={16} /> : <Play size={16} />}
          </button>
        </Hint>
      </Toolbar>
      {error && <p className="px-4 pb-2 text-critical">{error}</p>}
      {events?.length === 0 && (
        <p className="px-4 text-secondary">
          Nothing matches. What is recorded can be chosen in Settings under Collection.
        </p>
      )}
      <DataTable
        label="Events"
        rows={events ?? []}
        id={(event) => String(event.id)}
        columns={COLUMNS}
        onOpen={(event) => open({ type: "event", id: event.id })}
        menu={eventMenu}
        onEnd={more}
        growsAtTop
      />
    </div>
  );
}

function EntityChoice({ entity }: { entity: EntityRef }) {
  return (
    <span className="flex min-w-0 items-center gap-1">
      <span className="truncate text-accent">{entity.label}</span>
      <button
        type="button"
        aria-label="Show events of everything"
        className="icon-button size-5"
        onClick={() =>
          useNavigation.setState(({ events }) => ({ events: { ...events, entity: undefined } }))
        }
      >
        <X size={13} />
      </button>
    </span>
  );
}

/** Newest events first. Older pages are added on demand, new events while `live`. */
function useEvents(filter: EventFilter, live: boolean) {
  const [events, setEvents] = useState<StoredEvent[]>();
  const [error, setError] = useState<string>();
  const next = useRef<EventCursor | null>(null);
  const loading = useRef(false);
  const running = useRef(live);
  useEffect(() => {
    running.current = live;
  }, [live]);

  useEffect(() => {
    let current = true;
    let timer: ReturnType<typeof setTimeout> | undefined;
    let first = true;
    const poll = async () => {
      try {
        if (first || (running.current && !document.hidden)) {
          const page = await request("event.query", { filter, after: null, limit: PAGE });
          if (!current) return;
          const replace = first;
          first = false;
          if (replace) next.current = page.next;
          setEvents((shown) => {
            if (replace || !shown) return page.events;
            const known = new Set(shown.slice(0, PAGE * 2).map((event) => event.id));
            const added = page.events.filter((event) => !known.has(event.id));
            if (added.length === 0) return shown;
            // So many arrived that some between are missing: start from the newest again.
            if (added.length === PAGE) {
              next.current = page.next;
              return page.events;
            }
            return [...added, ...shown]
              .toSorted((a, b) => b.occurred_at - a.occurred_at || b.id - a.id)
              .slice(0, KEPT);
          });
        }
        setError(undefined);
      } catch (cause) {
        if (current) setError(toBackendError(cause).message);
      }
      if (current) timer = setTimeout(() => void poll(), LIVE_MS);
    };
    // Waits for the end of typing.
    timer = setTimeout(() => void poll(), 120);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [filter]);

  const more = useCallback(async () => {
    const after = next.current;
    if (!after || loading.current) return;
    loading.current = true;
    try {
      const page = await request("event.query", { filter, after, limit: PAGE });
      next.current = page.next;
      setEvents((shown) => {
        const known = new Set(shown?.map((event) => event.id));
        return [...(shown ?? []), ...page.events.filter((event) => !known.has(event.id))];
      });
    } catch (cause) {
      setError(toBackendError(cause).message);
    } finally {
      loading.current = false;
    }
  }, [filter]);

  return { events, more: useCallback(() => void more(), [more]), error };
}
