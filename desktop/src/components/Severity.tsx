import type { Severity as Level } from "../ipc/bindings/Severity";

export const SEVERITY_NAME: Record<Level, string> = {
  info: "Info",
  low: "Low",
  medium: "Medium",
  high: "High",
  critical: "Critical",
};

export const SEVERITY_RANK: Record<Level, number> = {
  info: 0,
  low: 1,
  medium: 2,
  high: 3,
  critical: 4,
};

const COLOR: Record<Level, string> = {
  info: "text-secondary",
  low: "text-low",
  medium: "text-medium",
  high: "text-high",
  critical: "text-critical",
};

export function Severity({ level }: { level: Level }) {
  return <span className={COLOR[level]}>{SEVERITY_NAME[level]}</span>;
}
