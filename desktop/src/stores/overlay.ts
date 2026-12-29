import type { LucideIcon } from "lucide-react";
import { create } from "zustand";

import type { ImagePath } from "../ipc/bindings/ImagePath";

export interface PickItem {
  label: string;
  detail?: string;
  icon?: LucideIcon;
  /** Shows this program's own icon instead. */
  program?: ImagePath;
  run: () => void;
}

export type Overlay =
  /** Quick Open, or the command palette when the text starts with `>`. */
  | { kind: "palette"; text: string }
  | { kind: "pick"; placeholder: string; items: PickItem[] }
  | {
      kind: "prompt";
      title: string;
      message?: string;
      value: string;
      action: string;
      submit: (text: string) => Promise<void>;
    }
  | {
      kind: "confirm";
      title: string;
      message: string;
      action: string;
      confirm: () => Promise<void>;
      /** Another way to go on, besides doing nothing. */
      other?: { label: string; run: () => void } | undefined;
    };

interface OverlayState {
  overlay: Overlay | undefined;
  show: (overlay: Overlay) => void;
  close: () => void;
}

export const useOverlay = create<OverlayState>()((set) => ({
  overlay: undefined,
  show: (overlay) => set({ overlay }),
  close: () => set({ overlay: undefined }),
}));
