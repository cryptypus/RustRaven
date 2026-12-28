import {
  AppWindow,
  CircleAlert,
  CircuitBoard,
  Cloud,
  Copy,
  Cpu,
  Gpu,
  HardDrive,
  type LucideIcon,
  MemoryStick,
  Network,
  RefreshCw,
  Router,
  ShieldCheck,
  Wifi,
} from "lucide-react";

import type { MenuEntry } from "../components/Menu";
import type { AdapterKind } from "../ipc/bindings/AdapterKind";
import type { Availability } from "../ipc/bindings/Availability";
import type { BoardInfo } from "../ipc/bindings/BoardInfo";
import type { BusKind } from "../ipc/bindings/BusKind";
import type { Capability } from "../ipc/bindings/Capability";
import type { CpuInfo } from "../ipc/bindings/CpuInfo";
import type { DiskHealth } from "../ipc/bindings/DiskHealth";
import type { DiskInfo } from "../ipc/bindings/DiskInfo";
import type { GpuInfo } from "../ipc/bindings/GpuInfo";
import type { HostInfo } from "../ipc/bindings/HostInfo";
import type { MemoryInfo } from "../ipc/bindings/MemoryInfo";
import type { NetworkAdapter } from "../ipc/bindings/NetworkAdapter";
import type { VolumeInfo } from "../ipc/bindings/VolumeInfo";
import { copy } from "../menus/copy";
import { confirmDone, notify } from "../stores/notifications";
import { refreshHardware, useHardwareStore } from "../stores/hardware";
import {
  formatBytes,
  formatCount,
  formatDuration,
  formatLinkSpeed,
  formatRate,
} from "../utils/format";
import { Card, Meter, MoreLines, Row, Rows } from "./Card";

const percent = (value: number | null) => (value === null ? undefined : `${Math.round(value)}%`);

async function refresh() {
  await refreshHardware();
  const { error } = useHardwareStore.getState();
  if (error) notify(error.message);
  else confirmDone("Refreshed");
}

/** Copy actions for the values that exist, then a refresh. */
function menu(...values: [what: string, value: string | null | undefined][]): MenuEntry[] {
  const present = values.filter((entry): entry is [string, string] => Boolean(entry[1]));
  const entries: MenuEntry[] = present.map(([what, value]) => ({
    label: `Copy ${what}`,
    icon: Copy,
    run: () => copy(value, what),
  }));
  if (entries.length > 0) entries.push("separator");
  entries.push({ label: "Refresh", icon: RefreshCw, run: () => void refresh() });
  return entries;
}

export function CpuCard({ cpu }: { cpu: CpuInfo }) {
  const name = cpu.name?.replaceAll(/\((R|TM)\)/g, "") ?? "Unnamed processor";
  return (
    <Card
      icon={Cpu}
      kind="Processor"
      name={name}
      value={percent(cpu.usage_percent)}
      menu={menu(["model", name])}
    >
      {cpu.usage_percent !== null && (
        <Meter label="Processor use" share={cpu.usage_percent / 100} />
      )}
      <Rows>
        <Row name="Cores">{cpu.cores}</Row>
        <Row name="Threads">{cpu.threads}</Row>
        <Row name="Base speed">
          {cpu.base_mhz === null ? null : `${(cpu.base_mhz / 1000).toFixed(1)} GHz`}
        </Row>
        <Row name="Architecture">{cpu.architecture}</Row>
      </Rows>
    </Card>
  );
}

export function GpuCard({ gpu }: { gpu: GpuInfo }) {
  const amount = (used: number | null, total: number) =>
    used === null ? formatBytes(total) : `${formatBytes(used)} of ${formatBytes(total)}`;
  return (
    <Card
      icon={Gpu}
      kind="Graphics"
      name={gpu.name}
      value={percent(gpu.usage_percent)}
      menu={menu(["model", gpu.name], ["driver version", gpu.driver_version])}
    >
      {gpu.usage_percent !== null && <Meter label="Graphics use" share={gpu.usage_percent / 100} />}
      <Rows>
        <Row name="Dedicated memory">{amount(gpu.dedicated_used_bytes, gpu.dedicated_bytes)}</Row>
        <Row name="Shared memory">{amount(gpu.shared_used_bytes, gpu.shared_bytes)}</Row>
        <Row name="Temperature">
          {gpu.temperature_celsius === null ? null : `${gpu.temperature_celsius} °C`}
        </Row>
        {gpu.vendor === "nvidia" && (
          <Row name="CUDA cores">
            {gpu.cuda_cores === null ? null : formatCount(gpu.cuda_cores)}
          </Row>
        )}
        <Row name="Driver">{gpu.driver_version}</Row>
      </Rows>
    </Card>
  );
}

export function MemoryCard({ memory }: { memory: MemoryInfo }) {
  const used = memory.total_bytes - memory.available_bytes;
  const share = used / memory.total_bytes;
  return (
    <Card
      icon={MemoryStick}
      kind="Memory"
      name={formatBytes(memory.installed_bytes ?? memory.total_bytes)}
      value={percent(share * 100)}
      menu={menu()}
    >
      <Meter label="Memory use" share={share} />
      <Rows>
        <Row name="In use">{formatBytes(used)}</Row>
        <Row name="Available">{formatBytes(memory.available_bytes)}</Row>
        <Row name="Usable by Windows">{formatBytes(memory.total_bytes)}</Row>
      </Rows>
    </Card>
  );
}

const BUS: Record<BusKind, string> = { nvme: "NVMe", sata: "SATA", usb: "USB", virtual: "Virtual" };
const HEALTH: Record<DiskHealth, string> = {
  healthy: "Healthy",
  warning: "Warning",
  unhealthy: "Failing",
};

export function DiskCard({ disk, volumes }: { disk: DiskInfo; volumes: VolumeInfo[] }) {
  const type = [disk.bus && BUS[disk.bus], disk.media?.toUpperCase()].filter(Boolean).join(" ");
  return (
    <Card
      icon={HardDrive}
      kind={type || "Disk"}
      name={disk.name}
      value={formatBytes(disk.size_bytes)}
      menu={menu(["model", disk.name])}
    >
      {volumes.map((volume) => (
        <Volume key={volume.mount} volume={volume} />
      ))}
      <Rows>
        <Row name="Health">
          {disk.health && (
            <span className={disk.health === "healthy" ? "" : "text-critical"}>
              {HEALTH[disk.health]}
            </span>
          )}
        </Row>
      </Rows>
    </Card>
  );
}

/** Drives that belong to no disk of this computer, such as cloud storage. */
export function VirtualDriveCard({ volume }: { volume: VolumeInfo }) {
  return (
    <Card icon={Cloud} kind="Virtual drive" name={volume.label ?? volume.mount} menu={menu()}>
      <Volume volume={volume} />
    </Card>
  );
}

function Volume({ volume }: { volume: VolumeInfo }) {
  const used = volume.total_bytes - volume.free_bytes;
  return (
    <div className="space-y-1.5">
      <div className="flex justify-between gap-4 tabular-nums">
        <span>{volume.mount}</span>
        <span className="text-secondary">
          {formatBytes(volume.free_bytes)} free of {formatBytes(volume.total_bytes)}
        </span>
      </div>
      <Meter label={`${volume.mount} space used`} share={used / volume.total_bytes} space />
    </div>
  );
}

const ADAPTER: Record<AdapterKind, { kind: string; icon: LucideIcon }> = {
  ethernet: { kind: "Ethernet", icon: Network },
  wifi: { kind: "Wi-Fi", icon: Wifi },
  virtual: { kind: "Virtual network", icon: Router },
};

export function AdapterCard({ adapter }: { adapter: NetworkAdapter }) {
  const { kind, icon } = ADAPTER[adapter.kind];
  const { received_bytes_per_second: received, sent_bytes_per_second: sent } = adapter;
  const speed = adapter.link_bits_per_second;
  return (
    <Card
      icon={icon}
      kind={kind}
      name={adapter.description}
      expandable={[adapter.addresses, adapter.gateways, adapter.dns_servers].some(
        (values) => values.length > SHOWN_ADDRESSES,
      )}
      // A virtual adapter reports a made-up link speed.
      value={speed === null || adapter.kind === "virtual" ? undefined : formatLinkSpeed(speed)}
      menu={menu(
        ["IP address", sortAddresses(adapter.addresses)[0]],
        ["MAC address", adapter.mac_address],
        ["name", adapter.name],
      )}
    >
      <Rows>
        <Row name={adapter.addresses.length > 1 ? "Addresses" : "Address"}>
          <Lines values={adapter.addresses} />
        </Row>
        {adapter.gateways.length > 0 && (
          <Row name="Gateway">
            <Lines values={adapter.gateways} />
          </Row>
        )}
        {adapter.dns_servers.length > 0 && (
          <Row name="DNS">
            <Lines values={adapter.dns_servers} />
          </Row>
        )}
        {received !== null && <Row name="Receiving">{formatRate(received)}</Row>}
        {sent !== null && <Row name="Sending">{formatRate(sent)}</Row>}
      </Rows>
    </Card>
  );
}

const SHOWN_ADDRESSES = 2;

/** IPv4 first. Windows adds several temporary IPv6 addresses, which would fill the card. */
function Lines({ values }: { values: string[] }) {
  if (values.length === 0) return <span className="text-secondary">None</span>;
  return (
    <MoreLines
      shown={SHOWN_ADDRESSES}
      lines={sortAddresses(values).map((value) => (
        // A full IPv6 address only fits on one line in a smaller size.
        <span
          key={value}
          className={`data block leading-5 ${value.length > 30 ? "text-[11px]" : ""}`}
        >
          {value}
        </span>
      ))}
    />
  );
}

function sortAddresses(addresses: string[]): string[] {
  return addresses.toSorted((a, b) => Number(a.includes(":")) - Number(b.includes(":")));
}

export function BoardCard({ board }: { board: BoardInfo }) {
  return (
    <Card
      icon={CircuitBoard}
      kind="Motherboard"
      name={board.model ?? "Model not available"}
      menu={menu(["model", board.model], ["BIOS version", board.bios_version])}
    >
      <Rows>
        <Row name="Manufacturer">{board.manufacturer}</Row>
        <Row name="BIOS">{board.bios_vendor}</Row>
        <Row name="BIOS version">{board.bios_version}</Row>
        <Row name="BIOS date">{board.bios_date}</Row>
      </Rows>
    </Card>
  );
}

export function WindowsCard({ host, uptime }: { host: HostInfo; uptime: number }) {
  return (
    <Card
      icon={AppWindow}
      kind="Windows"
      name={host.os_name}
      menu={menu(["build number", host.os_build], ["computer name", host.computer_name])}
    >
      <Rows>
        <Row name="Version">{host.os_release}</Row>
        <Row name="Build">
          <span className="data">{host.os_build}</span>
        </Row>
        <Row name="Architecture">{host.architecture}</Row>
        <Row name="Running for">{formatDuration(uptime)}</Row>
      </Rows>
    </Card>
  );
}

export function AccessCard({ capabilities }: { capabilities: Capability[] }) {
  const available = capabilities.filter((c) => c.availability.status === "available").length;
  return (
    <Card
      icon={ShieldCheck}
      kind="Event access"
      name={`${available} of ${capabilities.length} sources available`}
      menu={menu()}
    >
      <Rows>
        {capabilities.map(({ name, availability }) => (
          <Row key={name} name={name}>
            <Access availability={availability} />
          </Row>
        ))}
      </Rows>
    </Card>
  );
}

function Access({ availability }: { availability: Availability }) {
  switch (availability.status) {
    case "available":
      return "Available";
    case "access_denied":
      return <span className="text-medium">Needs {availability.requirement}</span>;
    case "unknown":
      return <span className="text-medium">Could not check: {availability.reason}</span>;
  }
}

/** Takes the place of a card whose data could not be read. */
export function FailedCard({ kind, reason }: { kind: string; reason: string }) {
  return (
    <Card icon={CircleAlert} kind={kind} name="Could not be read" menu={menu(["reason", reason])}>
      <p className="text-medium select-text">{reason}</p>
    </Card>
  );
}
