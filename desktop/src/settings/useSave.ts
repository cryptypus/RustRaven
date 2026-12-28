import { useState } from "react";

import type { Config } from "../ipc/bindings/Config";
import { toBackendError } from "../ipc/client";
import { useSystem } from "../stores/system";

/** Saves settings and keeps the reason if that fails, to show it beside the control. */
export function useSave() {
  const save = useSystem((state) => state.save);
  const [error, setError] = useState<string>();
  const apply = async (change: (config: Config) => Config) => {
    try {
      await save(change);
      setError(undefined);
    } catch (cause) {
      setError(toBackendError(cause).message);
    }
  };
  return { apply, error };
}
