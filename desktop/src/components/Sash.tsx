import type { KeyboardEvent, PointerEvent } from "react";

import type { Direction } from "../layout/editors";

const KEY_STEP = 20;

interface SashProps {
  label: string;
  /** The direction in which the separated areas are laid out. */
  direction: Direction;
  className?: string;
  /** Called with the pointer's distance in pixels since the previous call. */
  onMove: (delta: number) => void;
}

/** A draggable border between two areas. Arrow keys work when it has focus. */
export function Sash({ label, direction, className = "", onMove }: SashProps) {
  const horizontal = direction === "row";

  const onPointerDown = (down: PointerEvent<HTMLDivElement>) => {
    const sash = down.currentTarget;
    let last = horizontal ? down.clientX : down.clientY;
    sash.setPointerCapture(down.pointerId);
    const move = (event: globalThis.PointerEvent) => {
      const position = horizontal ? event.clientX : event.clientY;
      onMove(position - last);
      last = position;
    };
    sash.addEventListener("pointermove", move);
    sash.addEventListener(
      "lostpointercapture",
      () => sash.removeEventListener("pointermove", move),
      { once: true },
    );
  };

  const onKeyDown = (event: KeyboardEvent) => {
    const [less, more] = horizontal ? ["ArrowLeft", "ArrowRight"] : ["ArrowUp", "ArrowDown"];
    if (event.key === less) onMove(-KEY_STEP);
    else if (event.key === more) onMove(KEY_STEP);
  };

  return (
    <div
      role="separator"
      aria-label={label}
      aria-orientation={horizontal ? "vertical" : "horizontal"}
      aria-valuenow={0}
      tabIndex={0}
      className={`absolute z-10 transition-colors duration-150 hover:bg-accent focus-visible:bg-accent active:bg-accent ${
        horizontal ? "inset-y-0 w-[3px] cursor-col-resize" : "inset-x-0 h-[3px] cursor-row-resize"
      } ${className}`}
      onPointerDown={onPointerDown}
      onKeyDown={onKeyDown}
    />
  );
}
