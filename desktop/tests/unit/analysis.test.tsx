import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";

import { App } from "../../src/app/App";
import type { Alert } from "../../src/ipc/bindings/Alert";
import type { CollectorStatus } from "../../src/ipc/bindings/CollectorStatus";
import type { Finding } from "../../src/ipc/bindings/Finding";
import type { Investigation } from "../../src/ipc/bindings/Investigation";
import type { RuleSummary } from "../../src/ipc/bindings/RuleSummary";
import type { ServiceInfo } from "../../src/ipc/bindings/ServiceInfo";
import type { StoredEvent } from "../../src/ipc/bindings/StoredEvent";
import type { EditorInput } from "../../src/layout/editors";
import { useEditors } from "../../src/stores/editors";
import { openEvents, openSettings } from "../../src/stores/navigation";
import { mockBackend } from "./backend";
import { statusFixture } from "./fixtures";

// Monaco needs a real browser. The end-to-end tests use it.
vi.mock("../../src/rules/RuleEditor", () => ({ default: () => <p>Rule editor</p> }));

const EVENT: StoredEvent = {
  id: 7,
  kind: "process_created",
  severity: "info",
  source: { collector: "processes", provider: "Process list", event_id: 1 },
  occurred_at: 1_700_000_000_000_000,
  recorded_at: 1_700_000_000_000_000,
  process: { pid: 20, created_filetime: "20" },
  summary: "child.exe was started by parent.exe",
  normalized: { "process.name": "child.exe", "process.pid": 20 },
  raw: "<Event><System><EventID>1</EventID></System></Event>",
};

const FINDING: Finding = {
  rule_id: "test-rule",
  rule_name: "Test rule",
  rule_version: 1,
  severity: "high",
  confidence: 80,
  occurred_at: EVENT.occurred_at,
  summary: "Test rule: child.exe was started by parent.exe",
  matched: [
    {
      field: "process.name",
      operator: "ends_with",
      expected: ".exe",
      actual: "child.exe",
      event_id: 7,
    },
  ],
  event_ids: [7],
  entities: [{ kind: "file", id: "c:\\test\\child.exe", label: "C:\\test\\child.exe" }],
  evidence: {},
  severity_reason: "It is only a test.",
  false_positives: "Every test.",
};

const ALERT: Alert = {
  id: 3,
  rule_id: "test-rule",
  rule_name: "Test rule",
  severity: "high",
  confidence: 80,
  status: "new",
  summary: FINDING.summary,
  occurred_at: EVENT.occurred_at,
  created_at: EVENT.occurred_at,
  finding: FINDING,
};

const RULE: RuleSummary = {
  id: "test-rule",
  name: "Test rule",
  description: "Finds tests",
  severity: "high",
  confidence: 80,
  enabled: true,
  origin: { from: "built_in" },
  tags: ["testing"],
};

const COLLECTOR: CollectorStatus = {
  id: "processes",
  info: { name: "Processes", description: "Programs that start", requirement: null, kinds: [] },
  state: { state: "running" },
  events: 1,
  events_per_second: 0,
  last_event_at: null,
  errors: 0,
  last_error: null,
};

const GRAPH = {
  nodes: [
    { entity: { kind: "alert", id: "3", label: "Test rule" }, relations: 1, distance: 0 },
    { entity: FINDING.entities[0], relations: 1, distance: 1 },
  ],
  edges: [],
  truncated: false,
};

async function open(input: EditorInput) {
  render(<App />);
  await screen.findByRole("tree", { name: "Explorer" });
  useEditors.getState().open(input);
}

describe("events", () => {
  it("shows them newest first and opens one with its fields and original record", async () => {
    mockBackend({
      answers: {
        "event.query": () => ({
          events: [{ ...EVENT, id: 8, summary: "Newer" }, EVENT],
          next: null,
        }),
        "event.get": ({ id }) => ({ ...EVENT, id }),
      },
    });
    await open({ type: "events" });
    const grid = await screen.findByRole("grid", { name: "Events" });
    await within(grid).findByText("Newer");
    const row = within(grid).getByText(EVENT.summary);
    fireEvent.doubleClick(row);
    expect(await screen.findByRole("heading", { name: EVENT.summary })).toBeTruthy();
    expect(screen.getByText("process.name")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Show" }));
    expect(screen.getByText(/<EventID>1<\/EventID>/)).toBeTruthy();
  });

  it("asks the backend for the chosen words, kind, severity and entity", async () => {
    const { sent } = mockBackend();
    await open({ type: "overview" });
    openEvents({ kind: "process", id: "20:20", label: "child.exe" });
    await userEvent.type(await screen.findByLabelText("Search events"), "denied");
    await userEvent.selectOptions(screen.getByLabelText("Kind"), "Process started");
    await userEvent.selectOptions(screen.getByLabelText("Severity"), "Medium and above");
    await waitFor(() =>
      expect(sent("event.query").at(-1)).toMatchObject({
        params: {
          filter: {
            text: "denied",
            kinds: ["process_created"],
            min_severity: "medium",
            entity: { kind: "process", id: "20:20" },
          },
        },
      }),
    );
    await userEvent.click(screen.getByRole("button", { name: "Show events of everything" }));
    await waitFor(() =>
      expect(sent("event.query").at(-1)).toMatchObject({ params: { filter: { entity: null } } }),
    );
  });

  it("adds new ones while live, and stops when paused", async () => {
    const events = [EVENT];
    mockBackend({ answers: { "event.query": () => ({ events: [...events], next: null }) } });
    await open({ type: "events" });
    await screen.findByText(EVENT.summary);
    events.unshift({ ...EVENT, id: 9, summary: "Just happened" });
    expect(await screen.findByText("Just happened", {}, { timeout: 4_000 })).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Pause" }));
    events.unshift({ ...EVENT, id: 10, summary: "Unseen" });
    await new Promise((resolve) => setTimeout(resolve, 2_000));
    expect(screen.queryByText("Unseen")).toBeNull();
  }, 10_000);
});

describe("alerts", () => {
  const answers = {
    "alert.list": () => [ALERT],
    "alert.get": () => ({ alert: ALERT, events: [EVENT] }),
    "graph.around": () => GRAPH,
  };

  it("counts new ones in the explorer and the status bar", async () => {
    mockBackend({ status: statusFixture({ new_alerts: 1 }), answers });
    await open({ type: "alerts" });
    await userEvent.click(screen.getByRole("button", { name: "Monitoring" }));
    expect(await screen.findByRole("treeitem", { name: /Alerts.*1/ })).toBeTruthy();
    expect(screen.getByRole("button", { name: /1 new alert/ })).toBeTruthy();
  });

  it("explains why one was raised, and changes its status", async () => {
    const { sent } = mockBackend({ answers: { ...answers, "alert.status": () => null } });
    await open({ type: "alerts" });
    fireEvent.doubleClick(await screen.findByText("Test rule", { selector: "[role=grid] *" }));
    expect(await screen.findByRole("heading", { name: "Test rule" })).toBeTruthy();
    expect(screen.getByText(/It is only a test/)).toBeTruthy();
    expect(screen.getByText("Every test.")).toBeTruthy();
    expect(screen.getByText("ends with")).toBeTruthy();
    await userEvent.selectOptions(screen.getByLabelText("Status"), "False alarm");
    await waitFor(() =>
      expect(sent("alert.status")).toMatchObject([{ params: { id: 3, status: "false_positive" } }]),
    );
  });
});

describe("rules", () => {
  it("filters and switches rules", async () => {
    const { sent } = mockBackend({
      answers: {
        "rule.list": () => [RULE, { ...RULE, id: "other", name: "Other", tags: [] }],
        "rule.switch": () => null,
      },
    });
    await open({ type: "rules" });
    await screen.findByText("Other");
    await userEvent.type(screen.getByLabelText("Filter rules"), "testing");
    expect(screen.queryByText("Other")).toBeNull();
    await userEvent.click(screen.getByRole("checkbox", { name: "Use Test rule" }));
    await waitFor(() =>
      expect(sent("rule.switch")).toMatchObject([{ params: { id: "test-rule", enabled: false } }]),
    );
  });
});

describe("investigations", () => {
  const investigation: Investigation = {
    summary: {
      id: 1,
      name: "Case",
      description: "",
      status: "open",
      created_at: 0,
      updated_at: 0,
      evidence: 1,
    },
    evidence: [
      {
        id: 5,
        kind: "event",
        title: EVENT.summary,
        source: "Process list",
        occurred_at: EVENT.occurred_at,
        collected_at: EVENT.occurred_at,
        content: EVENT,
        sha256: "ab",
        intact: false,
      },
    ],
    notes: [],
    exports: [],
  };

  it("says when stored evidence was changed, and takes notes", async () => {
    const { sent } = mockBackend({
      answers: {
        "investigation.list": () => [investigation.summary],
        "investigation.get": () => ({ investigation, graph: GRAPH }),
        "note.save": () => null,
      },
    });
    await open({ type: "investigation", id: 1, name: "Case" });
    expect(await screen.findByText(/was changed after it was collected/)).toBeTruthy();
    await userEvent.type(screen.getByLabelText("Note"), "Look again");
    await userEvent.click(screen.getByRole("button", { name: "Add note" }));
    await waitFor(() =>
      expect(sent("note.save")).toMatchObject([
        { params: { investigation: 1, note: null, text: "Look again" } },
      ]),
    );
  });

  it("starts one from an event and adds the event to it", async () => {
    const { sent } = mockBackend({
      answers: {
        "event.get": () => EVENT,
        "investigation.create": () => investigation.summary,
        "evidence.add": () => investigation.evidence[0],
        "investigation.get": () => ({ investigation, graph: GRAPH }),
      },
    });
    await open({ type: "event", id: 7 });
    await userEvent.click(await screen.findByRole("button", { name: "Add to investigation" }));
    await userEvent.click(await screen.findByRole("option", { name: /New investigation/ }));
    const dialog = await screen.findByRole("dialog");
    await userEvent.type(within(dialog).getByRole("textbox"), "Case");
    await userEvent.click(within(dialog).getByRole("button", { name: "Create" }));
    expect(await screen.findByRole("heading", { name: "Case" })).toBeTruthy();
    expect(sent("evidence.add")).toMatchObject([
      { params: { investigation: 1, source: { kind: "event", id: 7 } } },
    ]);
  });
});

describe("services", () => {
  it("separates drivers and says when Windows refuses a value", async () => {
    const service: ServiceInfo = {
      name: "TestSvc",
      display_name: "Test service",
      kind: "service",
      state: "running",
      pid: 20,
      start: { state: "known", value: "automatic" },
      command: { state: "access_denied" },
      account: { state: "known", value: "LocalSystem" },
      description: { state: "known", value: null },
    };
    mockBackend({
      answers: {
        "service.list": () => [
          service,
          { ...service, name: "TestDrv", display_name: "Test driver", kind: "driver" },
        ],
      },
    });
    await open({ type: "services" });
    expect(await screen.findByText("Test service")).toBeTruthy();
    expect(screen.getByText("Access denied")).toBeTruthy();
    expect(screen.queryByText("Test driver")).toBeNull();
    await userEvent.selectOptions(screen.getByLabelText("Kind"), "Drivers");
    expect(await screen.findByText("Test driver")).toBeTruthy();
  });
});

describe("collection settings", () => {
  it("say why a source is not available, and add a channel", async () => {
    const { sent } = mockBackend({
      answers: {
        "collector.list": () => [
          COLLECTOR,
          { ...COLLECTOR, id: "etw", state: { state: "unavailable", reason: "Needs rights" } },
        ],
      },
    });
    await open({ type: "overview" });
    openSettings("collection");
    expect(await screen.findByText("Needs rights")).toBeTruthy();
    expect(screen.getByText("1 event")).toBeTruthy();
    await userEvent.type(screen.getByLabelText("Add to event log channels"), "Security{Enter}");
    await waitFor(() =>
      expect(sent("config.update")).toMatchObject([
        { params: { collection: { channels: ["System", "Security"] } } },
      ]),
    );
  });

  it("tell the user what a download reveals before it starts", async () => {
    const { sent } = mockBackend({ answers: { "indicator.download": () => [] } });
    await open({ type: "overview" });
    openSettings("library");
    await userEvent.click(await screen.findByRole("button", { name: "Download" }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText(/The server learns your network address/)).toBeTruthy();
    expect(sent("indicator.download")).toHaveLength(0);
  });
});
