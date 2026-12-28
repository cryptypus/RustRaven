import { Send } from "lucide-react";
import { lazy, Suspense, useState } from "react";

import type { HttpHeader } from "../ipc/bindings/HttpHeader";
import { request } from "../ipc/client";
import { notify, run } from "../stores/notifications";
import { formatHeaders, parseHeaders } from "./Breakpoint";
import { follow, headerOf, useHttp } from "./store";

const CodeView = lazy(() => import("../components/CodeView"));
const METHODS = ["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"];

/** Fills the composer with a recorded request. */
export function editInComposer(session: number, id: number) {
  run(async () => {
    const { exchange, request_body: body } = await request("http.get", { session, id });
    if (body.content.kind === "binary" || body.content.kind === "image") {
      notify("The body is not text, so it is left out");
    }
    const skipped = ["host", "content-length", "content-encoding"];
    useHttp.setState({
      tab: "composer",
      draft: {
        method: exchange.method,
        url: exchange.url,
        headers: exchange.request.headers.filter(({ name }) => !skipped.includes(name)),
        body: body.content.kind === "text" ? body.content.text : "",
      },
    });
  });
}

/** Writes a request by hand. */
export function Composer({ running }: { running: boolean }) {
  const { draft } = useHttp();
  return <Form key={JSON.stringify(draft)} draft={draft} running={running} />;
}

function Form({
  draft,
  running,
}: {
  draft: { method: string; url: string; headers: HttpHeader[]; body: string };
  running: boolean;
}) {
  const [method, setMethod] = useState(draft.method);
  const [url, setUrl] = useState(draft.url);
  const [headers, setHeaders] = useState(formatHeaders(draft.headers));
  const [body, setBody] = useState(draft.body);
  const send = () =>
    run(async () => {
      const address = /^https?:\/\//i.test(url.trim()) ? url.trim() : `https://${url.trim()}`;
      const composed = { method, url: address, headers: parseHeaders(headers), body };
      const id = await request("http.compose", composed);
      useHttp.setState({ draft: composed });
      follow(id);
    });
  const type = headerOf(
    headers.split("\n").flatMap((line) => {
      const at = line.indexOf(":");
      return at < 1 ? [] : [{ name: line.slice(0, at).trim(), value: line.slice(at + 1).trim() }];
    }),
    "content-type",
  );
  return (
    <form
      aria-label="Composer"
      className="flex h-full flex-col gap-2 p-3"
      onSubmit={(event) => {
        event.preventDefault();
        send();
      }}
    >
      <div className="flex flex-none gap-2">
        <select
          aria-label="Method"
          className="field"
          value={method}
          onChange={(event) => setMethod(event.target.value)}
        >
          {[...new Set([...METHODS, method])].map((name) => (
            <option key={name}>{name}</option>
          ))}
        </select>
        <input
          aria-label="Address"
          placeholder="https://example.com/"
          spellCheck={false}
          className="field data min-w-0 flex-1"
          value={url}
          onChange={(event) => setUrl(event.target.value)}
        />
        <button
          type="submit"
          className="button button-primary inline-flex items-center gap-1.5"
          disabled={!running || url.trim() === ""}
        >
          <Send size={13} /> Send
        </button>
      </div>
      {!running && <p className="flex-none text-medium">Start capturing to send requests.</p>}
      <label className="flex-none">
        <span className="text-secondary">Headers</span>
        <textarea
          className="field data h-auto w-full py-1.5"
          rows={5}
          placeholder="Accept: application/json"
          spellCheck={false}
          value={headers}
          onChange={(event) => setHeaders(event.target.value)}
        />
      </label>
      <span className="flex-none text-secondary">Body</span>
      <div className="min-h-24 flex-1 border border-border">
        <Suspense fallback={null}>
          <CodeView
            label="Body"
            value={body}
            language={type?.includes("json") || /^\s*[[{]/.test(body) ? "json" : "plaintext"}
            onChange={setBody}
          />
        </Suspense>
      </div>
    </form>
  );
}
