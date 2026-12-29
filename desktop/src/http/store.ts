import { useEffect, useState } from "react";
import { create } from "zustand";

import type { ComposedRequest } from "../ipc/bindings/ComposedRequest";
import type { Exchange } from "../ipc/bindings/Exchange";
import type { Highlight } from "../ipc/bindings/Highlight";
import type { HttpAction } from "../ipc/bindings/HttpAction";
import type { HttpHeader } from "../ipc/bindings/HttpHeader";
import type { HttpRule } from "../ipc/bindings/HttpRule";
import type { HttpSessionInfo } from "../ipc/bindings/HttpSessionInfo";
import { request, toBackendError } from "../ipc/client";
import { confirmDeletion } from "../stores/deletion";
import { useEditors } from "../stores/editors";
import { confirmDone, notify } from "../stores/notifications";
import { useOverlay } from "../stores/overlay";
import { createPolled } from "../stores/polled";
import { formatTimestamp } from "../utils/format";

const LIVE_MS = 700;

export const httpStatus = createPolled(() => request("http.status"), 1_500);
export const httpSessions = createPolled(() => request("http.sessions"), 4_000);

export type HttpTab = "inspectors" | "composer" | "filters" | "statistics" | "timeline";

/** What the filter page adds to the typed filter. */
export interface Filters {
  tunnels: boolean;
  images: boolean;
  styles: boolean;
  errors: boolean;
  hidden: boolean;
  host: string;
  without: string;
  process: string;
  slower: string;
}
export const NO_FILTERS: Filters = {
  tunnels: false,
  images: false,
  styles: false,
  errors: false,
  hidden: false,
  host: "",
  without: "",
  process: "",
  slower: "",
};

interface HttpState {
  tab: HttpTab;
  /** An earlier session, or the running or latest one. */
  session: number | undefined;
  /** Shown in the inspectors. */
  selected: number | undefined;
  /** Rows of the list, as their keys. */
  marked: ReadonlySet<string>;
  text: string;
  filters: Filters;
  /** Requests up to this one were cleared from the list. They are still recorded. */
  cleared: { session: number; id: number } | undefined;
  draft: ComposedRequest;
  /** Name of the rule to show in the rule builder. */
  rule: string | undefined;
}

export const NO_MARKS: ReadonlySet<string> = new Set();

/** Kept while other tabs are shown. */
export const useHttp = create<HttpState>()(() => ({
  tab: "inspectors",
  session: undefined,
  selected: undefined,
  marked: NO_MARKS,
  text: "",
  filters: NO_FILTERS,
  cleared: undefined,
  draft: { method: "GET", url: "", headers: [], body: "" },
  rule: undefined,
}));

/** Everything the filter page says, in the words of the filter language. */
export function filterText(text: string, filters: Filters): string {
  const words = (value: string) => value.split(/[\s,]+/).filter(Boolean);
  return [
    text,
    filters.tunnels && "-is:tunnel",
    filters.images && "-type:image -type:font",
    filters.styles && "-type:css -type:javascript",
    ...words(filters.without).map((host) => `-host:${host}`),
    filters.host.trim() && `host:${filters.host.trim()}`,
    filters.process.trim() && `process:"${filters.process.trim()}"`,
    filters.slower.trim() && `time:>${filters.slower.trim()}`,
  ]
    .filter(Boolean)
    .join(" ");
}

export const isError = ({ state, status }: Exchange) =>
  state.state === "failed" || (status ?? 0) >= 400;

export const isHeld = ({ state }: Exchange) =>
  state.state === "request_paused" || state.state === "response_paused";

export const headerOf = (headers: HttpHeader[] | undefined, name: string) =>
  headers?.find((header) => header.name.toLowerCase() === name)?.value;

export const typeOf = ({ response }: Exchange) =>
  headerOf(response?.headers, "content-type")?.split(";")[0]?.trim() ?? "";

/** The rules that did something to a request, each once. */
export const rulesOf = ({ effects }: Exchange) => [
  ...new Set(effects.flatMap(({ rule }) => (rule === null ? [] : [rule]))),
];

export function openHttpRule(name: string) {
  useHttp.setState({ rule: name });
  useEditors.getState().open({ type: "http_rules" });
}

/** Asks first, because deleted requests cannot be restored. */
export function deleteRequests(session: number, ids: number[]) {
  const what = ids.length === 1 ? "this request" : `${ids.length} requests`;
  useOverlay.getState().show({
    kind: "confirm",
    title: `Delete ${what}?`,
    message:
      "They are deleted from this computer and cannot be restored. Exported files are not affected.",
    action: "Delete",
    confirm: async () => {
      const deleted = await request("http.delete_requests", { session, ids });
      useHttp.setState({ marked: NO_MARKS });
      await httpSessions.refresh();
      const kept = ids.length - deleted;
      if (kept > 0) notify(`${kept} still in progress, so they were kept`);
      else confirmDone(deleted === 1 ? "Deleted 1 request" : `Deleted ${deleted} requests`);
    },
  });
}

export function deleteSessions(items: HttpSessionInfo[]) {
  confirmDeletion({
    items,
    names: ["session", "sessions"],
    message: "All requests, responses and bodies in it are deleted. Exported files are not.",
    nameOf: ({ started_at }) => formatTimestamp(started_at),
    remove: ({ id }) => request("http.delete", { session: id }),
    done: async () => {
      useHttp.setState({ session: undefined, selected: undefined, marked: NO_MARKS });
      await httpSessions.refresh();
    },
  });
}

/** Shows a request that was just sent. */
export function follow(id: number) {
  useHttp.setState({
    tab: "inspectors",
    selected: id,
    marked: new Set([String(id)]),
    session: undefined,
  });
}

export const HIGHLIGHT: Record<Highlight, string> = {
  red: "#e5484d",
  orange: "#f1883e",
  yellow: "#e2b100",
  green: "#30a46c",
  blue: "#3b82f6",
  purple: "#a06cd5",
};

const NONE: Exchange[] = [];

/** The requests of a session that fit the filter, kept current. */
export function useExchanges(session: number | undefined, filter: string) {
  const key = `${session}:${filter}`;
  const [shown, setShown] = useState({ key, exchanges: NONE });
  const [failure, setFailure] = useState<{ key: string; error: string }>();

  useEffect(() => {
    if (session === undefined) return;
    let current = true;
    let after = 0;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const known = new Map<number, Exchange>();
    const poll = async () => {
      let wait = LIVE_MS;
      try {
        const page = await request("http.list", { session, filter, after });
        if (!current) return;
        if (page.version !== after) {
          after = page.version;
          for (const id of page.removed) known.delete(id);
          for (const exchange of page.exchanges) known.set(exchange.id, exchange);
          const exchanges = [...known.values()].toSorted((a, b) => a.id - b.id);
          setShown({ key, exchanges });
          // There may be more than fits into one answer.
          wait = 0;
        }
        setFailure(undefined);
      } catch (cause) {
        if (current) setFailure({ key, error: toBackendError(cause).message });
      }
      if (current) timer = setTimeout(() => void poll(), wait);
    };
    // Waits for the end of typing.
    timer = setTimeout(() => void poll(), 120);
    return () => {
      current = false;
      clearTimeout(timer);
    };
  }, [session, filter, key]);

  // What belongs to an earlier choice is not shown while the new one loads.
  return {
    exchanges: shown.key === key ? shown.exchanges : NONE,
    error: failure?.key === key ? failure.error : undefined,
  };
}

export function newRule(name: string, host?: string, actions: HttpAction[] = []): HttpRule {
  return {
    name,
    enabled: true,
    matching: "all",
    conditions: host
      ? [{ field: "host", name: "", negated: false, operator: "equals", value: host }]
      : [],
    actions,
  };
}

/** Saves a new rule at the end and shows it among the others. */
export async function addRule(rule: HttpRule) {
  const rules = await request("http.rules");
  await request("http.rules_save", { rules: [...rules, rule] });
  openHttpRule(rule.name);
}
