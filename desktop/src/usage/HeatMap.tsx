import { useState } from "react";

export interface HeatRow {
  name: string;
  /** `null` where nothing was measured. */
  cells: { label: string; value: number | null }[];
}

interface HeatMapProps {
  title: string;
  rows: HeatRow[];
  /** Below the columns, evenly spread. */
  axis: string[];
  /** The value with the strongest colour. */
  max: number;
  format: (value: number) => string;
  hint: string;
}

/** One colour that gets stronger. Values spread widely, so the scale is not even. */
export function heat(value: number, max: number): string {
  if (value <= 0 || max <= 0) return "var(--active)";
  const share = Math.sqrt(Math.min(1, value / max));
  return `color-mix(in srgb, var(--accent) ${Math.round(15 + share * 85)}%, var(--editor))`;
}

export function HeatMap({ title, rows, axis, max, format, hint }: HeatMapProps) {
  const [pointed, setPointed] = useState<string>();
  return (
    <div>
      <p className="mb-2 truncate text-secondary tabular-nums" aria-live="off">
        {pointed ?? hint}
      </p>
      <div role="table" aria-label={title} onPointerLeave={() => setPointed(undefined)}>
        {rows.map(({ name, cells }) => (
          <div key={name} role="row" className="flex items-center gap-3">
            <span role="rowheader" className="w-32 flex-none truncate text-secondary" title={name}>
              {name}
            </span>
            <div className="flex h-5 min-w-0 flex-1 gap-px py-px">
              {cells.map(({ label, value }) => {
                const text = value === null ? "not measured" : format(value);
                return (
                  <span
                    key={label}
                    role="cell"
                    aria-label={`${label}: ${text}`}
                    className="cell min-w-0 flex-1 rounded-[2px] hover:outline hover:outline-primary"
                    style={value === null ? undefined : { backgroundColor: heat(value, max) }}
                    onPointerEnter={() => setPointed(`${name}, ${label}: ${text}`)}
                  />
                );
              })}
            </div>
          </div>
        ))}
      </div>
      <div className="mt-1 ml-35 flex justify-between text-xs text-secondary tabular-nums">
        {axis.map((label) => (
          <span key={label}>{label}</span>
        ))}
      </div>
    </div>
  );
}
