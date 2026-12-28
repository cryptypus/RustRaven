import {
  ChartColumn,
  CircleAlert,
  Code,
  Copy,
  FileJson,
  FileText,
  Filter,
  Image,
  LoaderCircle,
  Lock,
  type LucideIcon,
  Palette,
  Pause,
  RotateCw,
  ScrollText,
  SquarePen,
  Trash2,
} from "lucide-react";
import { useMemo } from "react";

import { type Column, DataTable } from "../components/DataTable";
import type { MenuEntry } from "../components/Menu";
import { SplitView } from "../components/SplitView";
import { Tabs } from "../components/Tabs";
import type { Exchange } from "../ipc/bindings/Exchange";
import { request } from "../ipc/client";
import { copy } from "../menus/copy";
import { run } from "../stores/notifications";
import { formatBytes } from "../utils/format";
import { CaptureBar } from "./CaptureBar";
import { Composer, editInComposer } from "./Composer";
import { FilterPage } from "./FilterPage";
import { Inspectors } from "./Inspectors";
import { Statistics, Timeline } from "./Statistics";
import {
  addRule,
  deleteRequests,
  filterText,
  follow,
  headerOf,
  HIGHLIGHT,
  httpSessions,
  httpStatus,
  type HttpTab,
  isError,
  isHeld,
  newRule,
  rulesOf,
  typeOf,
  useExchanges,
  useHttp,
} from "./store";

/** What a request is about, as an icon with the colour of its kind. */
function kindOf(exchange: Exchange): [LucideIcon, string, string] {
  if (exchange.state.state === "failed") return [CircleAlert, "text-critical", "Failed"];
  if (isHeld(exchange)) return [Pause, "text-accent", "Held"];
  if (exchange.tunnel) return [Lock, "text-secondary", "Encrypted, not read"];
  if (exchange.state.state === "active") return [LoaderCircle, "text-secondary", "In progress"];
  const type = typeOf(exchange);
  if (type.includes("json")) return [FileJson, "text-low", "JSON"];
  if (type.startsWith("image/")) return [Image, "text-secondary", "Image"];
  if (type.includes("css")) return [Palette, "text-high", "Style sheet"];
  if (type.includes("javascript")) return [Code, "text-medium", "Script"];
  if (type.includes("html") || type.includes("xml")) return [Code, "text-low", "Markup"];
  return [FileText, "text-secondary", "Other"];
}

function result(exchange: Exchange): string {
  if (exchange.state.state === "failed") return "Failed";
  if (isHeld(exchange)) return "Held";
  return exchange.status?.toString() ?? "";
}

const COLUMNS: Column<Exchange>[] = [
  {
    title: "#",
    width: "2.5rem",
    numeric: true,
    data: true,
    cell: (e) => e.id + 1,
    sort: (e) => e.id,
  },
  {
    title: "Kind",
    width: "1.75rem",
    cell: (exchange) => {
      const [Icon, color, name] = kindOf(exchange);
      return <Icon size={14} className={`inline ${color}`} aria-label={name} />;
    },
  },
  {
    title: "Rule",
    width: "1.75rem",
    cell: (exchange) => {
      const rules = rulesOf(exchange);
      const edited = exchange.effects.some(({ rule }) => rule === null);
      if (rules.length === 0 && !edited) return null;
      const names = [...rules, ...(edited ? ["Edited by you"] : [])].join(", ");
      return (
        <span title={names}>
          <ScrollText size={14} className="inline text-accent" aria-label={`Rules: ${names}`} />
        </span>
      );
    },
    sort: (e) => -e.effects.length,
  },
  {
    title: "Result",
    width: "3.25rem",
    cell: (e) => <span className={isError(e) ? "text-critical" : ""}>{result(e)}</span>,
    sort: result,
  },
  {
    title: "Method",
    width: "4.25rem",
    cell: (e) => e.method,
    sort: (e) => e.method,
  },
  {
    title: "Host",
    width: "minmax(7rem, 1.2fr)",
    main: true,
    cell: (e) => e.host,
    sort: (e) => e.host,
  },
  {
    title: "Address",
    width: "minmax(7rem, 2fr)",
    data: true,
    cell: (e) => (e.tunnel ? "" : e.path),
    sort: (e) => e.path,
  },
  {
    title: "Body",
    width: "4.5rem",
    numeric: true,
    cell: (e) => (e.response ? formatBytes(e.response.body_bytes) : ""),
    sort: (e) => e.response?.body_bytes ?? 0,
  },
  { title: "Type", width: "minmax(4rem, 7rem)", cell: typeOf, sort: typeOf },
  {
    title: "Time",
    width: "4rem",
    numeric: true,
    cell: (e) => (e.timing.total === null ? "" : `${Math.round(e.timing.total / 1_000)} ms`),
    sort: (e) => e.timing.total ?? 0,
  },
  {
    title: "Program",
    width: "minmax(5rem, 8rem)",
    cell: (e) => e.process ?? "",
    sort: (e) => e.process ?? "",
  },
];

const TABS: readonly (readonly [HttpTab, string])[] = [
  ["inspectors", "Inspectors"],
  ["composer", "Composer"],
  ["filters", "Filters"],
  ["statistics", "Statistics"],
  ["timeline", "Timeline"],
];

/** The command line that sends the same request. */
function curl({ method, url, request: { headers } }: Exchange): string {
  const quote = (text: string) => `"${text.replaceAll('"', '\\"')}"`;
  return [
    `curl.exe -X ${method} ${quote(url)}`,
    ...headers.map(({ name, value }) => `-H ${quote(`${name}: ${value}`)}`),
  ].join(" ");
}

export default function HttpEditor() {
  const { data: status, error: statusError } = httpStatus.use();
  const { data: sessions } = httpSessions.use();
  const { tab, session: chosen, selected, marked, text, filters, cleared } = useHttp();

  const running = status?.running ?? undefined;
  const session = chosen ?? running?.session ?? sessions?.[0]?.id;
  const live = running !== undefined && session === running.session;
  const { exchanges, error } = useExchanges(session, filterText(text, filters));
  const visible = useMemo(() => {
    const after = cleared?.session === session ? (cleared?.id ?? -1) : -1;
    return exchanges.filter(
      (exchange) =>
        exchange.id > after &&
        (filters.hidden || !exchange.hidden) &&
        (!filters.errors || isError(exchange)),
    );
  }, [exchanges, cleared, session, filters.hidden, filters.errors]);
  const exchange = exchanges.find(({ id }) => id === selected);
  // Rows that a filter hides are not part of what an action applies to.
  const chosenRows = useMemo(
    () => visible.filter(({ id }) => marked.has(String(id))),
    [visible, marked],
  );
  const several = chosenRows.length > 1 ? chosenRows : undefined;

  if (!status) {
    return statusError ? <p className="p-7 text-critical">{statusError.message}</p> : null;
  }

  const replay = (id: number) =>
    run(async () => {
      if (session !== undefined) follow(await request("http.replay", { session, id }));
    });
  const ruleFor = (name: string, row: Exchange, action: Parameters<typeof newRule>[2]) =>
    run(() => addRule(newRule(`${name} ${row.host}`, row.host, action)));

  const remove = (rows: Exchange[]) => {
    if (session !== undefined && rows.length > 0) {
      deleteRequests(
        session,
        rows.map(({ id }) => id),
      );
    }
  };
  const deleting = (rows: Exchange[]): MenuEntry[] => [
    "separator",
    {
      label: rows.length > 1 ? `Delete ${rows.length} selected` : "Delete",
      icon: Trash2,
      run: () => remove(rows),
    },
    ...(visible.length > rows.length
      ? [
          {
            label: "Delete all others",
            icon: Trash2,
            run: () => remove(visible.filter((other) => !rows.includes(other))),
          },
          { label: "Delete all in the list", icon: Trash2, run: () => remove(visible) },
        ]
      : []),
  ];

  const manyMenu = (rows: Exchange[]): MenuEntry[] => {
    const again = rows.filter(({ tunnel }) => !tunnel);
    return [
      ...(running && again.length > 0
        ? [
            {
              label: `Send ${again.length} again`,
              icon: RotateCw,
              run: () =>
                run(async () => {
                  if (session === undefined) return;
                  for (const { id } of again) await request("http.replay", { session, id });
                }),
            },
          ]
        : []),
      {
        label: "Copy addresses",
        icon: Copy,
        run: () => copy(rows.map(({ url }) => url).join("\n"), "addresses"),
      },
      {
        label: "Show statistics",
        icon: ChartColumn,
        run: () => useHttp.setState({ tab: "statistics" }),
      },
      ...deleting(rows),
    ];
  };

  const menu = (row: Exchange, all: Exchange[]): MenuEntry[] =>
    all.length > 1 ? manyMenu(all) : [...oneMenu(row), ...deleting([row])];

  const oneMenu = (row: Exchange): MenuEntry[] => [
    ...(row.tunnel || !running
      ? []
      : [{ label: "Send again", icon: RotateCw, run: () => replay(row.id) }]),
    ...(row.tunnel
      ? []
      : [
          {
            label: "Edit in composer",
            icon: SquarePen,
            run: () => session !== undefined && editInComposer(session, row.id),
          },
        ]),
    { label: "Copy address", icon: Copy, run: () => copy(row.url, "address") },
    ...(row.tunnel
      ? []
      : [{ label: "Copy as cURL", icon: Copy, run: () => copy(curl(row), "command") }]),
    "separator",
    {
      label: "Show only this host",
      icon: Filter,
      run: () => useHttp.setState({ text: `host:${row.host}` }),
    },
    {
      label: "Leave out this host",
      icon: Filter,
      run: () => useHttp.setState({ text: `${text} -host:${row.host}`.trim() }),
    },
    "separator",
    {
      label: "Highlight this host",
      icon: ScrollText,
      run: () => ruleFor("Highlight", row, [{ action: "highlight", color: "blue" }]),
    },
    {
      label: "Block this host",
      icon: ScrollText,
      run: () => ruleFor("Block", row, [{ action: "block" }]),
    },
    ...(row.tunnel
      ? []
      : [
          {
            label: "Hold requests to this host",
            icon: ScrollText,
            run: () => ruleFor("Hold", row, [{ action: "break", message: "request" }]),
          },
          {
            label: "Always answer like this",
            icon: ScrollText,
            run: () =>
              run(async () => {
                if (session === undefined) return;
                const { response_body: body } = await request("http.get", { session, id: row.id });
                await addRule({
                  ...newRule(`Answer ${row.host}${row.path.split("?")[0]}`),
                  conditions: [
                    { field: "url", name: "", negated: false, operator: "equals", value: row.url },
                  ],
                  actions: [
                    {
                      action: "respond",
                      status: row.status ?? 200,
                      content_type: headerOf(row.response?.headers, "content-type") ?? "text/plain",
                      body: body.content.kind === "text" ? body.content.text : "",
                    },
                  ],
                });
              }),
          },
        ]),
  ];

  return (
    <div className="flex h-full flex-col">
      <CaptureBar
        status={status}
        session={session}
        live={live}
        exchange={exchange}
        visible={visible}
        chosen={chosenRows}
      />
      {error && <p className="px-4 pb-2 text-critical">{error}</p>}
      <SplitView
        name="http"
        beside
        share={0.5}
        first={
          <DataTable
            label="Requests"
            rows={visible}
            id={({ id }) => String(id)}
            columns={COLUMNS}
            onOpen={({ id }) => useHttp.setState({ selected: id, tab: "inspectors" })}
            onSelect={({ id }) => useHttp.setState({ selected: id })}
            menu={menu}
            selection={{
              ids: marked,
              onChange: (ids) => useHttp.setState({ marked: ids }),
              onDelete: () => remove(chosenRows),
            }}
            mark={({ highlight }) => (highlight ? HIGHLIGHT[highlight] : undefined)}
            follow={live}
          />
        }
        second={
          <div className="flex h-full flex-col">
            <Tabs
              label="Tools"
              tabs={TABS}
              active={tab}
              onChange={(next) => useHttp.setState({ tab: next })}
            />
            <div className="min-h-0 flex-1 border-t border-border">
              {tab === "inspectors" &&
                (exchange && session !== undefined ? (
                  <Inspectors
                    key={`${session}:${exchange.id}`}
                    session={session}
                    summary={exchange}
                  />
                ) : (
                  <p className="p-4 text-secondary">Select a request to look inside.</p>
                ))}
              {tab === "composer" && <Composer running={running !== undefined} />}
              {tab === "filters" && <FilterPage />}
              {tab === "statistics" && (
                <Statistics exchanges={several ?? visible} selected={several !== undefined} />
              )}
              {tab === "timeline" && <Timeline exchanges={several ?? visible} />}
            </div>
          </div>
        }
      />
    </div>
  );
}
