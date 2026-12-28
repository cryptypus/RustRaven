import { useCallback } from "react";

import { Fact, Facts, FilePath, Section, Title } from "../components/Details";
import type { ProcessKey } from "../ipc/bindings/ProcessKey";
import type { ProcessRecord } from "../ipc/bindings/ProcessRecord";
import { request } from "../ipc/client";
import { addToInvestigation } from "../menus/evidence";
import { useEditors } from "../stores/editors";
import { openEvents } from "../stores/navigation";
import { formatDuration, formatTimestamp } from "../utils/format";
import { useRequest } from "../utils/useRequest";

/** What was recorded about a process that no longer runs. */
export function EndedProcess({ processKey, name }: { processKey: ProcessKey; name: string }) {
  const { pid, created_filetime } = processKey;
  const load = useCallback(
    () => request("process.history", { key: { pid, created_filetime } }),
    [pid, created_filetime],
  );
  const { data, error } = useRequest(load);
  const record = data?.record;
  return (
    <>
      <Title detail={`Process ${pid}, ended`}>{record?.name ?? name}</Title>
      {error && <p className="text-critical">{error}</p>}
      {data && !record && <p>RustRaven has no record of this process.</p>}
      {record && <Recorded record={record} />}
      {data && data.children.length > 0 && (
        <Section title="Started">
          {data.children.map((child) => (
            <RecordLink key={`${child.key.pid}:${child.key.created_filetime}`} record={child} />
          ))}
        </Section>
      )}
    </>
  );
}

function Recorded({ record }: { record: ProcessRecord }) {
  const { key, name, path, command_line, user, parent, parent_name, started_at, ended_at } = record;
  const open = useEditors((state) => state.open);
  return (
    <>
      <div className="flex flex-wrap gap-2">
        <button
          type="button"
          className="button"
          onClick={() =>
            openEvents({ kind: "process", id: `${key.pid}:${key.created_filetime}`, label: name })
          }
        >
          View events
        </button>
        <button
          type="button"
          className="button"
          onClick={() => addToInvestigation({ kind: "process", key }, name)}
        >
          Add to investigation
        </button>
      </div>
      <Facts>
        {path && (
          <Fact name="Path">
            <FilePath>{path}</FilePath>
          </Fact>
        )}
        {command_line && (
          <Fact name="Command line">
            <span className="data wrap-anywhere">{command_line}</span>
          </Fact>
        )}
        {user && <Fact name="User">{user}</Fact>}
        <Fact name="Started">
          <span className="data">{formatTimestamp(started_at)}</span>
        </Fact>
        <Fact name="Ended">
          {ended_at === null ? (
            "While RustRaven was closed"
          ) : (
            <>
              <span className="data">{formatTimestamp(ended_at)}</span>, after{" "}
              {formatDuration((ended_at - started_at) / 1e6)}
            </>
          )}
        </Fact>
        {parent && (
          <Fact name="Started by">
            {parent.created_filetime ? (
              <button
                type="button"
                className="hover:text-accent"
                onClick={() =>
                  open({
                    type: "process",
                    key: parent,
                    name: parent_name ?? `Process ${parent.pid}`,
                  })
                }
              >
                {parent_name ?? `Process ${parent.pid}`}
              </button>
            ) : (
              `Process ${parent.pid}, which had already ended`
            )}
          </Fact>
        )}
      </Facts>
    </>
  );
}

export function RecordLink({ record: { key, name, started_at } }: { record: ProcessRecord }) {
  const open = useEditors((state) => state.open);
  return (
    <button
      type="button"
      className="flex w-full items-baseline gap-3 rounded-[3px] py-0.5 text-left hover:bg-hover"
      onClick={() => open({ type: "process", key, name })}
    >
      <span className="truncate">{name}</span>
      <span className="data text-secondary">{key.pid}</span>
      <span className="data ml-auto flex-none text-secondary">{formatTimestamp(started_at)}</span>
    </button>
  );
}
