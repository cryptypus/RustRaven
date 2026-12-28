import { type KeyboardEvent, useEffect, useRef, useState } from "react";

import { request, toBackendError } from "../ipc/client";

interface Entry {
  id: number;
  line: string;
  /** `undefined` while the command runs. */
  output?: { text: string; success: boolean };
}

const KEPT_ENTRIES = 200;

/** Kept while the panel is hidden. */
let session: Entry[] = [];

/** Runs RustRaven commands. This is not a system shell. */
export function Terminal() {
  const [entries, setEntries] = useState(session);
  const [line, setLine] = useState("");
  /** Position in the history, counted back from the newest. 0 is the line being typed. */
  const [recall, setRecall] = useState(0);
  const scroller = useRef<HTMLDivElement>(null);
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    session = entries;
    scroller.current?.scrollTo({ top: scroller.current.scrollHeight });
  }, [entries]);

  const execute = async () => {
    const command = line.trim();
    setLine("");
    setRecall(0);
    if (command === "") return;
    if (command === "clear") return setEntries([]);

    const id = (session.at(-1)?.id ?? 0) + 1;
    setEntries((current) => [...current, { id, line: command }].slice(-KEPT_ENTRIES));
    let output: { text: string; success: boolean };
    try {
      output = await request("console.run", { line: command });
    } catch (error) {
      output = { text: toBackendError(error).message, success: false };
    }
    setEntries((current) =>
      current.map((entry) => (entry.id === id ? { ...entry, output } : entry)),
    );
  };

  const onKeyDown = (event: KeyboardEvent) => {
    const lines = entries.map((entry) => entry.line);
    const step = event.key === "ArrowUp" ? 1 : event.key === "ArrowDown" ? -1 : 0;
    if (step === 0) return;
    event.preventDefault();
    const next = Math.max(0, Math.min(lines.length, recall + step));
    setRecall(next);
    setLine(next === 0 ? "" : (lines.at(-next) ?? ""));
  };

  return (
    // oxlint-disable-next-line jsx-a11y/no-static-element-interactions -- a larger click target for the input
    <div
      ref={scroller}
      className="data min-h-0 flex-1 cursor-text overflow-y-auto px-4 pb-2 leading-5"
      onClick={() => !window.getSelection()?.toString() && input.current?.focus()}
    >
      <div role="log" aria-label="Terminal output" className="select-text">
        {entries.map(({ id, line: command, output }) => (
          <div key={id} className="pb-2">
            <p>
              <Prompt />
              {command}
            </p>
            {output && (
              <pre
                className={`font-[inherit] whitespace-pre-wrap ${output.success ? "text-secondary" : "text-critical"}`}
              >
                {output.text}
              </pre>
            )}
          </div>
        ))}
      </div>
      <form
        className="flex"
        onSubmit={(event) => {
          event.preventDefault();
          void execute();
        }}
      >
        <Prompt />
        <input
          ref={input}
          data-autofocus
          aria-label="RustRaven command"
          placeholder={entries.length === 0 ? "help" : undefined}
          spellCheck={false}
          autoComplete="off"
          className="min-w-0 flex-1 bg-transparent outline-none placeholder:text-secondary placeholder:opacity-60"
          value={line}
          onChange={(event) => setLine(event.target.value)}
          onKeyDown={onKeyDown}
        />
      </form>
    </div>
  );
}

function Prompt() {
  return <span className="mr-2 text-accent">rustraven&gt;</span>;
}
