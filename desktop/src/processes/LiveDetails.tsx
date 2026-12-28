import { useCallback } from "react";

import { Fact } from "../components/Details";
import type { IntegrityLevel } from "../ipc/bindings/IntegrityLevel";
import type { ProcessKey } from "../ipc/bindings/ProcessKey";
import { request } from "../ipc/client";
import { useRequest } from "../utils/useRequest";

const INTEGRITY: Record<IntegrityLevel, string> = {
  untrusted: "Untrusted",
  low: "Low, as in a browser's sandbox",
  medium: "Standard user",
  high: "Administrator",
  system: "System",
  protected: "Protected",
};

type Detail<T> =
  { state: "known"; value: T } | { state: "access_denied" } | { state: "unknown"; reason: string };

/** Facts that need access to the process, so they are only read for one at a time. */
export function LiveDetails({ processKey: { pid, created_filetime } }: { processKey: ProcessKey }) {
  const load = useCallback(
    () => request("process.details", { key: { pid, created_filetime } }),
    [pid, created_filetime],
  );
  const { data } = useRequest(load);
  if (!data) return null;
  return (
    <>
      <Row name="Command line" detail={data.command_line} text={(line) => line} mono />
      <Row name="User" detail={data.user} text={({ name, sid }) => name ?? sid} />
      <Row name="Rights" detail={data.integrity} text={(level) => INTEGRITY[level]} />
      <Row name="Architecture" detail={data.architecture} text={(name) => name} />
    </>
  );
}

interface RowProps<T> {
  name: string;
  detail: Detail<T>;
  text: (value: T) => string;
  mono?: boolean;
}

function Row<T>({ name, detail, text, mono = false }: RowProps<T>) {
  return (
    <Fact name={name}>
      {detail.state === "known" ? (
        <span className={mono ? "data wrap-anywhere" : ""}>{text(detail.value) || "Empty"}</span>
      ) : (
        <span className="text-medium">
          {detail.state === "access_denied" ? "Access denied" : detail.reason}
        </span>
      )}
    </Fact>
  );
}
