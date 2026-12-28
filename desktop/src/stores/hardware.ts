import { request } from "../ipc/client";
import { createPolled } from "./polled";

const polled = createPolled(() => request("hardware.read"), 2_000);

export const useHardwareStore = polled.store;
export const useHardware = polled.use;
export const refreshHardware = polled.refresh;
