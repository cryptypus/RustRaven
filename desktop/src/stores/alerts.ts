import type { Alert } from "../ipc/bindings/Alert";
import { request } from "../ipc/client";
import { createPolled } from "./polled";

const LIMIT = 500;

/** Alerts that are not dealt with yet decide the number shown in the explorer. */
const polled = createPolled<Alert[]>(
  () =>
    request("alert.list", {
      filter: { statuses: [], min_severity: null, rule_id: null, entity: null },
      limit: LIMIT,
    }),
  5_000,
  // Alerts change rarely, and an unchanged list should not draw anything again.
  (previous, next) =>
    JSON.stringify(previous) === JSON.stringify(next) && previous ? previous : next,
);

/** What happened, without the name of the rule that a summary starts with. */
export function whatHappened({ rule_name, summary }: Alert): string {
  const start = `${rule_name}: `;
  return summary.startsWith(start) ? summary.slice(start.length) : summary;
}

export const useAlertStore = polled.store;
export const useAlerts = polled.use;
export const refreshAlerts = polled.refresh;
