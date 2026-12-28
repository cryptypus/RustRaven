import { create } from "zustand";

import type { Config } from "../ipc/bindings/Config";
import type { ConfigView } from "../ipc/bindings/ConfigView";
import type { SystemStatus } from "../ipc/bindings/SystemStatus";
import { type BackendError, request, toBackendError } from "../ipc/client";

interface SystemState {
  status: SystemStatus | undefined;
  settings: ConfigView | undefined;
  /** Why the latest refresh failed. Earlier data stays available. */
  error: BackendError | undefined;
  refresh: () => Promise<void>;
  /** Quietly looks up the status again, and keeps the old one if that fails. */
  updateStatus: () => Promise<void>;
  save: (change: (config: Config) => Config) => Promise<void>;
}

export const useSystem = create<SystemState>()((set, get) => ({
  status: undefined,
  settings: undefined,
  error: undefined,

  refresh: async () => {
    try {
      const [status, settings] = await Promise.all([
        request("system.status"),
        request("config.get"),
      ]);
      set({ status, settings, error: undefined });
    } catch (error) {
      set({ error: toBackendError(error) });
    }
  },

  updateStatus: async () => {
    const status = await request("system.status").catch(() => undefined);
    if (status) set({ status });
  },

  save: async (change) => {
    const { settings, refresh } = get();
    if (!settings) return;
    try {
      set({ settings: await request("config.update", change(settings.config)) });
    } finally {
      await refresh();
    }
  },
}));
