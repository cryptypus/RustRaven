import {
  ArrowLeftRight,
  ArrowDown,
  ArrowUp,
  CircleAlert,
  Cpu,
  Eye,
  EyeOff,
  Gpu,
  HardDrive,
  type LucideIcon,
  MemoryStick,
  RotateCcw,
  ShieldCheck,
  ShieldUser,
  Tag,
  TriangleAlert,
} from "lucide-react";
import { useEffect } from "react";
import type { ReactNode } from "react";

import { runCommand } from "../commands/commands";
import type { HardwareReport } from "../ipc/bindings/HardwareReport";
import type { Reading } from "../ipc/bindings/Reading";
import type { SystemStatus } from "../ipc/bindings/SystemStatus";
import { STATUS_ITEMS, type StatusItem } from "../layout/shell";
import { httpStatus } from "../http/store";
import { useHardware } from "../stores/hardware";
import { useShell } from "../stores/shell";
import { useSystem } from "../stores/system";
import { formatBytes, formatCount, formatRate } from "../utils/format";
import { Hint } from "./Hint";
import { Menu, type MenuEntry } from "./Menu";
import { Confirmation } from "./Notifications";

/** Above this share, a resource is close to running out. */
const NEARLY_FULL = 0.9;

const NAMES: Record<StatusItem, string> = {
  cpu: "processor",
  memory: "memory",
  gpu: "graphics",
  network: "network",
  drive: "free space",
  privileges: "privileges",
};

/** Choices for what the bar shows. They are saved with the workspace. */
function menu(): MenuEntry[] {
  const { layout, toggleStatusItem, toggleStatusLabels, resetStatus } = useShell.getState();
  const { hidden, labels } = layout.status;
  return [
    ...STATUS_ITEMS.map((item) => ({
      label: `${hidden.includes(item) ? "Show" : "Hide"} ${NAMES[item]}`,
      icon: hidden.includes(item) ? Eye : EyeOff,
      run: () => toggleStatusItem(item),
    })),
    "separator",
    { label: labels ? "Hide labels" : "Show labels", icon: Tag, run: toggleStatusLabels },
    { label: "Reset status bar", icon: RotateCcw, run: resetStatus },
  ];
}

function useShown(item: StatusItem): boolean {
  return useShell((state) => !state.layout.status.hidden.includes(item));
}

/** How often problems, lost events and new alerts are looked up. */
const STATUS_MS = 5_000;

export function StatusBar() {
  const status = useSystem((state) => state.status);
  const updateStatus = useSystem((state) => state.updateStatus);
  useEffect(() => {
    const timer = setInterval(() => document.hidden || void updateStatus(), STATUS_MS);
    return () => clearInterval(timer);
  }, [updateStatus]);
  return (
    <Menu entries={menu}>
      <footer
        data-region="status"
        className="@container flex h-7 items-center px-1.5 text-xs text-secondary tabular-nums"
      >
        {status && <Items status={status} />}
      </footer>
    </Menu>
  );
}

function Items({ status }: { status: SystemStatus }) {
  const { data: hardware } = useHardware();
  const capture = httpStatus.use().data?.running;
  const problems = status.problems.length;
  const lost = status.database.lost_events;
  return (
    <>
      {problems > 0 && (
        <Item icon={CircleAlert} hint="Show problems" command="panel.problems" tone="critical">
          {problems === 1 ? "1 problem" : `${problems} problems`}
        </Item>
      )}
      {status.new_alerts > 0 && (
        <Item icon={TriangleAlert} hint="Open alerts" command="open.alerts" tone="high">
          {status.new_alerts === 1 ? "1 new alert" : `${status.new_alerts} new alerts`}
        </Item>
      )}
      {capture && (
        <Item icon={ArrowLeftRight} hint="Open HTTP capture" command="open.http" tone="high">
          {capture.windows_proxy ? "Capturing, Windows proxy is set" : "Capturing HTTP"}
        </Item>
      )}
      {lost > 0 && (
        <Item icon={CircleAlert} hint="Open database settings" command="open.database" tone="high">
          {formatCount(lost)} lost events
        </Item>
      )}
      {hardware && <Usage hardware={hardware} />}
      <span className="flex-1" />
      <Confirmation />
      {hardware && <DataDrive hardware={hardware} databasePath={status.database.path} />}
      <Privilege elevated={status.elevated} />
    </>
  );
}

function Usage({ hardware }: { hardware: HardwareReport }) {
  const cpu = value(hardware.cpu)?.usage_percent ?? null;
  const memory = value(hardware.memory);
  const memoryShare = memory && 1 - memory.available_bytes / memory.total_bytes;
  const gpu = value(hardware.gpus)?.[0]?.usage_percent ?? null;
  // Traffic through a VPN also passes the real adapter, so only real ones are added up.
  const adapters = (value(hardware.adapters) ?? []).filter(({ kind }) => kind !== "virtual");
  const received = sum(adapters.map((adapter) => adapter.received_bytes_per_second));
  const sent = sum(adapters.map((adapter) => adapter.sent_bytes_per_second));

  const hidden = useShell((state) => state.layout.status.hidden);
  const shown = (item: StatusItem) => !hidden.includes(item);

  return (
    <>
      {shown("cpu") && cpu !== null && (
        <Item icon={Cpu} label="CPU" hint="Processor use" command="open.overview">
          {Math.round(cpu)}%
        </Item>
      )}
      {shown("memory") && memoryShare !== undefined && (
        <Item
          icon={MemoryStick}
          label="Memory"
          hint="Memory use"
          command="open.overview"
          tone={memoryShare > NEARLY_FULL ? "high" : undefined}
        >
          {Math.round(memoryShare * 100)}%
        </Item>
      )}
      {shown("gpu") && gpu !== null && (
        <Item icon={Gpu} label="GPU" hint="Graphics use" command="open.overview">
          {Math.round(gpu)}%
        </Item>
      )}
      {shown("network") && received !== null && (
        <Item
          icon={ArrowDown}
          label="Down"
          hint="Receiving from the network"
          command="open.overview"
          className="hidden min-w-24 @xl:flex"
        >
          {formatRate(received)}
        </Item>
      )}
      {shown("network") && sent !== null && (
        <Item
          icon={ArrowUp}
          label="Up"
          hint="Sending to the network"
          command="open.overview"
          className="hidden min-w-24 @xl:flex"
        >
          {formatRate(sent)}
        </Item>
      )}
    </>
  );
}

/** The drive RustRaven writes to, because collecting events stops when it is full. */
function DataDrive({ hardware, databasePath }: { hardware: HardwareReport; databasePath: string }) {
  const shown = useShown("drive");
  const drive = hardware.volumes.find(({ mount }) =>
    databasePath.toUpperCase().startsWith(mount.toUpperCase()),
  );
  if (!shown || !drive) return null;
  const full = 1 - drive.free_bytes / drive.total_bytes > NEARLY_FULL;

  return (
    <Item
      icon={HardDrive}
      hint="Free space where RustRaven stores its data"
      command="open.database"
      tone={full ? "high" : undefined}
      className="hidden @lg:flex"
    >
      {drive.mount} {formatBytes(drive.free_bytes)} free
    </Item>
  );
}

function Privilege({ elevated }: { elevated: boolean | null }) {
  const shown = useShown("privileges");
  if (!shown) return null;
  const text =
    elevated === null ? "Privileges unknown" : elevated ? "Administrator" : "Standard user";
  return (
    <Item
      icon={elevated ? ShieldUser : ShieldCheck}
      hint={elevated ? "Restart as standard user" : "Restart as administrator"}
      command="app.restart"
    >
      {text}
    </Item>
  );
}

interface ItemProps {
  icon: LucideIcon;
  /** Named beside the value when the user wants labels. */
  label?: string;
  hint: string;
  command: string;
  tone?: "critical" | "high" | undefined;
  className?: string;
  children: ReactNode;
}

const TONE = { critical: "text-critical", high: "text-high" };

function Item({ icon: Icon, label, hint, command, tone, className = "flex", children }: ItemProps) {
  const labels = useShell((state) => state.layout.status.labels);
  return (
    <Hint text={hint} side="top">
      <button
        type="button"
        className={`h-6 flex-none items-center gap-1.5 rounded-[3px] px-1.5 whitespace-nowrap hover:bg-hover ${
          tone ? TONE[tone] : "hover:text-primary"
        } ${className}`}
        onClick={() => runCommand(command)}
      >
        <Icon size={13} className="flex-none" />
        <span>
          {labels && label && `${label} `}
          {children}
        </span>
      </button>
    </Hint>
  );
}

function value<T>(reading: Reading<T>): T | undefined {
  return reading.state === "ready" ? reading.value : undefined;
}

/** `null` when nothing was measured, which is not the same as no traffic. */
function sum(values: (number | null)[]): number | null {
  const measured = values.filter((entry) => entry !== null);
  return measured.length === 0 ? null : measured.reduce((total, entry) => total + entry, 0);
}
