import { useVirtualizer } from "@tanstack/react-virtual";
import {
  ArrowDown,
  ArrowUp,
  ChevronRight,
  ExternalLink,
  History,
  List,
  ListTree,
  type LucideIcon,
  PanelRight,
  X,
} from "lucide-react";
import { type KeyboardEvent, useMemo, useRef } from "react";

import { Hint } from "../components/Hint";
import { Menu } from "../components/Menu";
import { ProgramIcon } from "../components/ProgramIcon";
import type { ProcessInfo } from "../ipc/bindings/ProcessInfo";
import { copy, isCopyRow } from "../menus/copy";
import { processMenu } from "../menus/processMenu";
import { openProcess } from "../stores/navigation";
import { useProcesses } from "../stores/processes";
import { useProcessView } from "../stores/processView";
import { formatBytes, formatCount, formatStarted } from "../utils/format";
import { useScrollMemory } from "../utils/scrollMemory";
import { arrange, pathText, type ProcessRow, type SortColumn } from "./arrange";
import { EndedList } from "./EndedList";
import { ProcessDetails } from "./ProcessDetails";

const ROW_HEIGHT = 26;

interface Column {
  id: SortColumn;
  title: string;
  /** Numbers are right-aligned and sort from the largest first. */
  numeric?: boolean;
  data?: boolean;
  text: (process: ProcessInfo) => string;
}

const COLUMNS: Column[] = [
  { id: "name", title: "Name", text: ({ name }) => name },
  { id: "pid", title: "ID", numeric: true, data: true, text: ({ key }) => String(key.pid) },
  {
    id: "cpu",
    title: "CPU",
    numeric: true,
    text: ({ cpu_percent }) => (cpu_percent === null ? "" : cpuText(cpu_percent)),
  },
  {
    id: "memory",
    title: "Memory",
    numeric: true,
    text: ({ memory_bytes }) => formatBytes(memory_bytes),
  },
  {
    id: "started",
    title: "Started",
    data: true,
    text: ({ created_at }) => (created_at === null ? "" : formatStarted(created_at)),
  },
  { id: "path", title: "Path", text: pathText },
];

const TEMPLATE = "minmax(13rem, 2fr) 3.5rem 3.5rem 5rem 5.5rem minmax(12rem, 3fr)";

/** Most processes do nothing most of the time, so only real use is written out. */
function cpuText(percent: number): string {
  return percent < 0.05 ? "" : `${percent.toFixed(1)}%`;
}

export default function ProcessesEditor() {
  const { data: processes, error } = useProcesses();
  const { mode, filter, sort, collapsed, selected, details, toggleCollapsed } = useProcessView();
  const rows = useMemo(
    () => arrange(processes ?? [], { mode, filter, sort, collapsed }),
    [processes, mode, filter, sort, collapsed],
  );
  if (!processes) return error ? <p className="p-7 text-critical">{error.message}</p> : null;

  const shown = rows.filter((row) => !row.context).length;
  const chosen = rows.find((row) => row.id === selected)?.process;
  return (
    <div className="@container flex h-full flex-col">
      <div className="flex flex-none items-center gap-3 px-4 py-2">
        <input
          type="search"
          data-autofocus
          aria-label="Filter processes"
          placeholder="Filter by name, path or ID"
          spellCheck={false}
          className="field w-64 min-w-0"
          value={filter}
          onChange={(event) => useProcessView.setState({ filter: event.target.value })}
        />
        <output className="truncate text-secondary">
          {mode === "ended"
            ? "Ended earlier"
            : filter.trim() === ""
              ? `${formatCount(processes.length)} processes`
              : `${formatCount(shown)} of ${formatCount(processes.length)} processes`}
        </output>
        {error && <span className="truncate text-critical">{error.message}</span>}
        <div className="ml-auto flex">
          <Toggle
            label="List"
            icon={List}
            pressed={mode === "list"}
            onClick={() => useProcessView.setState({ mode: "list" })}
          />
          <Toggle
            label="Tree"
            icon={ListTree}
            pressed={mode === "tree"}
            onClick={() => useProcessView.setState({ mode: "tree" })}
          />
          <Toggle
            label="Ended"
            icon={History}
            pressed={mode === "ended"}
            onClick={() => useProcessView.setState({ mode: "ended" })}
          />
          <span className="hidden @4xl:block">
            <Toggle
              label="Details"
              icon={PanelRight}
              pressed={details}
              onClick={() => useProcessView.setState({ details: !details })}
            />
          </span>
        </div>
      </div>
      <div className="flex min-h-0 flex-1">
        {mode === "ended" ? (
          <EndedList filter={filter} />
        ) : (
          <Table rows={rows} onToggle={toggleCollapsed} />
        )}
        {details && chosen && mode !== "ended" && (
          <aside
            aria-label="Process details"
            className="hidden w-80 flex-none [--label-width:5rem] space-y-6 overflow-y-auto border-l border-border px-5 py-4 @4xl:block"
          >
            <ProcessDetails
              process={chosen}
              processes={processes}
              actions={
                <div className="flex">
                  <Hint text="Open in its own tab">
                    <button
                      type="button"
                      aria-label="Open in its own tab"
                      className="icon-button"
                      onClick={() => openProcess(chosen)}
                    >
                      <ExternalLink size={15} />
                    </button>
                  </Hint>
                  <Hint text="Close details">
                    <button
                      type="button"
                      aria-label="Close details"
                      className="icon-button"
                      onClick={() => useProcessView.setState({ selected: undefined })}
                    >
                      <X size={15} />
                    </button>
                  </Hint>
                </div>
              }
            />
          </aside>
        )}
      </div>
    </div>
  );
}

interface ToggleProps {
  label: string;
  icon: LucideIcon;
  pressed: boolean;
  onClick: () => void;
}

function Toggle({ label, icon: Icon, pressed, onClick }: ToggleProps) {
  return (
    <Hint text={label}>
      <button
        type="button"
        aria-label={label}
        aria-pressed={pressed}
        className={`icon-button size-7 ${pressed ? "text-accent hover:text-accent" : ""}`}
        onClick={onClick}
      >
        <Icon size={16} />
      </button>
    </Hint>
  );
}

function Table({ rows, onToggle }: { rows: ProcessRow[]; onToggle: (id: string) => void }) {
  const { mode, sort, selected } = useProcessView();
  const scroller = useRef<HTMLDivElement>(null);
  const remembered = useScrollMemory("processes", scroller);
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scroller.current,
    estimateSize: () => ROW_HEIGHT,
    initialOffset: remembered,
    overscan: 12,
  });

  const select = (id: string | undefined) => useProcessView.setState({ selected: id });

  const onKeyDown = (event: KeyboardEvent) => {
    const index = rows.findIndex((row) => row.id === selected);
    const row = rows[index];
    if (row && isCopyRow(event)) {
      const { process } = row;
      event.preventDefault();
      // Tabs put the values into separate cells when pasted into a spreadsheet.
      copy([process.name, process.key.pid, pathText(process)].join("\t"), process.name);
      return;
    }
    const last = rows.length - 1;
    const target = {
      ArrowDown: index + 1,
      ArrowUp: index - 1,
      PageDown: index + 20,
      PageUp: index - 20,
      Home: 0,
      End: last,
    }[event.key];
    if (target !== undefined) {
      const next = Math.max(0, Math.min(last, target));
      select(rows[next]?.id);
      virtualizer.scrollToIndex(next);
    } else if (event.key === "Enter" && row) {
      openProcess(row.process);
    } else if (event.key === "ArrowRight" && row?.expanded === false) {
      onToggle(row.id);
    } else if (event.key === "ArrowLeft" && row?.expanded) {
      onToggle(row.id);
    } else {
      return;
    }
    event.preventDefault();
  };

  const entries = (target: Element) => {
    // The keyboard's menu key targets the table itself, which means the selected row.
    const id = target.closest<HTMLElement>("[data-row]")?.dataset.row ?? selected;
    const row = rows.find((candidate) => candidate.id === id);
    if (!row) return [];
    select(row.id);
    return processMenu(row.process);
  };

  return (
    <Menu entries={entries}>
      {/* oxlint-disable-next-line jsx-a11y/no-static-element-interactions -- it has a role */}
      <div
        ref={scroller}
        role={mode === "tree" ? "treegrid" : "grid"}
        aria-label="Processes"
        aria-rowcount={rows.length}
        tabIndex={0}
        className="group min-h-0 min-w-0 flex-1 overflow-auto outline-none"
        onKeyDown={onKeyDown}
      >
        <div className="min-w-fit">
          <div
            role="row"
            className="sticky top-0 z-10 grid h-7 items-center gap-x-4 bg-editor px-4 text-secondary"
            style={{ gridTemplateColumns: TEMPLATE }}
          >
            {COLUMNS.map((column) => (
              <Header key={column.id} column={column} sort={sort} />
            ))}
          </div>
          <div className="relative" style={{ height: virtualizer.getTotalSize() }}>
            {virtualizer.getVirtualItems().map((item) => {
              const row = rows[item.index];
              if (!row) return null;
              return (
                <div
                  key={row.id}
                  role="row"
                  aria-selected={row.id === selected}
                  aria-rowindex={item.index + 1}
                  aria-level={mode === "tree" ? row.depth + 1 : undefined}
                  aria-expanded={row.expanded}
                  tabIndex={-1}
                  data-row={row.id}
                  className={`absolute inset-x-0 grid items-center gap-x-4 px-4 outline-none ${
                    row.id === selected ? "bg-hover group-focus:bg-active" : "hover:bg-hover"
                  } ${row.context ? "opacity-60" : ""}`}
                  style={{
                    gridTemplateColumns: TEMPLATE,
                    height: ROW_HEIGHT,
                    transform: `translateY(${item.start}px)`,
                  }}
                  onClick={(event) => {
                    const arrow = (event.target as Element).closest("[data-arrow]");
                    if (arrow && row.expanded !== undefined) onToggle(row.id);
                    else select(row.id);
                  }}
                  onDoubleClick={() => openProcess(row.process)}
                >
                  {COLUMNS.map((column) =>
                    column.id === "name" ? (
                      <Name key={column.id} row={row} tree={mode === "tree"} />
                    ) : (
                      <span
                        key={column.id}
                        role="gridcell"
                        className={`truncate text-secondary ${
                          column.numeric ? "text-right tabular-nums" : ""
                        } ${column.data ? "data" : ""}`}
                      >
                        {column.text(row.process)}
                      </span>
                    ),
                  )}
                </div>
              );
            })}
          </div>
        </div>
      </div>
    </Menu>
  );
}

function Name({ row, tree }: { row: ProcessRow; tree: boolean }) {
  return (
    <span
      role="gridcell"
      className="flex min-w-0 items-center gap-1.5"
      style={{ paddingLeft: row.depth * 14 }}
      title={row.process.name}
    >
      {tree && (
        <span data-arrow className="grid size-4 flex-none place-items-center text-secondary">
          {row.expanded !== undefined && (
            <ChevronRight size={14} className={row.expanded ? "rotate-90" : ""} />
          )}
        </span>
      )}
      <ProgramIcon path={row.process.path} />
      <span className="truncate">{row.process.name}</span>
    </span>
  );
}

interface HeaderProps {
  column: Column;
  sort: { column: SortColumn; descending: boolean };
}

function Header({ column, sort }: HeaderProps) {
  const active = sort.column === column.id;
  const Arrow = sort.descending ? ArrowDown : ArrowUp;
  const onClick = () =>
    useProcessView.setState({
      sort: {
        column: column.id,
        descending: active ? !sort.descending : column.numeric === true,
      },
    });
  return (
    <span
      role="columnheader"
      aria-sort={active ? (sort.descending ? "descending" : "ascending") : "none"}
      className={column.numeric ? "text-right" : ""}
    >
      <button
        type="button"
        className={`inline-flex items-center gap-1 hover:text-primary ${active ? "text-primary" : ""}`}
        onClick={onClick}
      >
        {column.title}
        {active && <Arrow size={12} />}
      </button>
    </span>
  );
}
