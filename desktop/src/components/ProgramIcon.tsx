import { AppWindow } from "lucide-react";
import { useEffect } from "react";
import { create } from "zustand";

import type { ImagePath } from "../ipc/bindings/ImagePath";
import type { ProcessKey } from "../ipc/bindings/ProcessKey";
import { request } from "../ipc/client";
import { sameProcess, useProcessStore } from "../stores/processes";

/** Image addresses by path. `null` while loading, and for programs without an icon. */
const useIcons = create<Record<string, string | null>>()(() => ({}));

async function load(path: string) {
  // Many processes share a program, so each one is only asked for once.
  if (path in useIcons.getState()) return;
  useIcons.setState({ [path]: null });
  try {
    const image = await request("file.icon", { path });
    if (!image) return;
    const url = `data:image/png;base64,${btoa(String.fromCharCode(...image))}`;
    useIcons.setState({ [path]: url });
  } catch {
    // The general icon stays. An icon is decoration, so this is not worth a message.
  }
}

interface ProgramIconProps {
  /** `undefined` when it is not known. */
  path: ImagePath | undefined;
  size?: number;
}

/** The icon that a program brings along, or a general one. */
export function ProgramIcon({ path, size = 16 }: ProgramIconProps) {
  const file = path?.state === "known" ? path.path : undefined;
  const url = useIcons((icons) => (file === undefined ? null : icons[file]));
  useEffect(() => {
    if (file !== undefined) void load(file);
  }, [file]);
  if (url) {
    return (
      <img src={url} alt="" width={size} height={size} draggable={false} className="flex-none" />
    );
  }
  return (
    <span
      className="grid flex-none place-items-center text-secondary"
      style={{ width: size, height: size }}
    >
      <AppWindow size={size - 2} />
    </span>
  );
}

/** For places that know the process but not its path. */
export function ProcessIcon({ processKey, size }: { processKey: ProcessKey; size?: number }) {
  const path = useProcessStore(
    ({ data }) => data?.find((process) => sameProcess(process.key, processKey))?.path,
  );
  return size === undefined ? <ProgramIcon path={path} /> : <ProgramIcon path={path} size={size} />;
}
