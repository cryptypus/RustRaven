import { type ReactNode, useRef } from "react";

import type { Reading } from "../ipc/bindings/Reading";
import { useHardware } from "../stores/hardware";
import { useSystem } from "../stores/system";
import { useScrollMemory } from "../utils/scrollMemory";
import {
  AccessCard,
  AdapterCard,
  BoardCard,
  CpuCard,
  DiskCard,
  FailedCard,
  GpuCard,
  MemoryCard,
  VirtualDriveCard,
  WindowsCard,
} from "./cards";

/** This computer: what it is made of and how busy it is. */
export default function OverviewEditor() {
  const status = useSystem((state) => state.status);
  const { data: hardware, error } = useHardware();
  const scroller = useRef<HTMLDivElement>(null);
  useScrollMemory("overview", scroller);
  if (!status) return null;
  const { host } = status;
  return (
    <div ref={scroller} className="h-full overflow-y-auto px-6 py-5">
      <h1 className="text-lg leading-7 font-semibold select-text">
        {host?.computer_name ?? "Unknown computer"}
      </h1>
      {error && <p className="mt-2 text-critical select-text">{error.message}</p>}
      {!hardware && !error && <p className="mt-2 text-secondary">Reading hardware…</p>}
      {hardware && (
        <div className="mt-4 grid grid-cols-[repeat(auto-fill,minmax(min(18.5rem,100%),1fr))] gap-3">
          <Part kind="Processor" reading={hardware.cpu}>
            {(cpu) => <CpuCard cpu={cpu} />}
          </Part>
          <Part kind="Graphics" reading={hardware.gpus}>
            {(gpus) =>
              // oxlint-disable-next-line react/no-array-index-key -- two can be the same model
              gpus.map((gpu, index) => <GpuCard key={index} gpu={gpu} />)
            }
          </Part>
          <Part kind="Memory" reading={hardware.memory}>
            {(memory) => <MemoryCard memory={memory} />}
          </Part>
          <Part kind="Storage" reading={hardware.disks}>
            {(disks) =>
              disks.map((disk) => (
                <DiskCard
                  key={disk.number ?? disk.name}
                  disk={disk}
                  volumes={hardware.volumes.filter(
                    (volume) => disk.number !== null && volume.disk_number === disk.number,
                  )}
                />
              ))
            }
          </Part>
          {hardware.volumes
            .filter((volume) => volume.disk_number === null)
            .map((volume) => (
              <VirtualDriveCard key={volume.mount} volume={volume} />
            ))}
          <Part kind="Network" reading={hardware.adapters}>
            {(adapters) =>
              adapters
                .filter((adapter) => adapter.connected)
                .map((adapter) => <AdapterCard key={adapter.name} adapter={adapter} />)
            }
          </Part>
          <BoardCard board={hardware.board} />
          {host && <WindowsCard host={host} uptime={hardware.uptime_seconds} />}
          <AccessCard capabilities={status.capabilities} />
        </div>
      )}
      {hardware?.adapters.state === "ready" && (
        <NotConnected
          names={hardware.adapters.value.filter((a) => !a.connected).map((a) => a.description)}
        />
      )}
    </div>
  );
}

interface PartProps<T> {
  kind: string;
  reading: Reading<T>;
  children: (value: T) => ReactNode;
}

function Part<T>({ kind, reading, children }: PartProps<T>) {
  if (reading.state === "failed") return <FailedCard kind={kind} reason={reading.reason} />;
  return children(reading.value);
}

function NotConnected({ names }: { names: string[] }) {
  if (names.length === 0) return null;
  return <p className="mt-4 text-secondary">Not connected: {names.join(", ")}</p>;
}
