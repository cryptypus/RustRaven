import { lazy, type ReactNode, Suspense, useEffect, useMemo, useState } from "react";
import { create } from "zustand";

import { HexView } from "../components/HexView";
import type { Language } from "../components/CodeView";
import { SplitView } from "../components/SplitView";
import { Tabs } from "../components/Tabs";
import type { BodyView } from "../ipc/bindings/BodyView";
import type { Exchange } from "../ipc/bindings/Exchange";
import type { ExchangeDetail } from "../ipc/bindings/ExchangeDetail";
import type { HttpEffect } from "../ipc/bindings/HttpEffect";
import type { HttpHeader } from "../ipc/bindings/HttpHeader";
import type { HttpTiming } from "../ipc/bindings/HttpTiming";
import { request, toBackendError } from "../ipc/client";
import { copy } from "../menus/copy";
import { formatBytes } from "../utils/format";
import { Breakpoint } from "./Breakpoint";
import { JsonTree } from "./JsonTree";
import { headerOf, isHeld, openHttpRule } from "./store";

const CodeView = lazy(() => import("../components/CodeView"));

type View = "headers" | "query" | "text" | "json" | "form" | "image" | "cookies" | "hex" | "raw";
const TITLES: Record<View, string> = {
  headers: "Headers",
  query: "Query",
  text: "Text",
  json: "JSON",
  form: "Form",
  image: "Image",
  cookies: "Cookies",
  hex: "Hex",
  raw: "Raw",
};

/** The views chosen last, which the next request opens with if it has them. */
const useViews = create<{ request: View | undefined; response: View | undefined }>()(() => ({
  request: undefined,
  response: undefined,
}));

interface InspectorsProps {
  session: number;
  /** From the list. The details are read again whenever it changes. */
  summary: Exchange;
}

/** Request above, response below, each in the view that fits. */
export function Inspectors({ session, summary }: InspectorsProps) {
  const [detail, setDetail] = useState<ExchangeDetail>();
  const [error, setError] = useState<string>();
  useEffect(() => {
    let current = true;
    request("http.get", { session, id: summary.id }).then(
      (next) => {
        if (!current) return;
        setDetail(next);
        setError(undefined);
      },
      (cause: unknown) => current && setError(toBackendError(cause).message),
    );
    return () => {
      current = false;
    };
  }, [session, summary]);

  const { state, method, url, path, status, tunnel, changes, request: sent, response } = summary;
  return (
    <section aria-label="Request details" className="flex h-full flex-col">
      <header className="max-h-[40%] flex-none overflow-y-auto px-3 py-2">
        <h2 className="data wrap-anywhere select-text">
          {method} {url}
        </h2>
        <Timing timing={summary.timing} />
        {state.state === "failed" && <p className="text-critical select-text">{state.reason}</p>}
        {changes.map((change) => (
          <p key={change} className="text-medium">
            {change}
          </p>
        ))}
        {error && <p className="text-critical">{error}</p>}
        <Effects effects={summary.effects} />
      </header>
      <div className="flex min-h-0 flex-1 border-t border-border">
        {tunnel ? (
          <p className="p-3 text-secondary">
            {state.state === "failed"
              ? "Nothing was transferred."
              : `Encrypted and passed on unread: ${formatBytes(sent.body_bytes)} sent, ${formatBytes(response?.body_bytes ?? 0)} received. Turn on “Decrypt HTTPS” to read new ones.`}
          </p>
        ) : detail && isHeld(summary) ? (
          <div className="min-w-0 flex-1 overflow-y-auto p-3">
            <Breakpoint key={state.state} detail={detail} />
          </div>
        ) : (
          detail && (
            <SplitView
              name="inspectors"
              share={0.6}
              first={
                <Message
                  side="request"
                  first={`${method} ${path} HTTP/1.1`}
                  headers={sent.headers}
                  query={detail.query}
                  body={detail.request_body}
                  effects={summary.effects}
                />
              }
              second={
                response ? (
                  <Message
                    side="response"
                    first={`HTTP/1.1 ${status ?? ""}`}
                    headers={response.headers}
                    query={[]}
                    body={detail.response_body}
                    effects={summary.effects}
                  />
                ) : (
                  <p className="p-3 text-secondary">There is no response.</p>
                )
              }
            />
          )
        )}
      </div>
    </section>
  );
}

/** What each rule did, with the values from before and after. */
function Effects({ effects }: { effects: HttpEffect[] }) {
  if (effects.length === 0) return null;
  return (
    <section aria-label="What rules did" className="mt-2 border-t border-border pt-2">
      <h3 className="font-semibold">Rules</h3>
      <ul>
        {effects.map(({ rule, text, part, before, after }, index) => (
          // oxlint-disable-next-line react/no-array-index-key -- a rule can do the same twice
          <li key={index} className="py-0.5">
            {rule === null ? (
              "You"
            ) : (
              <button
                type="button"
                title="Open this rule"
                className="text-accent hover:underline"
                onClick={() => openHttpRule(rule)}
              >
                {rule}
              </button>
            )}{" "}
            {text}
            {part?.part === "header" && <span className="data"> {part.name}</span>}
            {part && (
              <div className="data grid grid-cols-[4rem_1fr] pl-3 leading-5 select-text">
                <Side title="Before" value={before} className="line-through opacity-70" />
                <Side title="After" value={after} className="text-medium" />
              </div>
            )}
          </li>
        ))}
      </ul>
    </section>
  );
}

function Side(props: { title: string; value: string | null; className: string }) {
  const { title, value, className } = props;
  return (
    <>
      <span className="text-secondary">{title}</span>
      {value === null ? (
        <span className="text-secondary">not there</span>
      ) : (
        <span className={`max-h-20 overflow-y-auto wrap-anywhere whitespace-pre-wrap ${className}`}>
          {value || "empty"}
        </span>
      )}
    </>
  );
}

const PARTS: [keyof HttpTiming, string][] = [
  ["connect", "connecting"],
  ["tls", "encryption"],
  ["wait", "waiting"],
  ["receive", "receiving"],
  ["total", "in total"],
];

function Timing({ timing }: { timing: HttpTiming }) {
  const parts = PARTS.flatMap(([part, name]) => {
    const micros = timing[part];
    return micros === null ? [] : [`${(micros / 1_000).toFixed(1)} ms ${name}`];
  });
  return <p className="text-secondary tabular-nums">{parts.join(", ") || "In progress"}</p>;
}

function languageOf(type: string, text: string): Language {
  if (type.includes("json") || /^\s*[[{]/.test(text)) return "json";
  if (type.includes("html")) return "html";
  if (type.includes("xml") || /^\s*<\?xml/.test(text)) return "xml";
  if (type.includes("css")) return "css";
  if (type.includes("javascript") || type.includes("ecmascript")) return "javascript";
  return /^\s*<(?:!doctype|html)/i.test(text) ? "html" : "plaintext";
}

function parseJson(text: string): { value: unknown } | undefined {
  if (!/^\s*[[{]/.test(text)) return undefined;
  try {
    return { value: JSON.parse(text) as unknown };
  } catch {
    return undefined;
  }
}

/** `a=1; b=2` for a request. Each `Set-Cookie` header is one cookie with its attributes. */
function cookiesOf(headers: HttpHeader[]): HttpHeader[] {
  return headers.flatMap(({ name, value }) => {
    const lower = name.toLowerCase();
    if (lower !== "cookie" && lower !== "set-cookie") return [];
    const parts = lower === "cookie" ? value.split(";") : [value];
    return parts.map((part) => {
      const at = part.indexOf("=");
      return { name: part.slice(0, at).trim(), value: part.slice(at + 1).trim() };
    });
  });
}

interface MessageProps {
  side: "request" | "response";
  /** The first line as it is transferred. */
  first: string;
  headers: HttpHeader[];
  query: HttpHeader[];
  body: BodyView;
  effects: HttpEffect[];
}

function Message({ side, first, headers, query, body, effects }: MessageProps) {
  const changedHeaders = new Set(
    effects.flatMap(({ part }) =>
      part?.part === "header" && part.message === side ? [part.name.toLowerCase()] : [],
    ),
  );
  // Texts that a rule or the user put into the body. A whole new body needs no marks.
  const changedTexts = effects.flatMap(({ rule, part, after }) =>
    rule !== null && part?.part === "body" && part.message === side && after ? [after] : [],
  );
  const { content, bytes, notes } = body;
  const type = headerOf(headers, "content-type")?.toLowerCase() ?? "";
  const text = content.kind === "text" ? content.text : "";
  const json = useMemo(() => parseJson(text), [text]);
  const cookies = useMemo(() => cookiesOf(headers), [headers]);
  const [asSent, setAsSent] = useState(false);

  const views: View[] = ["headers"];
  if (query.length > 0) views.push("query");
  if (text) views.push("text");
  if (json) views.push("json");
  if (type.includes("x-www-form-urlencoded") && text) views.push("form");
  if (content.kind === "image") views.push("image");
  if (cookies.length > 0) views.push("cookies");
  if (bytes.length > 0) views.push("hex");
  views.push("raw");

  const wanted = useViews((state) => state[side]);
  const best: View = content.kind === "image" ? "image" : text ? "text" : "headers";
  const active = wanted && views.includes(wanted) ? wanted : best;
  const pretty = json && !asSent ? JSON.stringify(json.value, null, 2) : text;

  const show = (): ReactNode => {
    switch (active) {
      case "headers":
        return <Pairs rows={headers} changed={changedHeaders} />;
      case "query":
        return <Pairs rows={query} />;
      case "cookies":
        return <Pairs rows={cookies} />;
      case "form":
        return (
          <Pairs rows={[...new URLSearchParams(text)].map(([name, value]) => ({ name, value }))} />
        );
      case "text":
        return (
          <CodeView
            label={`${side} body`}
            value={pretty}
            language={languageOf(type, text)}
            marked={changedTexts}
          />
        );
      case "json":
        return <JsonTree value={json?.value} />;
      case "image":
        return (
          content.kind === "image" && (
            <div className="grid min-h-full place-items-center p-3">
              <img
                alt="Content of the response"
                className="max-w-full"
                src={`data:${content.media_type};base64,${content.base64}`}
              />
            </div>
          )
        );
      case "hex":
        return (
          <div className="px-3 py-1">
            <HexView bytes={bytes} />
          </div>
        );
      case "raw":
        return (
          <CodeView
            label={`${side} as transferred`}
            value={[
              first,
              ...headers.map(({ name, value }) => `${name}: ${value}`),
              "",
              text || (bytes.length > 0 ? `(${formatBytes(bytes.length)} that are not text)` : ""),
            ].join("\n")}
            language="http"
            lineNumbers={false}
          />
        );
    }
  };

  return (
    <div
      role="group"
      aria-label={side === "request" ? "Request" : "Response"}
      className="flex h-full flex-col"
    >
      <Tabs
        label={side === "request" ? "Request views" : "Response views"}
        tabs={views.map((view) => [view, TITLES[view]] as const)}
        active={active}
        onChange={(view) => useViews.setState({ [side]: view })}
      >
        {json && active === "text" && (
          <button
            type="button"
            className="px-1 text-secondary hover:text-primary"
            onClick={() => setAsSent(!asSent)}
          >
            {asSent ? "Format" : "As sent"}
          </button>
        )}
        {text && (active === "text" || active === "json") && (
          <button
            type="button"
            className="px-1 text-secondary hover:text-primary"
            onClick={() => copy(pretty, "body")}
          >
            Copy
          </button>
        )}
      </Tabs>
      {notes.map((note) => (
        <p key={note} className="px-3 text-medium">
          {note}
        </p>
      ))}
      <div className="min-h-0 flex-1 overflow-auto">
        <Suspense key={active} fallback={null}>
          {show()}
        </Suspense>
      </div>
    </div>
  );
}

const NONE: ReadonlySet<string> = new Set();

function Pairs({ rows, changed = NONE }: { rows: HttpHeader[]; changed?: ReadonlySet<string> }) {
  return (
    <dl className="data px-3 pb-2 leading-5 select-text">
      {rows.map(({ name, value }, index) => (
        // oxlint-disable-next-line react/no-array-index-key -- a name can appear twice
        <div
          key={index}
          title={changed.has(name.toLowerCase()) ? "Changed by a rule or by you" : undefined}
          className={`grid grid-cols-[minmax(6rem,12rem)_1fr] gap-3 hover:bg-hover ${
            changed.has(name.toLowerCase()) ? "bg-[var(--selection)]" : ""
          }`}
        >
          <dt className="truncate text-accent" title={name}>
            {name}
          </dt>
          <dd className="wrap-anywhere">{value}</dd>
        </div>
      ))}
    </dl>
  );
}
