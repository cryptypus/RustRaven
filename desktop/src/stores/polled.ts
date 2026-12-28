import { useEffect } from "react";
import { create, type StoreApi, type UseBoundStore } from "zustand";

import { type BackendError, toBackendError } from "../ipc/client";

export interface Polled<T> {
  /** `undefined` until the first answer arrives. Kept when a later request fails. */
  data: T | undefined;
  error: BackendError | undefined;
}

interface PolledStore<T> {
  store: UseBoundStore<StoreApi<Polled<T>>>;
  refresh: () => Promise<void>;
  /** Returns the data and keeps it current while the component is shown. */
  use: () => Polled<T>;
}

/** Data that is read repeatedly, but only while something shows it. */
export function createPolled<T>(
  load: () => Promise<T>,
  intervalMs: number,
  merge: (previous: T | undefined, next: T) => T = (_previous, next) => next,
): PolledStore<T> {
  const store = create<Polled<T>>()(() => ({ data: undefined, error: undefined }));

  const refresh = async () => {
    try {
      const next = await load();
      store.setState(({ data }) => ({ data: merge(data, next), error: undefined }));
    } catch (error) {
      store.setState({ error: toBackendError(error) });
    }
  };

  let users = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  const poll = async () => {
    if (!document.hidden) await refresh();
    // Scheduled after the answer, so a slow computer never builds up requests.
    clearTimeout(timer);
    if (users > 0) timer = setTimeout(() => void poll(), intervalMs);
  };

  const use = () => {
    useEffect(() => {
      users += 1;
      if (users === 1) void poll();
      return () => {
        users -= 1;
        if (users === 0) clearTimeout(timer);
      };
    }, []);
    return store();
  };
  return { store, refresh, use };
}
