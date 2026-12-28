import { useEffect, useState } from "react";

import { Menu } from "../components/Menu";
import type { Connection } from "../ipc/bindings/Connection";
import type { TcpState } from "../ipc/bindings/TcpState";
import { request, toBackendError } from "../ipc/client";
import { evidenceEntry } from "../menus/evidence";
import { connectionMenu, endpointText } from "../menus/connectionMenu";

const INTERVAL_MS = 2_000;

export const CONNECTION_STATE: Record<TcpState, string> = {
  listening: "Listening",
  connecting: "Connecting",
  established: "Connected",
  closing: "Closing",
};

/** The network connections of one process, kept current while shown. */
export function Connections({ pid }: { pid: number }) {
  const [connections, setConnections] = useState<Connection[]>();
  const [error, setError] = useState<string>();

  useEffect(() => {
    let stopped = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const poll = async () => {
      try {
        const next = await request("network.connections", { pid });
        if (stopped) return;
        setConnections(next);
        setError(undefined);
      } catch (cause) {
        if (!stopped) setError(toBackendError(cause).message);
      }
      if (!stopped) timer = setTimeout(() => void poll(), INTERVAL_MS);
    };
    void poll();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [pid]);

  if (error) return <p className="text-critical">{error}</p>;
  if (!connections) return null;
  if (connections.length === 0) return <p className="text-secondary">None open</p>;
  return (
    <ul>
      {connections.map((connection, index) => {
        const { local, remote, state, protocol } = connection;
        return (
          // oxlint-disable-next-line react/no-array-index-key -- several can be identical
          <Menu
            key={index}
            entries={() => [
              ...connectionMenu(connection),
              "separator",
              evidenceEntry({ kind: "connection", connection }),
            ]}
          >
            <li className="flex flex-wrap items-baseline gap-x-3 rounded-[3px] py-0.5 hover:bg-hover">
              <span className="data min-w-0 wrap-anywhere select-text">
                {endpointText(remote ?? local)}
              </span>
              <span className="text-secondary">
                {state ? CONNECTION_STATE[state] : protocol.toUpperCase()}
                {remote && ` from port ${local.port}`}
              </span>
            </li>
          </Menu>
        );
      })}
    </ul>
  );
}
