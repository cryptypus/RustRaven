import { useVirtualizer } from "@tanstack/react-virtual";
import { ArrowDown, ArrowUp } from "lucide-react";
import { type KeyboardEvent, type ReactNode, useEffect, useMemo, useRef, useState } from "react";

import { useScrollMemory } from "../utils/scrollMemory";
import { Menu, type MenuEntry } from "./Menu";

const ROW_HEIGHT = 26;

export interface Column<T> {
  title: string;
  /** Width as in a CSS grid. */
  width: string;
  cell: (row: T) => ReactNode;
  /** Columns without it cannot be sorted. */
  sort?: (row: T) => string | number;
  numeric?: boolean;
  data?: boolean;
  /** The column that names the row. The others are quieter. */
  main?: boolean;
}

interface DataTableProps<T> {
  label: string;
  rows: T[];
  id: (row: T) => string;
  columns: Column<T>[];
  onOpen: (row: T) => void;
  /** `all` are the selected rows, or only `row` if it is not among them. */
  menu: (row: T, all: T[]) => MenuEntry[];
  /** Called when the last rows come into view. */
  onEnd?: () => void;
  /** Rows were added above, so what is on screen should stay where it is. */
  growsAtTop?: boolean;
  /** New rows appear below. The end stays in view if it was in view. */
  follow?: boolean;
  onSelect?: (row: T) => void;
  /** Lets the user select several rows, with Ctrl, Shift and Ctrl+A. */
  selection?: {
    ids: ReadonlySet<string>;
    onChange: (ids: ReadonlySet<string>) => void;
    /** The Delete key. */
    onDelete: () => void;
  };
  /** A colour that marks a row, as a CSS value. */
  mark?: (row: T) => string | undefined;
}

/** A virtualized table with sorting, keyboard control and context menus. */
export function DataTable<T>(props: DataTableProps<T>) {
  const { label, rows, id, columns, onOpen, menu, onEnd, growsAtTop = false } = props;
  const { follow = false, onSelect, mark, selection } = props;
  const [sort, setSort] = useState<{ column: number; descending: boolean }>();
  const [selected, setSelected] = useState<string>();
  const scroller = useRef<HTMLDivElement>(null);
  const remembered = useScrollMemory(`table:${label}`, scroller);
  const template = columns.map((column) => column.width).join(" ");

  const sorted = useMemo(() => {
    const value = sort && columns[sort.column]?.sort;
    if (!value) return rows;
    const direction = sort.descending ? -1 : 1;
    return rows.toSorted((a, b) => {
      const [x, y] = [value(a), value(b)];
      return x === y ? 0 : (x < y ? -1 : 1) * direction;
    });
  }, [rows, sort, columns]);

  // Where a range with Shift begins.
  const anchor = useRef<string>(undefined);
  const choose = (row: T, how: "only" | "toggle" | "range" = "only") => {
    const key = id(row);
    setSelected(key);
    onSelect?.(row);
    if (!selection) return;
    const from = sorted.findIndex((other) => id(other) === anchor.current);
    if (how === "range" && from >= 0) {
      const to = sorted.indexOf(row);
      const range = sorted.slice(Math.min(from, to), Math.max(from, to) + 1);
      selection.onChange(new Set(range.map(id)));
      return;
    }
    anchor.current = key;
    const next = new Set(how === "toggle" ? selection.ids : []);
    if (!next.delete(key)) next.add(key);
    selection.onChange(next);
  };
  const isSelected = (key: string) => (selection ? selection.ids.has(key) : key === selected);

  const virtualizer = useVirtualizer({
    count: sorted.length,
    getScrollElement: () => scroller.current,
    estimateSize: () => ROW_HEIGHT,
    initialOffset: remembered,
    overscan: 12,
  });
  const items = virtualizer.getVirtualItems();
  const last = items.at(-1)?.index ?? 0;
  useEffect(() => {
    if (last >= sorted.length - 1 && sorted.length > 0) onEnd?.();
  }, [last, sorted.length, onEnd]);

  const first = rows[0] && id(rows[0]);
  const previous = useRef({ first, count: rows.length });
  useEffect(() => {
    const before = previous.current;
    previous.current = { first, count: rows.length };
    const element = scroller.current;
    const added = rows.length - before.count;
    if (growsAtTop && element && element.scrollTop > 0 && first !== before.first && added > 0) {
      element.scrollTop += added * ROW_HEIGHT;
    }
  }, [first, rows.length, growsAtTop]);

  // Scrolling up to look at something stops following until the end is in view again.
  const atEnd = useRef(true);
  useEffect(() => {
    const element = scroller.current;
    if (follow && element && atEnd.current) element.scrollTop = element.scrollHeight;
  }, [follow, rows.length]);

  const onKeyDown = (event: KeyboardEvent) => {
    const index = sorted.findIndex((row) => id(row) === selected);
    const target = {
      ArrowDown: index + 1,
      ArrowUp: index - 1,
      PageDown: index + 20,
      PageUp: index - 20,
      Home: 0,
      End: sorted.length - 1,
    }[event.key];
    const row = sorted[index];
    if (target !== undefined) {
      const next = Math.max(0, Math.min(sorted.length - 1, target));
      const chosen = sorted[next];
      if (chosen) choose(chosen, event.shiftKey ? "range" : "only");
      virtualizer.scrollToIndex(next);
    } else if (event.key === "Enter" && row) onOpen(row);
    else if (selection && event.key === "a" && event.ctrlKey) {
      selection.onChange(new Set(sorted.map(id)));
    } else if (selection && event.key === "Escape" && selection.ids.size > 0) {
      selection.onChange(new Set());
    } else if (selection && event.key === "Delete" && selection.ids.size > 0) selection.onDelete();
    else return;
    event.preventDefault();
  };

  const entries = (target: Element) => {
    const wanted = target.closest<HTMLElement>("[data-row]")?.dataset.row ?? selected;
    const row = sorted.find((candidate) => id(candidate) === wanted);
    if (!row) return [];
    if (wanted !== undefined && selection?.ids.has(wanted)) {
      return menu(
        row,
        sorted.filter((other) => selection.ids.has(id(other))),
      );
    }
    if (selection) choose(row);
    else setSelected(wanted);
    return menu(row, [row]);
  };

  return (
    <Menu entries={entries}>
      {/* oxlint-disable-next-line jsx-a11y/no-noninteractive-element-interactions -- it handles keys for its rows */}
      <div
        ref={scroller}
        role="grid"
        aria-label={label}
        aria-rowcount={sorted.length}
        aria-multiselectable={selection !== undefined}
        tabIndex={0}
        className={`group min-h-0 min-w-0 flex-1 overflow-auto outline-none ${selection ? "select-none" : ""}`}
        onKeyDown={onKeyDown}
        onScroll={({ currentTarget: { scrollTop, scrollHeight, clientHeight } }) => {
          atEnd.current = scrollHeight - scrollTop - clientHeight < ROW_HEIGHT * 2;
        }}
      >
        <div className="min-w-fit">
          <div
            role="row"
            className="sticky top-0 z-10 grid h-7 items-center gap-x-4 bg-editor px-4 text-secondary"
            style={{ gridTemplateColumns: template }}
          >
            {columns.map((column, index) => {
              const active = sort?.column === index;
              const Arrow = active && sort.descending ? ArrowDown : ArrowUp;
              return (
                <span
                  key={column.title}
                  role="columnheader"
                  aria-sort={active ? (sort.descending ? "descending" : "ascending") : "none"}
                  className={column.numeric ? "text-right" : ""}
                >
                  {column.sort ? (
                    <button
                      type="button"
                      className={`inline-flex items-center gap-1 hover:text-primary ${active ? "text-primary" : ""}`}
                      onClick={() =>
                        setSort({
                          column: index,
                          descending: active ? !sort.descending : column.numeric === true,
                        })
                      }
                    >
                      {column.title}
                      {active && <Arrow size={12} />}
                    </button>
                  ) : (
                    column.title
                  )}
                </span>
              );
            })}
          </div>
          <div className="relative" style={{ height: virtualizer.getTotalSize() }}>
            {items.map((item) => {
              const row = sorted[item.index];
              if (!row) return null;
              const key = id(row);
              return (
                <div
                  key={key}
                  role="row"
                  aria-selected={isSelected(key)}
                  aria-rowindex={item.index + 1}
                  tabIndex={-1}
                  data-row={key}
                  className={`absolute inset-x-0 grid items-center gap-x-4 px-4 outline-none ${
                    isSelected(key) ? "bg-hover group-focus:bg-active" : "hover:bg-hover"
                  }`}
                  style={{
                    gridTemplateColumns: template,
                    height: ROW_HEIGHT,
                    transform: `translateY(${item.start}px)`,
                    boxShadow: mark?.(row) && `inset 3px 0 ${mark(row)}`,
                  }}
                  onClick={(event) =>
                    choose(row, event.shiftKey ? "range" : event.ctrlKey ? "toggle" : "only")
                  }
                  onDoubleClick={() => onOpen(row)}
                >
                  {columns.map((column) => (
                    <span
                      key={column.title}
                      role="gridcell"
                      className={`truncate ${column.numeric ? "text-right tabular-nums" : ""} ${
                        column.data ? "data" : ""
                      } ${column.main ? "" : "text-secondary"}`}
                    >
                      {column.cell(row)}
                    </span>
                  ))}
                </div>
              );
            })}
          </div>
        </div>
      </div>
    </Menu>
  );
}

interface ToolbarProps {
  children: ReactNode;
}

/** Controls above a table. */
export function Toolbar({ children }: ToolbarProps) {
  return (
    <div className="flex flex-none flex-wrap items-center gap-x-3 gap-y-2 px-4 py-2">
      {children}
    </div>
  );
}

interface PickProps<V extends string> {
  label: string;
  value: V;
  options: readonly (readonly [value: V, label: string])[];
  onChange: (value: V) => void;
}

export function Pick<V extends string>({ label, value, options, onChange }: PickProps<V>) {
  return (
    <select
      aria-label={label}
      className="field"
      value={value}
      onChange={(event) => onChange(event.target.value as V)}
    >
      {options.map(([option, text]) => (
        <option key={option} value={option}>
          {text}
        </option>
      ))}
    </select>
  );
}

interface FilterProps {
  label: string;
  placeholder: string;
  value: string;
  onChange: (value: string) => void;
}

export function FilterField({ label, placeholder, value, onChange }: FilterProps) {
  return (
    <input
      type="search"
      data-autofocus
      aria-label={label}
      placeholder={placeholder}
      spellCheck={false}
      className="field w-64 min-w-0"
      value={value}
      onChange={(event) => onChange(event.target.value)}
    />
  );
}
