import { useVirtualizer } from "@tanstack/react-virtual";
import { ChevronRight, type LucideIcon } from "lucide-react";
import { type KeyboardEvent, type MouseEvent, useRef, useState } from "react";

import type { ImagePath } from "../ipc/bindings/ImagePath";
import { copy, isCopyRow } from "../menus/copy";
import { type How, howOf, select, type Selection } from "../utils/multiSelect";
import { useScrollMemory } from "../utils/scrollMemory";
import { Menu, type MenuEntry } from "./Menu";
import { ProgramIcon } from "./ProgramIcon";

const ROW_HEIGHT = 24;
/** Headings have space above them. */
const HEADING_HEIGHT = 34;

export interface TreeRow {
  id: string;
  /** Starts at 0. */
  depth: number;
  label: string;
  detail?: string;
  /** The label is kept whole and the detail shortened, where usually it is the reverse. */
  keepLabel?: boolean;
  icon?: LucideIcon;
  /** Shows this program's own icon instead. */
  program?: ImagePath;
  /** `undefined` when the row has nothing below it. */
  expanded?: boolean;
  /** A heading that groups the rows below it. */
  heading?: boolean;
  /** Shown as current, for example the workspace in use. */
  current?: boolean;
}

interface TreeProps {
  label: string;
  rows: TreeRow[];
  onOpen: (row: TreeRow) => void;
  onToggle: (row: TreeRow) => void;
  /** `all` are the selected rows, or only `row` if it is not among them. */
  menu: (row: TreeRow, all: TreeRow[]) => MenuEntry[];
  /** Lets the user select several of these rows, with Ctrl, Shift and Ctrl+A. */
  selectable?: (row: TreeRow) => boolean;
  /** The Delete key, with the selected rows. */
  onDelete?: (rows: TreeRow[]) => void;
}

/** A virtualized tree with keyboard navigation and context menus. */
export function Tree({ label, rows, onOpen, onToggle, menu, selectable, onDelete }: TreeProps) {
  const scroller = useRef<HTMLDivElement>(null);
  const [selected, setSelected] = useState<string>();
  const [marks, setMarks] = useState<Selection<string>>({ ids: new Set(), anchor: undefined });
  const many = rows.filter((row) => selectable?.(row));
  const marked = many.filter(({ id }) => marks.ids.has(id));
  /** Moves the focus and changes which rows are selected. */
  const choose = (row: TreeRow, how: How = "only") => {
    setSelected(row.id);
    if (selectable?.(row)) {
      const order = many.map(({ id }) => id);
      setMarks((before) => select(before, order, row.id, how));
    } else if (how === "only") setMarks({ ids: new Set(), anchor: undefined });
  };
  const remembered = useScrollMemory(`tree:${label}`, scroller);
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scroller.current,
    estimateSize: (index) => (rows[index]?.heading ? HEADING_HEIGHT : ROW_HEIGHT),
    getItemKey: (index) => rows[index]?.id ?? index,
    initialOffset: remembered,
    overscan: 10,
  });

  /** Without anything to expand, the column for arrows would be empty space. */
  const flat = rows.every((row) => row.expanded === undefined);

  const activate = (row: TreeRow) => (row.expanded === undefined ? onOpen(row) : onToggle(row));

  const onKeyDown = (event: KeyboardEvent) => {
    const index = rows.findIndex((row) => row.id === selected);
    const row = rows[index];
    const go = (target: number) => {
      const next = rows[Math.max(0, Math.min(rows.length - 1, target))];
      if (!next) return;
      choose(next, event.shiftKey ? "range" : "only");
      virtualizer.scrollToIndex(rows.indexOf(next));
    };
    if (row && isCopyRow(event)) {
      event.preventDefault();
      copy(row.label, row.label);
      return;
    }
    switch (event.key) {
      case "ArrowDown":
        go(index + 1);
        break;
      case "ArrowUp":
        go(index - 1);
        break;
      case "Home":
        go(0);
        break;
      case "End":
        go(rows.length - 1);
        break;
      case "ArrowRight":
        if (row?.expanded === false) onToggle(row);
        else go(index + 1);
        break;
      case "ArrowLeft":
        if (row?.expanded) onToggle(row);
        else if (row) go(rows.findLastIndex((r, i) => i < index && r.depth < row.depth));
        break;
      case "Enter":
        if (row) onOpen(row);
        break;
      case "a":
        if (!event.ctrlKey || many.length === 0) return;
        setMarks({ ids: new Set(many.map(({ id }) => id)), anchor: many[0]?.id });
        break;
      case "Escape":
        if (marked.length === 0) return;
        setMarks({ ids: new Set(), anchor: undefined });
        break;
      case "Delete":
        if (marked.length === 0 || !onDelete) return;
        onDelete(marked);
        break;
      case " ":
        if (row) activate(row);
        break;
      default:
        return;
    }
    event.preventDefault();
  };

  const entries = (target: Element) => {
    // The keyboard's menu key targets the tree itself, which means the selected row.
    const id = target.closest<HTMLElement>("[data-row]")?.dataset.row ?? selected;
    const row = rows.find((candidate) => candidate.id === id);
    if (!row) return [];
    if (marks.ids.has(row.id) && marked.length > 1) return menu(row, marked);
    choose(row);
    return menu(row, [row]);
  };

  return (
    <Menu entries={entries}>
      <div
        ref={scroller}
        role="tree"
        aria-label={label}
        aria-multiselectable={selectable !== undefined}
        aria-activedescendant={selected && rowElementId(label, selected)}
        tabIndex={0}
        data-autofocus
        className="group min-h-0 flex-1 overflow-y-auto outline-none"
        onKeyDown={onKeyDown}
        onFocus={() => setSelected((current) => current ?? rows[0]?.id)}
      >
        <div className="relative" style={{ height: virtualizer.getTotalSize() }}>
          {virtualizer.getVirtualItems().map((item) => {
            const row = rows[item.index];
            if (!row) return null;
            return (
              <Row
                key={row.id}
                id={rowElementId(label, row.id)}
                row={row}
                top={item.start}
                selected={row.id === selected || marks.ids.has(row.id)}
                flat={flat}
                onClick={(event) => {
                  const how = selectable?.(row) ? howOf(event) : "only";
                  choose(row, how);
                  // Selecting several is about them, not about opening one.
                  if (how !== "only") return;
                  if (row.heading) onToggle(row);
                  else onOpen(row);
                }}
                onToggle={() => onToggle(row)}
              />
            );
          })}
        </div>
      </div>
    </Menu>
  );
}

function rowElementId(tree: string, row: string): string {
  return `${tree}-${row}`.replaceAll(/\s/g, "-");
}

interface RowProps {
  id: string;
  row: TreeRow;
  top: number;
  selected: boolean;
  flat: boolean;
  onClick: (event: MouseEvent) => void;
  onToggle: () => void;
}

function Row({ id, row, top, selected, flat, onClick, onToggle }: RowProps) {
  const Icon = row.icon;
  return (
    <div
      id={id}
      role="treeitem"
      aria-level={row.depth + 1}
      aria-selected={selected}
      aria-expanded={row.expanded}
      tabIndex={-1}
      data-row={row.id}
      className={`absolute inset-x-0 flex h-6 items-center gap-1.5 pr-3 whitespace-nowrap ${
        selected ? "bg-hover group-focus:bg-active" : "hover:bg-hover"
      } ${row.heading ? "mt-2.5 text-secondary" : ""}`}
      title={row.label}
      style={{ transform: `translateY(${top}px)`, paddingLeft: flat ? 12 : 8 + row.depth * 12 }}
      onClick={(event) => {
        const onArrow = (event.target as Element).closest("[data-arrow]") !== null;
        if (onArrow && row.expanded !== undefined) onToggle();
        else onClick(event);
      }}
    >
      {!flat && (
        <span data-arrow className="grid size-4 flex-none place-items-center text-secondary">
          {row.expanded !== undefined && (
            <ChevronRight
              size={14}
              className={`transition-transform duration-100 ${row.expanded ? "rotate-90" : ""}`}
            />
          )}
        </span>
      )}
      {row.program && <ProgramIcon path={row.program} />}
      {Icon && (
        <Icon size={15} className={`flex-none ${row.current ? "text-accent" : "text-secondary"}`} />
      )}
      <span
        className={`truncate ${row.keepLabel ? "flex-none max-w-[70%]" : ""} ${row.current ? "text-accent" : ""}`}
      >
        {row.label}
      </span>
      {row.detail && (
        <span
          className={`data ml-auto pl-2 text-secondary ${row.keepLabel ? "min-w-0 truncate" : ""}`}
        >
          {row.detail}
        </span>
      )}
    </div>
  );
}
