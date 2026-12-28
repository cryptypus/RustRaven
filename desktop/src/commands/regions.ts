import { flushSync } from "react-dom";

const REGIONS = ["activity", "sidebar", "editor", "panel", "status"] as const;
export type Region = (typeof REGIONS)[number];

const FOCUSABLE =
  'input:not(:disabled), select:not(:disabled), button:not(:disabled), [tabindex="0"]';

function focusIn(region: Region, part = ""): boolean {
  const element = document.querySelector(`[data-region="${region}"] ${part}`);
  // An element can ask to be focused first; otherwise the first focusable one is used.
  const target =
    element?.querySelector<HTMLElement>("[data-autofocus]") ??
    element?.querySelector<HTMLElement>(FOCUSABLE);
  target?.focus();
  return target !== undefined && target !== null;
}

/**
 * Applies a change that shows an area, then focuses it. Drawing at once means that keys
 * pressed right after a shortcut already reach the new area. `part` selects an element
 * inside the area.
 */
export function reveal(region: Region, change: () => void, part?: string) {
  flushSync(change);
  focusIn(region, part);
}

/** Moves focus to the next or previous visible area. */
export function cycleRegion(step: 1 | -1) {
  const current = document.activeElement?.closest<HTMLElement>("[data-region]")?.dataset.region;
  const start = REGIONS.findIndex((region) => region === current);
  for (let offset = 1; offset <= REGIONS.length; offset += 1) {
    const index = (start + step * offset + REGIONS.length * 2) % REGIONS.length;
    const region = REGIONS[index];
    if (region && focusIn(region)) return;
  }
}
