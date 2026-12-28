import { Network } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";

import { EDITOR_ICON } from "../components/icons";
import { Tree, type TreeRow } from "../components/Tree";
import type { Alert } from "../ipc/bindings/Alert";
import type { FoundConnection } from "../ipc/bindings/FoundConnection";
import type { ProcessInfo } from "../ipc/bindings/ProcessInfo";
import type { SearchResults } from "../ipc/bindings/SearchResults";
import type { StoredEvent } from "../ipc/bindings/StoredEvent";
import { request, toBackendError } from "../ipc/client";
import { connectionMenu, endpointText } from "../menus/connectionMenu";
import { alertMenu, eventMenu } from "../menus/eventMenu";
import { processMenu } from "../menus/processMenu";
import { useEditors } from "../stores/editors";
import { openProcess, useNavigation } from "../stores/navigation";
import { keyId } from "../stores/processes";
import { formatCount, formatStarted } from "../utils/format";
import { SavedSearches, SaveSearch } from "./SavedSearches";

const LIMIT = 200;
const DELAY_MS = 150;
const FILTERS = ["process", "path", "pid", "ip", "port", "event", "severity", "rule"];

type Outcome = { results: SearchResults } | { error: string } | undefined;
type Hit =
  { process: ProcessInfo } | { found: FoundConnection } | { event: StoredEvent } | { alert: Alert };

/** Searches processes and network connections at once. */
export function SearchView() {
  const query = useNavigation((state) => state.search);
  const [outcome, setOutcome] = useState<Outcome>();
  const [collapsed, setCollapsed] = useState<ReadonlySet<string>>(new Set());
  const input = useRef<HTMLInputElement>(null);
  const setQuery = (search: string) => useNavigation.setState({ search });
  const open = useEditors((state) => state.open);

  useEffect(() => {
    if (query.trim() === "") return;
    let current = true;
    const timer = setTimeout(async () => {
      let next: Outcome;
      try {
        next = { results: await request("search.run", { query, limit: LIMIT }) };
      } catch (error) {
        next = { error: toBackendError(error).message };
      }
      // A slower, older search must not replace the result of a newer one.
      if (current) setOutcome(next);
    }, DELAY_MS);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [query]);

  const shown = query.trim() === "" ? undefined : outcome;
  const results = shown && "results" in shown ? shown.results : undefined;
  const { rows, hits } = useMemo(() => resultRows(results, collapsed), [results, collapsed]);

  const addFilter = (filter: string) => {
    setQuery(`${query.trimEnd()} ${filter}:`.trimStart());
    input.current?.focus();
  };

  const toggle = ({ id }: TreeRow) => {
    const next = new Set(collapsed);
    if (!next.delete(id)) next.add(id);
    setCollapsed(next);
  };

  const onOpen = (row: TreeRow) => {
    const hit = hits.get(row.id);
    if (!hit) toggle(row);
    else if ("process" in hit) openProcess(hit.process);
    else if ("event" in hit) open({ type: "event", id: hit.event.id });
    else if ("alert" in hit) open({ type: "alert", id: hit.alert.id, name: hit.alert.rule_name });
    else if (hit.found.process) openProcess(hit.found.process, "connections");
  };

  const menu = ({ id }: TreeRow) => {
    const hit = hits.get(id);
    if (!hit) return [];
    if ("process" in hit) return processMenu(hit.process);
    if ("event" in hit) return eventMenu(hit.event);
    if ("alert" in hit) return alertMenu(hit.alert);
    return connectionMenu(hit.found.connection, hit.found.process);
  };

  return (
    <>
      <div className="p-2">
        <input
          ref={input}
          type="search"
          data-autofocus
          aria-label="Search"
          placeholder="Search everything"
          spellCheck={false}
          className="field w-full"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
        />
        <div className="mt-1.5 flex flex-wrap gap-x-3 px-1">
          {FILTERS.map((filter) => (
            <button
              key={filter}
              type="button"
              aria-label={`Filter by ${filter}`}
              className="data text-secondary hover:text-primary"
              onClick={() => addFilter(filter)}
            >
              {filter}
            </button>
          ))}
        </div>
      </div>
      {query.trim() === "" ? <SavedSearches onChoose={setQuery} /> : <SaveSearch query={query} />}
      {shown && "error" in shown && <p className="px-3 text-medium">{shown.error}</p>}
      {results && rows.length === 0 && (
        <output className="px-3 text-secondary">Nothing matches</output>
      )}
      {rows.length > 0 && (
        <Tree label="Results" rows={rows} onOpen={onOpen} onToggle={toggle} menu={menu} />
      )}
    </>
  );
}

function resultRows(results: SearchResults | undefined, collapsed: ReadonlySet<string>) {
  const rows: TreeRow[] = [];
  const hits = new Map<string, Hit>();
  const group = (id: string, label: string, shown: number, total: number, add: () => void) => {
    if (total === 0) return;
    const detail = shown < total ? `${shown} of ${formatCount(total)}` : formatCount(total);
    rows.push({ id, label, detail, depth: 0, heading: true, expanded: !collapsed.has(id) });
    if (!collapsed.has(id)) add();
  };
  if (results) {
    const { processes, connections, events, alerts } = results;
    group("alerts", "Alerts", alerts.length, alerts.length, () => {
      for (const alert of alerts) {
        const id = `alert:${alert.id}`;
        hits.set(id, { alert });
        rows.push({ id, label: alert.rule_name, depth: 1, icon: EDITOR_ICON.alert });
      }
    });
    group("processes", "Processes", processes.length, results.total_processes, () => {
      for (const process of processes) {
        const id = keyId(process.key);
        hits.set(id, { process });
        const detail = String(process.key.pid);
        rows.push({ id, label: process.name, detail, depth: 1, program: process.path });
      }
    });
    group("connections", "Connections", connections.length, results.total_connections, () => {
      connections.forEach((found, index) => {
        const { local, remote } = found.connection;
        const id = `connection:${index}`;
        hits.set(id, { found });
        const label = endpointText(remote ?? local);
        const detail = found.process?.name ?? "No longer in use";
        rows.push({ id, label, detail, depth: 1, icon: Network, keepLabel: true });
      });
    });
    group("events", "Events", events.length, events.length, () => {
      for (const event of events) {
        const id = `event:${event.id}`;
        hits.set(id, { event });
        const detail = formatStarted(event.occurred_at);
        rows.push({ id, label: event.summary, detail, depth: 1, icon: EDITOR_ICON.event });
      }
    });
  }
  return { rows, hits };
}
