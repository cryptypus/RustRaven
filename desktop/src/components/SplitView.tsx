import { type ReactNode, useEffect, useRef, useState } from "react";
import { create } from "zustand";

import { Sash } from "./Sash";

/** Share of the second part, by name, remembered while RustRaven runs. */
const useShares = create<Record<string, number>>()(() => ({}));

/** Below this width, parts beside each other would be too narrow. */
const NARROW = 860;

interface SplitViewProps {
  name: string;
  first: ReactNode;
  /** Nothing shows only the first part. */
  second: ReactNode;
  /** Beside each other if there is room, otherwise below each other. */
  beside?: boolean;
  share?: number;
}

/** Two parts with a border that can be dragged. */
export function SplitView({ name, first, second, beside = false, share = 0.45 }: SplitViewProps) {
  const current = useShares((state) => state[name]) ?? share;
  const container = useRef<HTMLDivElement>(null);
  const [wide, setWide] = useState(true);
  useEffect(() => {
    const element = container.current;
    if (!element || !beside) return;
    const observer = new ResizeObserver(() => setWide(element.clientWidth >= NARROW));
    observer.observe(element);
    return () => observer.disconnect();
  }, [beside]);
  const row = beside && wide;
  const move = (delta: number) => {
    const { clientWidth = 1, clientHeight = 1 } = container.current ?? {};
    // One drag calls this many times with the function of its first moment, so the share
    // has to come from the store.
    useShares.setState((shares) => {
      const moved = (shares[name] ?? share) - delta / (row ? clientWidth : clientHeight);
      return { [name]: Math.min(0.85, Math.max(0.15, moved)) };
    });
  };
  return (
    <div ref={container} className={`flex min-h-0 min-w-0 flex-1 ${row ? "" : "flex-col"}`}>
      <div className="flex min-h-0 min-w-0 flex-1 flex-col">{first}</div>
      {second && (
        <div
          className={`relative min-h-0 min-w-0 flex-none border-border ${row ? "border-l" : "border-t"}`}
          style={{ [row ? "width" : "height"]: `${current * 100}%` }}
        >
          <Sash
            label="Resize"
            direction={row ? "row" : "column"}
            className={row ? "-left-0.5" : "-top-0.5"}
            onMove={move}
          />
          {second}
        </div>
      )}
    </div>
  );
}
