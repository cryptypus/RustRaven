import { AppWindow, Copy, Search } from "lucide-react";

import type { MenuEntry } from "../components/Menu";
import type { Connection } from "../ipc/bindings/Connection";
import type { Endpoint } from "../ipc/bindings/Endpoint";
import type { ProcessInfo } from "../ipc/bindings/ProcessInfo";
import { openProcess, searchFor } from "../stores/navigation";
import { copy } from "./copy";

/** IPv6 addresses contain colons, so they need brackets before a port. */
export function endpointText({ address, port }: Endpoint): string {
  return address.includes(":") ? `[${address}]:${port}` : `${address}:${port}`;
}

/** `owner` is given where the connection is shown away from its process. */
export function connectionMenu(
  { local, remote }: Connection,
  owner?: ProcessInfo | null,
): MenuEntry[] {
  const entries: MenuEntry[] = [];
  if (owner) {
    entries.push({
      label: `Open ${owner.name}`,
      icon: AppWindow,
      run: () => openProcess(owner, "connections"),
    });
  }
  if (remote) {
    entries.push(
      {
        label: "Find connections to this address",
        icon: Search,
        run: () => searchFor(`ip:${remote.address}`),
      },
      "separator",
      { label: "Copy remote address", icon: Copy, run: () => copy(remote.address, "address") },
    );
  } else if (owner) {
    entries.push("separator");
  }
  entries.push({
    label: "Copy local address",
    icon: Copy,
    run: () => copy(endpointText(local), "address"),
  });
  return entries;
}
