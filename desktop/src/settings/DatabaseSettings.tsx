import { useState } from "react";

import { Fact, Facts } from "../components/Details";
import { useSystem } from "../stores/system";
import { formatBytes, formatCount, formatTimestamp } from "../utils/format";
import { Choice, SaveError } from "./Choice";
import { IntegrityCheck } from "./IntegrityCheck";
import { useSave } from "./useSave";

const RETENTION_DAYS = [7, 30, 90, 365, 0];
const DAY_MICROS = 86_400_000_000;

export function DatabaseSettings() {
  const { settings, status } = useSystem();
  const { apply, error } = useSave();
  /** A shorter retention that would delete stored events, waiting for confirmation. */
  const [pendingDays, setPendingDays] = useState<number>();
  if (!settings || !status) return null;
  const { database, writer } = status;
  const currentDays = settings.config.storage.event_retention_days;

  const save = (days: number) => {
    setPendingDays(undefined);
    void apply((config) => ({
      ...config,
      storage: { ...config.storage, event_retention_days: days },
    }));
  };

  const choose = (days: number) => {
    const oldest = database.oldest_event;
    const deletesEvents =
      days > 0 && oldest !== null && oldest < Date.now() * 1000 - days * DAY_MICROS;
    if (deletesEvents) setPendingDays(days);
    else save(days);
  };

  const options = RETENTION_DAYS.includes(currentDays)
    ? RETENTION_DAYS
    : [currentDays, ...RETENTION_DAYS];

  return (
    <>
      <div>
        <Choice
          label="Keep events for"
          value={String(pendingDays ?? currentDays)}
          options={options.map((days) => [String(days), retentionLabel(days)])}
          disabled={settings.problem !== null}
          onChange={(days) => choose(Number(days))}
        />
        {pendingDays !== undefined && (
          <div role="alert" className="my-2 ml-44 space-y-2">
            <p>Events older than {pendingDays} days will be permanently deleted.</p>
            <div className="flex gap-2">
              <button type="button" className="button" onClick={() => save(pendingDays)}>
                Delete older events
              </button>
              <button type="button" className="button" onClick={() => setPendingDays(undefined)}>
                Cancel
              </button>
            </div>
          </div>
        )}
      </div>
      <SaveError error={error} />
      <Facts>
        <Fact name="Events">{formatCount(database.events)}</Fact>
        {database.oldest_event !== null && (
          <Fact name="Oldest event">
            <span className="data">{formatTimestamp(database.oldest_event)}</span>
          </Fact>
        )}
        <Fact name="Lost events">
          <span className={database.lost_events > 0 ? "text-high" : undefined}>
            {formatCount(database.lost_events)}
          </span>
        </Fact>
        <Fact name="Write queue">
          {formatCount(writer.queued)} of {formatCount(writer.queue_capacity)}
        </Fact>
        <Fact name="Size">{formatBytes(database.size_bytes)}</Fact>
        <Fact name="Schema version">{database.schema_version}</Fact>
      </Facts>
      <IntegrityCheck />
    </>
  );
}

function retentionLabel(days: number): string {
  if (days === 0) return "Forever";
  return days === 1 ? "1 day" : `${days} days`;
}
