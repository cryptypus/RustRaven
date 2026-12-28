import type { HardwareReport } from "../../src/ipc/bindings/HardwareReport";
import type { ProcessInfo } from "../../src/ipc/bindings/ProcessInfo";
import type { ConfigView } from "../../src/ipc/bindings/ConfigView";
import type { SystemStatus } from "../../src/ipc/bindings/SystemStatus";

const GB = 2 ** 30;

/** Synthetic data for tests only. */
export function statusFixture(overrides: Partial<SystemStatus> = {}): SystemStatus {
  return {
    version: "0.0.0-test",
    started_at: 1_700_000_000_000_000,
    host: {
      computer_name: "TEST-PC",
      os_name: "Windows 11 Pro",
      os_release: "25H2",
      os_build: "10.0.26200.1",
      architecture: "x64",
      logical_processors: 8,
    },
    elevated: false,
    capabilities: [
      { name: "Application event log", availability: { status: "available" } },
      {
        name: "Security event log",
        availability: { status: "access_denied", requirement: "Administrator" },
      },
    ],
    database: {
      path: "C:\\test\\rustraven.db",
      schema_version: 1,
      size_bytes: 1_536,
      events: 12_345,
      oldest_event: null,
      lost_events: 0,
    },
    writer: {
      queue_capacity: 1_024,
      queued: 0,
      written: 0,
      duplicates: 0,
      lost: 0,
      error: null,
    },
    log_folder: "C:\\test\\logs",
    problems: [],
    new_alerts: 0,
    ...overrides,
  };
}

export function configFixture(overrides: Partial<ConfigView> = {}): ConfigView {
  return {
    config: {
      appearance: { theme: "dark" },
      logging: { level: "info" },
      storage: {
        event_retention_days: 30,
        write_queue_capacity: 1_024,
        write_batch_size: 128,
      },
      keybindings: {},
      collection: { disabled: [], channels: ["System"], folders: [], registry_keys: [] },
    },
    path: "C:\\test\\config.toml",
    problem: null,
    ...overrides,
  };
}

export function processFixture(
  pid: number,
  name: string,
  overrides: Partial<ProcessInfo> = {},
): ProcessInfo {
  return {
    key: { pid, created_filetime: String(pid) },
    name,
    parent: { state: "none" },
    path: { state: "known", path: `C:\\test\\${name}` },
    created_at: 1_700_000_000_000_000,
    session_id: 1,
    threads: 4,
    memory_bytes: 1_048_576,
    cpu_percent: null,
    ...overrides,
  };
}

export function childOf(parent: ProcessInfo): Partial<ProcessInfo> {
  return { parent: { state: "running", key: parent.key } };
}

export function hardwareFixture(overrides: Partial<HardwareReport> = {}): HardwareReport {
  return {
    cpu: {
      state: "ready",
      value: {
        name: "Test CPU",
        architecture: "x64",
        cores: 4,
        threads: 8,
        base_mhz: 3_600,
        usage_percent: 25.4,
      },
    },
    memory: {
      state: "ready",
      value: { total_bytes: 16 * GB, available_bytes: 4 * GB, installed_bytes: 16 * GB },
    },
    gpus: {
      state: "ready",
      value: [
        {
          name: "Test GPU",
          vendor: "nvidia",
          dedicated_bytes: 8 * GB,
          dedicated_used_bytes: 2 * GB,
          shared_bytes: 8 * GB,
          shared_used_bytes: 0,
          usage_percent: 50,
          temperature_celsius: 61,
          cuda_cores: 3_840,
          driver_version: "1.2",
        },
      ],
    },
    disks: {
      state: "ready",
      value: [
        {
          number: 0,
          name: "Test disk",
          media: "ssd",
          bus: "nvme",
          size_bytes: 1_000 * GB,
          health: "healthy",
        },
      ],
    },
    volumes: [
      {
        mount: "C:",
        label: null,
        file_system: "NTFS",
        total_bytes: 1_000 * GB,
        free_bytes: 50 * GB,
        disk_number: 0,
      },
      {
        mount: "G:",
        label: "Cloud",
        file_system: "FAT32",
        total_bytes: 100 * GB,
        free_bytes: 60 * GB,
        disk_number: null,
      },
    ],
    board: {
      manufacturer: "Test maker",
      model: "Test board",
      bios_vendor: null,
      bios_version: "F1",
      bios_date: null,
    },
    adapters: {
      state: "ready",
      value: [
        {
          name: "Ethernet",
          description: "Test adapter",
          kind: "ethernet",
          connected: true,
          addresses: ["192.0.2.5"],
          gateways: ["192.0.2.1"],
          dns_servers: ["192.0.2.1"],
          mac_address: "02:00:00:00:00:01",
          link_bits_per_second: 1_000_000_000,
          received_bytes_per_second: 2_048,
          sent_bytes_per_second: null,
        },
      ],
    },
    uptime_seconds: 93_600,
    ...overrides,
  };
}
