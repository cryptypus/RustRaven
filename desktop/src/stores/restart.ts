import { getCurrentWindow } from "@tauri-apps/api/window";

import { request } from "../ipc/client";
import { useOverlay } from "./overlay";
import { useSystem } from "./system";
import { flushWorkspace } from "./workspaces";

async function restart(elevated: boolean) {
  await flushWorkspace();
  // `false` means that the user declined Windows' question, so nothing changes.
  if (await request("app.restart", { elevated })) await getCurrentWindow().close();
}

/** Asks before restarting with the other rights, because the window closes. */
export function promptRestart() {
  const elevated = useSystem.getState().status?.elevated === true;
  useOverlay.getState().show(
    elevated
      ? {
          kind: "confirm",
          title: "Restart as standard user?",
          message:
            "RustRaven closes and opens again with your normal rights. Some sources, such as the Security event log, will no longer be available.",
          action: "Restart",
          confirm: () => restart(false),
        }
      : {
          kind: "confirm",
          title: "Restart as administrator?",
          message:
            "RustRaven closes and opens again, and Windows asks for your permission. It can then read more, such as the Security event log and protected processes.",
          action: "Restart",
          confirm: () => restart(true),
        },
  );
}
