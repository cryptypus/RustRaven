import { useState } from "react";

const SLOTS = 5;

export interface Part {
  name: string;
  value: number;
  /** Not one of the compared things, such as free space. */
  rest?: "used" | "free";
}

interface DonutProps {
  title: string;
  parts: Part[];
  format: (value: number) => string;
  /** What the middle says while nothing is pointed at. */
  center: { value: string; label: string };
  onChoose?: (name: string) => void;
  /** Smaller, for a few parts. */
  compact?: boolean;
}

/** The largest parts, with everything else in one. */
export function largest(totals: Map<string, number>, other = "Other"): Part[] {
  const sorted = [...totals].filter(([, value]) => value > 0).toSorted((a, b) => b[1] - a[1]);
  const rest = sorted.slice(SLOTS).reduce((sum, [, value]) => sum + value, 0);
  const parts: Part[] = sorted.slice(0, SLOTS).map(([name, value]) => ({ name, value }));
  return rest > 0 ? [...parts, { name: other, value: rest, rest: "used" }] : parts;
}

/** Keeps the colour of everything that is still shown, and gives free ones to the rest. */
export function assignSlots(before: Map<string, number>, names: string[]): Map<string, number> {
  const slots = new Map([...before].filter(([name]) => names.includes(name)));
  for (const name of names) {
    if (slots.has(name)) continue;
    const taken = new Set(slots.values());
    let free = 0;
    while (taken.has(free)) free += 1;
    slots.set(name, free);
  }
  return slots;
}

/** A pie chart with its values beside it. */
export function Donut({ title, parts, format, center, onChoose, compact = false }: DonutProps) {
  const [pointed, setPointed] = useState<string>();
  const [known, setKnown] = useState(new Map<string, number>());
  const names = parts.filter(({ rest }) => !rest).map(({ name }) => name);
  const same = names.length === known.size && names.every((name) => known.has(name));
  const slots = same ? known : assignSlots(known, names);
  if (!same) setKnown(slots);

  const total = parts.reduce((sum, { value }) => sum + value, 0) || 1;
  const color = ({ name, rest }: Part) =>
    rest === "free"
      ? "var(--active)"
      : rest
        ? "var(--control-border)"
        : `var(--series-${slots.get(name)})`;
  // Drawn by colour and not by size, so that parts grow and shrink without changing places.
  const order = (part: Part) => (part.rest === "free" ? 99 : part.rest ? 98 : slots.get(part.name));
  const ordered = parts.toSorted((a, b) => (order(a) ?? 0) - (order(b) ?? 0));
  const slices = ordered.map((part, index) => ({
    part,
    share: (part.value / total) * 100,
    start: (ordered.slice(0, index).reduce((sum, { value }) => sum + value, 0) / total) * 100,
  }));
  const active = parts.find(({ name }) => name === pointed);

  return (
    <section aria-label={title} className="min-w-0">
      <h2 className="mb-2 font-semibold">{title}</h2>
      <div className="flex items-center gap-5">
        <div className={`relative flex-none ${compact ? "size-24" : "size-36"}`}>
          <svg viewBox="0 0 100 100" className="size-full -rotate-90" aria-hidden>
            {slices.map(({ part, share, start: from }) => (
              <circle
                key={part.name}
                className="slice"
                cx="50"
                cy="50"
                r="40"
                fill="none"
                pathLength="100"
                stroke={color(part)}
                strokeWidth={part.name === pointed ? 15 : 12}
                strokeDasharray={`${Math.max(0, share - (share > 1.5 ? 0.7 : 0))} 100`}
                strokeDashoffset={-from}
                opacity={active && part.name !== pointed ? 0.35 : 1}
                onPointerEnter={() => setPointed(part.name)}
                onPointerLeave={() => setPointed(undefined)}
              />
            ))}
          </svg>
          <div className="pointer-events-none absolute inset-0 grid place-content-center px-4 text-center">
            <span className="text-[15px] leading-5 font-semibold tabular-nums">
              {active ? format(active.value) : center.value}
            </span>
            <span className="truncate text-xs text-secondary">{active?.name ?? center.label}</span>
          </div>
        </div>
        <ul className="min-w-0 flex-1">
          {parts.map((part) => (
            <li key={part.name}>
              <button
                type="button"
                disabled={part.rest !== undefined || !onChoose}
                className="flex w-full items-center gap-2 rounded-[3px] px-1 py-0.5 text-left enabled:hover:bg-hover"
                onClick={() => onChoose?.(part.name)}
                onPointerEnter={() => setPointed(part.name)}
                onPointerLeave={() => setPointed(undefined)}
                onFocus={() => setPointed(part.name)}
                onBlur={() => setPointed(undefined)}
              >
                <span
                  className="size-2.5 flex-none rounded-[2px]"
                  style={{ background: color(part) }}
                />
                <span className="min-w-0 flex-1 truncate" title={part.name}>
                  {part.name}
                </span>
                <span className="text-secondary tabular-nums">{format(part.value)}</span>
              </button>
            </li>
          ))}
        </ul>
      </div>
    </section>
  );
}
