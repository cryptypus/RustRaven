import { Copy, Filter } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";

import { Menu, type MenuEntry } from "../components/Menu";
import type { LogLevel } from "../ipc/bindings/LogLevel";
import type { LogLine } from "../ipc/bindings/LogLine";
import { request, toBackendError } from "../ipc/client";
import { copy } from "../menus/copy";
import { formatTime, formatTimestamp } from "../utils/format";

const INTERVAL_MS = 1_000;
const KEPT_LINES = 2_000;
const LEVELS: LogLevel[] = ["error", "warn", "info", "debug", "trace"];

const LEVEL_STYLE: Record<LogLevel, string> = {
  error: "text-critical",
  warn: "text-medium",
  info: "text-secondary",
  debug: "text-secondary",
  trace: "text-secondary",
};

/** RustRaven's own log, updated while the panel is visible. */
export function Output({ tools }: { tools: HTMLElement | null }) {
  const [lines, setLines] = useState<LogLine[]>([]);
  const [error, setError] = useState<string>();
  const [filter, setFilter] = useState("");
  const [level, setLevel] = useState<LogLevel>("trace");
  const scroller = useRef<HTMLDivElement>(null);
  const follow = useRef(true);

  useEffect(() => {
    let last = 0;
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const poll = async () => {
      try {
        const added = await request("logs.read", { after: last });
        if (stopped) return;
        last = added.at(-1)?.sequence ?? last;
        if (added.length > 0) setLines((current) => [...current, ...added].slice(-KEPT_LINES));
        setError(undefined);
      } catch (cause) {
        if (!stopped) setError(toBackendError(cause).message);
      }
      if (!stopped) timer = setTimeout(() => void poll(), INTERVAL_MS);
    };
    void poll();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, []);

  const text = filter.trim().toLowerCase();
  const shown = lines.filter(
    (line) =>
      LEVELS.indexOf(line.level) <= LEVELS.indexOf(level) &&
      `${line.component} ${line.message}`.toLowerCase().includes(text),
  );

  const entries = (target: Element): MenuEntry[] => {
    const sequence = target.closest<HTMLElement>("[data-line]")?.dataset.line;
    const line = lines.find((candidate) => String(candidate.sequence) === sequence);
    if (!line) return [];
    const full = `${formatTimestamp(line.at)} ${line.level} ${line.component} ${line.message}`;
    return [
      { label: "Copy line", icon: Copy, run: () => copy(full, "line") },
      { label: "Copy message", icon: Copy, run: () => copy(line.message, "message") },
      "separator",
      {
        label: `Show only ${line.component}`,
        icon: Filter,
        run: () => setFilter(line.component),
      },
    ];
  };

  useEffect(() => {
    // Only follow new lines when the reader has not scrolled up.
    if (follow.current) scroller.current?.scrollTo({ top: scroller.current.scrollHeight });
    // oxlint-disable-next-line react/exhaustive-effect-dependencies -- runs when lines are added
  }, [shown.length]);

  return (
    <>
      {tools &&
        createPortal(
          <>
            <input
              type="search"
              aria-label="Filter output"
              placeholder="Filter"
              className="field h-6 w-40"
              value={filter}
              onChange={(event) => setFilter(event.target.value)}
            />
            <select
              aria-label="Lowest level shown"
              className="field h-6"
              value={level}
              onChange={(event) => setLevel(event.target.value as LogLevel)}
            >
              <option value="trace">All levels</option>
              <option value="info">Information and above</option>
              <option value="warn">Warnings and errors</option>
              <option value="error">Errors</option>
            </select>
          </>,
          tools,
        )}
      <Menu entries={entries}>
        <div
          ref={scroller}
          role="log"
          aria-label="Output"
          tabIndex={0}
          className="data min-h-0 flex-1 overflow-y-auto px-4 pb-2 leading-5 outline-none select-text"
          onScroll={({ currentTarget: { scrollTop, scrollHeight, clientHeight } }) => {
            follow.current = scrollHeight - scrollTop - clientHeight < 20;
          }}
        >
          {error && <p className="text-critical">{error}</p>}
          {shown.map((line) => (
            <p key={line.sequence} data-line={line.sequence} className="flex gap-3">
              <span className="flex-none text-secondary">{formatTime(line.at)}</span>
              <span className={`w-10 flex-none ${LEVEL_STYLE[line.level]}`}>{line.level}</span>
              <span className="w-16 flex-none truncate text-secondary">{line.component}</span>
              <span className="min-w-0 whitespace-pre-wrap wrap-anywhere">{line.message}</span>
            </p>
          ))}
          {!error && shown.length === 0 && lines.length > 0 && (
            <p className="text-secondary">No line matches</p>
          )}
        </div>
      </Menu>
    </>
  );
}
