import { useCallback, useEffect, useState } from "react";

import { toBackendError } from "../ipc/client";

/** Loads data for a page. `load` must be stable, for example from `useCallback`. */
export function useRequest<T>(load: () => Promise<T>) {
  const [data, setData] = useState<T>();
  const [error, setError] = useState<string>();
  const [version, setVersion] = useState(0);

  useEffect(() => {
    let current = true;
    load().then(
      (next) => {
        if (!current) return;
        setData(next);
        setError(undefined);
      },
      (cause: unknown) => current && setError(toBackendError(cause).message),
    );
    return () => {
      current = false;
    };
    // oxlint-disable-next-line react/exhaustive-effect-dependencies -- a new version loads again
  }, [load, version]);

  const reload = useCallback(() => setVersion((n) => n + 1), []);
  return { data, error, reload };
}
