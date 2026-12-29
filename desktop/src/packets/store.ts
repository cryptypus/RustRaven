import { create } from "zustand";

import type { CaptureInfo } from "../ipc/bindings/CaptureInfo";
import { request } from "../ipc/client";
import { confirmDeletion } from "../stores/deletion";
import { createPolled } from "../stores/polled";
import { formatTimestamp } from "../utils/format";

export const packetStatus = createPolled(() => request("packet.status"), 1_000);
/** Finished captures, latest first. */
export const captures = createPolled(() => request("packet.sessions"), 4_000);

/** The capture and packet that are shown. Without a capture, the running or latest one. */
export const usePacketView = create<{
  session: number | undefined;
  selected: number | undefined;
}>()(() => ({ session: undefined, selected: undefined }));

export function deleteCaptures(items: CaptureInfo[]) {
  confirmDeletion({
    items,
    names: ["capture", "captures"],
    message: "The files with all their packets are deleted. Exported files are not.",
    nameOf: ({ started_at }) => formatTimestamp(started_at),
    remove: ({ session }) => request("packet.delete", { session }),
    done: async () => {
      usePacketView.setState({ session: undefined, selected: undefined });
      await captures.refresh();
    },
  });
}
