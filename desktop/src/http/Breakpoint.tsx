import { useState } from "react";

import type { ExchangeDetail } from "../ipc/bindings/ExchangeDetail";
import type { HttpHeader } from "../ipc/bindings/HttpHeader";
import { request } from "../ipc/client";
import { run } from "../stores/notifications";

export const formatHeaders = (headers: HttpHeader[]) =>
  headers.map(({ name, value }) => `${name}: ${value}`).join("\n");

export function parseHeaders(text: string): HttpHeader[] {
  return text
    .split("\n")
    .filter((line) => line.trim() !== "")
    .map((line) => {
      const colon = line.indexOf(":");
      if (colon < 1) throw new Error(`A header needs a name and a colon: ${line}`);
      return { name: line.slice(0, colon).trim(), value: line.slice(colon + 1).trim() };
    });
}

/** Shows a held message, lets the user change it, and passes it on. */
export function Breakpoint({ detail }: { detail: ExchangeDetail }) {
  const { exchange } = detail;
  const isRequest = exchange.state.state === "request_paused";
  const message = isRequest ? exchange.request : exchange.response;
  const { content, notes } = isRequest ? detail.request_body : detail.response_body;
  // A body that is not shown completely must not replace the real one.
  const editable = (content.kind === "text" || content.kind === "empty") && notes.length === 0;
  const original = content.kind === "text" ? content.text : "";
  const [method, setMethod] = useState(exchange.method);
  const [url, setUrl] = useState(exchange.url);
  const [status, setStatus] = useState(String(exchange.status ?? 200));
  const [headers, setHeaders] = useState(formatHeaders(message?.headers ?? []));
  const [body, setBody] = useState(original);
  const [decided, setDecided] = useState(false);

  const decide = (answer: "continue" | "edited" | "drop") =>
    run(async () => {
      setDecided(true);
      try {
        await request("http.answer", {
          id: exchange.id,
          answer:
            answer === "drop"
              ? { decision: "drop" }
              : {
                  decision: "continue",
                  edited:
                    answer === "continue"
                      ? null
                      : {
                          method,
                          url,
                          status: isRequest ? null : Number(status),
                          headers: parseHeaders(headers),
                          body: editable && body !== original ? body : null,
                        },
                },
        });
      } catch (error) {
        setDecided(false);
        throw error;
      }
    });

  return (
    <form
      aria-label="Held message"
      className="max-w-4xl space-y-2"
      onSubmit={(event) => {
        event.preventDefault();
        decide("edited");
      }}
    >
      <p>
        {isRequest
          ? "This request is held and was not sent yet."
          : "The answer is held. The program is still waiting for it."}
      </p>
      <div className="flex gap-2">
        {isRequest ? (
          <>
            <input
              aria-label="Method"
              className="field data w-24"
              value={method}
              onChange={(event) => setMethod(event.target.value.toUpperCase())}
            />
            <input
              aria-label="Address"
              className="field data min-w-0 flex-1"
              value={url}
              onChange={(event) => setUrl(event.target.value)}
            />
          </>
        ) : (
          <input
            aria-label="Status"
            className="field data w-20"
            value={status}
            onChange={(event) => setStatus(event.target.value.replaceAll(/\D/g, ""))}
          />
        )}
      </div>
      <textarea
        aria-label="Headers"
        className="field data h-auto w-full py-1.5"
        rows={Math.min(12, headers.split("\n").length + 1)}
        spellCheck={false}
        value={headers}
        onChange={(event) => setHeaders(event.target.value)}
      />
      {editable ? (
        <textarea
          aria-label="Body"
          placeholder="Empty body"
          className="field data h-auto w-full py-1.5"
          rows={6}
          spellCheck={false}
          value={body}
          onChange={(event) => setBody(event.target.value)}
        />
      ) : (
        <p className="text-secondary">
          The body is not complete text, so it can only be passed on as it is.
        </p>
      )}
      <div className="flex gap-2">
        <button type="submit" className="button button-primary" disabled={decided}>
          Send with changes
        </button>
        <button
          type="button"
          className="button"
          disabled={decided}
          onClick={() => decide("continue")}
        >
          Send as received
        </button>
        <button type="button" className="button" disabled={decided} onClick={() => decide("drop")}>
          Drop
        </button>
      </div>
    </form>
  );
}
