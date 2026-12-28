import { type PointerEvent, useEffect, useRef, useState } from "react";

const HEIGHT = 96;
const time = new Intl.DateTimeFormat("en-CA", { timeStyle: "medium", hourCycle: "h23" });

export interface Series {
  name: string;
  color: string;
  values: (number | null)[];
}

interface LineChartProps {
  title: string;
  times: number[];
  series: Series[];
  /** The time shown, in milliseconds up to now. */
  range: number;
  /** Top of the scale. Without it, the largest value decides. */
  max?: number;
  format: (value: number) => string;
}

export function LineChart({ title, times, series, range, max, format }: LineChartProps) {
  const container = useRef<HTMLDivElement>(null);
  const [width, setWidth] = useState(400);
  const [pointed, setPointed] = useState<number>();
  useEffect(() => {
    const element = container.current;
    if (!element) return;
    const observer = new ResizeObserver(() => setWidth(element.clientWidth));
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const end = times.at(-1) ?? 0;
  const top =
    max ?? Math.max(1, ...series.flatMap(({ values }) => values.map((v) => v ?? 0))) * 1.1;
  const x = (at: number) => width - ((end - at) / range) * width;
  const y = (value: number) => HEIGHT - (Math.min(value, top) / top) * (HEIGHT - 4) - 2;
  const path = (values: (number | null)[]) => {
    let pen = "M";
    return values
      .map((value, i) => {
        if (value === null) {
          pen = "M";
          return "";
        }
        const part = `${pen}${x(times[i] ?? 0).toFixed(1)},${y(value).toFixed(1)}`;
        pen = "L";
        return part;
      })
      .join("");
  };
  const point = (event: PointerEvent) => {
    const at = event.clientX - event.currentTarget.getBoundingClientRect().left;
    let nearest = 0;
    times.forEach((moment, i) => {
      if (Math.abs(x(moment) - at) < Math.abs(x(times[nearest] ?? 0) - at)) nearest = i;
    });
    setPointed(nearest);
  };
  const index = pointed !== undefined && pointed < times.length ? pointed : times.length - 1;
  const showing = pointed !== undefined && times[index] !== undefined;

  return (
    <section aria-label={title} className="min-w-0">
      <header className="mb-1 flex items-baseline gap-3">
        <h2 className="font-semibold">{title}</h2>
        <span className="ml-auto flex gap-3 tabular-nums">
          {series.map(({ name, color, values }) => {
            const value = values[index];
            return (
              <span key={name} className="flex items-center gap-1.5">
                {series.length > 1 && (
                  <>
                    <span className="h-0.5 w-3" style={{ background: color }} />
                    <span className="text-secondary">{name}</span>
                  </>
                )}
                {value === null || value === undefined ? "Not available" : format(value)}
              </span>
            );
          })}
        </span>
      </header>
      <div
        ref={container}
        className="relative border-b border-border"
        onPointerMove={point}
        onPointerLeave={() => setPointed(undefined)}
      >
        <svg width="100%" height={HEIGHT} aria-hidden>
          <line x1="0" x2="100%" y1={HEIGHT / 2} y2={HEIGHT / 2} stroke="var(--border)" />
          {series.map(({ name, color, values }) => (
            <path
              key={name}
              d={path(values)}
              fill="none"
              stroke={color}
              strokeWidth="2"
              strokeLinejoin="round"
            />
          ))}
          {showing && (
            <line
              x1={x(times[index] ?? 0)}
              x2={x(times[index] ?? 0)}
              y1="0"
              y2={HEIGHT}
              stroke="var(--text-secondary)"
            />
          )}
        </svg>
      </div>
      <footer className="flex justify-between text-xs text-secondary tabular-nums">
        <span>{range / 60_000} min ago</span>
        <span>{showing ? time.format(times[index]) : "Now"}</span>
      </footer>
    </section>
  );
}
