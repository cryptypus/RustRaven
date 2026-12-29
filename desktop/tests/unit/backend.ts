import { mockIPC, mockWindows } from "@tauri-apps/api/mocks";

import type { ConfigView } from "../../src/ipc/bindings/ConfigView";
import type { Connection } from "../../src/ipc/bindings/Connection";
import type { FileProperties } from "../../src/ipc/bindings/FileProperties";
import type { HardwareReport } from "../../src/ipc/bindings/HardwareReport";
import type { IpcError } from "../../src/ipc/bindings/IpcError";
import type { ProcessInfo } from "../../src/ipc/bindings/ProcessInfo";
import type { Request } from "../../src/ipc/bindings/Request";
import type { SystemStatus } from "../../src/ipc/bindings/SystemStatus";
import { childOf, configFixture, hardwareFixture, processFixture, statusFixture } from "./fixtures";

type Method = Request["method"];
type ParamsOf<M extends Method> =
  Extract<Request, { method: M }> extends { params: infer P } ? P : undefined;

interface Backend {
  status: SystemStatus;
  settings: ConfigView;
  processes: ProcessInfo[];
  hardware: HardwareReport;
  workspaces: Record<string, unknown>;
  failWith?: IpcError;
  /** Answers that replace or add to the usual ones. */
  answers: { [M in Method]?: (params: ParamsOf<M>) => unknown };
}

export const CONNECTION: Connection = {
  pid: 20,
  protocol: "tcp",
  local: { address: "192.0.2.5", port: 50_000 },
  remote: { address: "2001:db8::7", port: 443 },
  state: "established",
};

export const FILE: FileProperties = {
  path: "C:\\test\\child.exe",
  name: "child.exe",
  folder: false,
  size_bytes: 2_048,
  created_at: null,
  modified_at: null,
  read_only: false,
  executable: {
    architecture: "x64",
    subsystem: "Console program",
    library: false,
    sections: 5,
  },
  version: null,
};

/** Stands in for the Rust side and records what the interface asked for. */
export function mockBackend(overrides: Partial<Backend> = {}) {
  const parent = processFixture(10, "parent.exe");
  const backend: Backend = {
    status: statusFixture(),
    settings: configFixture(),
    processes: [parent, processFixture(20, "child.exe", childOf(parent))],
    hardware: hardwareFixture(),
    workspaces: { Default: null },
    answers: {},
    ...overrides,
  };
  const requests: Request[] = [];

  const answer = (request: Request): unknown => {
    const names = () => Object.keys(backend.workspaces).map((name) => ({ name, last_used_at: 0 }));
    const own = backend.answers[request.method] as ((params: unknown) => unknown) | undefined;
    if (own) return own("params" in request ? request.params : undefined);
    switch (request.method) {
      case "system.status":
        return backend.status;
      case "http.status":
        return {
          running: null,
          settings: { port: 8888, windows_proxy: true, decrypt_hosts: [] },
          authority: null,
        };
      case "http.sessions":
      case "packet.sessions":
        return [];
      case "config.update":
        backend.settings = { ...backend.settings, config: request.params };
        return backend.settings;
      case "config.get":
        return backend.settings;
      case "database.check":
        return { checked_at: 0, duration_ms: 4, problems: [] };
      case "process.list":
        return { taken_at: 0, processes: backend.processes };
      case "search.run":
        return {
          processes: backend.processes,
          total_processes: backend.processes.length,
          connections: [{ connection: CONNECTION, process: backend.processes[1] }],
          total_connections: 1,
          events: [],
          alerts: [],
        };
      case "hardware.read":
        return backend.hardware;
      case "network.connections":
        return request.params.pid === 20 ? [CONNECTION] : [];
      case "file.properties":
        return FILE;
      case "file.hash":
        return "abc123";
      case "file.analyze":
        return {
          path: request.params.path,
          size_bytes: 2_048,
          sha256: "abc123",
          entropy: 6.5,
          signature: { state: "unsigned" },
          executable: null,
          findings: [
            {
              title: "Can write and run the same memory",
              evidence: "Section .text",
              location: ".text",
              reasoning: "Unusual for a compiler",
              severity: "medium",
              confidence: 60,
            },
          ],
        };
      case "file.icon":
        return request.params.path.includes("child") ? [137, 80, 78, 71] : null;
      case "app.action":
      case "file.reveal":
        return null;
      case "console.run":
        return { text: `ran ${request.params.line}`, success: true };
      case "process.details":
        return {
          key: request.params.key,
          command_line: { state: "known", value: "child.exe --test" },
          user: { state: "access_denied" },
          architecture: { state: "known", value: "x64" },
          integrity: { state: "known", value: "medium" },
          elevated: { state: "known", value: false },
          package: { state: "known", value: null },
        };
      case "process.history":
        return { record: null, children: [] };
      case "logs.read":
      case "alert.list":
      case "alert.incidents":
      case "collector.list":
      case "collector.channels":
      case "extension.list":
      case "indicator.lists":
      case "investigation.list":
      case "network.list":
      case "process.ended":
      case "rule.list":
      case "search.saved":
      case "service.list":
        return [];
      case "event.activity":
        return [];
      case "event.query":
        return { events: [], next: null };
      case "workspace.list":
        return names();
      case "workspace.open": {
        const name = request.params.name ?? "Default";
        return { name, layout: backend.workspaces[name] };
      }
      case "workspace.create":
      case "workspace.save":
        backend.workspaces[request.params.name] = request.params.layout;
        return request.method === "workspace.save" ? null : names();
      case "workspace.rename":
      case "workspace.delete":
        return names();
      default:
        throw new Error(`The test gives no answer to ${request.method}`);
    }
  };

  mockWindows("main");
  mockIPC((command, payload) => {
    if (command !== "ipc_request") return false;
    const { request } = payload as { request: Request };
    requests.push(request);
    // Tauri rejects with the serialized error, which is not an Error instance.
    if (backend.failWith) return Promise.reject(backend.failWith as unknown as Error);
    return { method: request.method, result: answer(request) };
  });
  return {
    backend,
    sent: (method: Request["method"]) => requests.filter((request) => request.method === method),
  };
}
