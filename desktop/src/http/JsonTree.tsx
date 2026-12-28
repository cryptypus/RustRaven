import { ChevronRight } from "lucide-react";
import { useState } from "react";

/** More entries of one list than this are shown on request, because each is a line. */
const SHOWN = 200;

/** JSON as a tree whose branches open and close. */
export function JsonTree({ value }: { value: unknown }) {
  return (
    <div className="data px-2 pb-2 leading-5 select-text">
      <Node value={value} depth={0} />
    </div>
  );
}

function Value({ value }: { value: unknown }) {
  if (typeof value === "string") return <span className="wrap-anywhere text-medium">{value}</span>;
  if (typeof value === "number") return <span className="text-low">{value}</span>;
  return <span className="text-high">{String(value)}</span>;
}

function Node({ name, value, depth }: { name?: string; value: unknown; depth: number }) {
  const [open, setOpen] = useState(depth < 2);
  const [limit, setLimit] = useState(SHOWN);
  const label = name !== undefined && <span className="text-accent">{name}</span>;
  if (typeof value !== "object" || value === null) {
    return (
      <div className="flex gap-2 pl-5 hover:bg-hover">
        {label}
        <Value value={value} />
      </div>
    );
  }
  const entries = Object.entries(value);
  const count = Array.isArray(value) ? `[${entries.length}]` : `{${entries.length}}`;
  return (
    <div>
      <button
        type="button"
        aria-expanded={open}
        className="flex w-full items-center gap-1 text-left hover:bg-hover"
        onClick={() => setOpen(!open)}
      >
        <ChevronRight
          size={14}
          className={`flex-none text-secondary transition-transform ${open ? "rotate-90" : ""}`}
        />
        {label}
        <span className="text-secondary">{count}</span>
      </button>
      {open && (
        <div className="ml-1.5 border-l border-border pl-2">
          {entries.slice(0, limit).map(([key, child]) => (
            <Node key={key} name={key} value={child} depth={depth + 1} />
          ))}
          {entries.length > limit && (
            <button
              type="button"
              className="pl-5 text-secondary hover:text-primary"
              onClick={() => setLimit(limit * 5)}
            >
              Show more of {entries.length}
            </button>
          )}
        </div>
      )}
    </div>
  );
}
