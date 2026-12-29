import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";

import { App } from "../../src/app/App";
import type { Exchange } from "../../src/ipc/bindings/Exchange";
import type { HttpRule } from "../../src/ipc/bindings/HttpRule";
import type { HttpStatus } from "../../src/ipc/bindings/HttpStatus";
import type { PacketRow } from "../../src/ipc/bindings/PacketRow";
import type { EditorInput } from "../../src/layout/editors";
import { useEditors } from "../../src/stores/editors";
import { mockBackend } from "./backend";

// Monaco needs a real browser. The end-to-end tests use it.
vi.mock("../../src/components/CodeView", () => ({
  default: ({ label, value }: { label: string; value: string }) => (
    <pre aria-label={label}>{value}</pre>
  ),
}));

const SETTINGS = { port: 8888, windows_proxy: true, decrypt_hosts: [] };
const AUTHORITY = {
  name: "RustRaven inspection abcd",
  fingerprint: "ff",
  expires_at: 1_800_000_000_000_000,
  trusted: false,
  file: "C:\\test\\a.crt",
};
const STOPPED: HttpStatus = { running: null, settings: SETTINGS, authority: null };
const RUNNING: HttpStatus = {
  running: {
    session: 5,
    address: "127.0.0.1:8888",
    decrypt_hosts: [],
    windows_proxy: true,
    hold: null,
    full: false,
  },
  settings: SETTINGS,
  authority: null,
};

const exchange = (id: number, overrides: Partial<Exchange> = {}): Exchange => ({
  id,
  started_at: 1_700_000_000_000_000,
  process: "curl.exe (1)",
  tunnel: false,
  method: "GET",
  url: `http://host${id}.example/`,
  host: `host${id}.example`,
  path: "/",
  request: { headers: [{ name: "accept", value: "*/*" }], body_bytes: 0, body_cut: false },
  status: 200,
  response: { headers: [], body_bytes: 9, body_cut: false },
  state: { state: "done" },
  timing: { connect: null, tls: null, wait: 1_500, receive: 100, total: 2_000 },
  highlight: null,
  hidden: false,
  changes: [],
  effects: [],
  ...overrides,
});

const EMPTY = { content: { kind: "empty" }, bytes: [], notes: [] };
const detail = (of: Exchange) => ({
  exchange: of,
  query: [],
  request_body: EMPTY,
  response_body: { content: { kind: "text", text: '{"a":1}' }, bytes: [123], notes: [] },
});

async function open(input: EditorInput) {
  render(<App />);
  await screen.findByRole("tree", { name: "Explorer" });
  useEditors.getState().open(input);
}

/** Opens the context menu and returns the names of its actions. */
async function menuOf(element: Element): Promise<string[]> {
  await userEvent.pointer({ keys: "[MouseRight]", target: element });
  const menu = await screen.findByRole("menu");
  return within(menu)
    .getAllByRole("menuitem")
    .map((item) => item.textContent ?? "");
}

/** A running proxy that has recorded these. */
const recorded = (exchanges: Exchange[]) => ({
  "http.status": () => RUNNING,
  "http.sessions": () => [],
  "http.list": ({ after }: { after: number }) => ({
    exchanges: after === 0 ? exchanges : [],
    removed: [],
    version: 1,
    total: exchanges.length,
  }),
  "http.get": ({ id }: { id: number }) => detail(exchanges[id] ?? exchange(id)),
});

describe("the HTTP inspector", () => {
  it("captures through the Windows proxy with one click", async () => {
    const trusted = { ...STOPPED, authority: { ...AUTHORITY, trusted: true } };
    const { backend, sent } = mockBackend({
      answers: { "http.status": () => trusted, "http.start": () => RUNNING },
    });
    await open({ type: "http" });
    backend.answers["http.status"] = () => RUNNING;
    await userEvent.click(await screen.findByRole("button", { name: "Start capture" }));
    expect(sent("http.start")).toMatchObject([{ params: SETTINGS }]);
    expect(await screen.findByRole("button", { name: "Stop capture" })).toBeTruthy();
    expect(screen.getByText(/Stopping puts the old setting back/)).toBeTruthy();
    expect(screen.getByText("Capturing, Windows proxy is set")).toBeTruthy();
  });

  it("asks for the certificate when capturing starts", async () => {
    let created = 0;
    let refused = true;
    const status = () => (created > 0 ? { ...STOPPED, authority: AUTHORITY } : STOPPED);
    const { sent } = mockBackend({
      answers: {
        "http.status": status,
        "http.certificate_create": () => {
          created += 1;
          return status();
        },
        "http.certificate_trust": () => {
          if (refused) throw { code: "internal", message: "windows refused" };
          return status();
        },
        "http.start": () => RUNNING,
      },
    });
    await open({ type: "http" });
    await userEvent.click(await screen.findByRole("button", { name: "Start capture" }));
    const dialog = await screen.findByRole("dialog", { name: "Decrypt HTTPS?" });
    expect(sent("http.start")).toHaveLength(0);
    expect(created).toBe(0);

    // Refusing in Windows starts nothing, and a second attempt uses the same certificate.
    await userEvent.click(within(dialog).getByRole("button", { name: "Continue" }));
    expect(await within(dialog).findByRole("alert")).toBeTruthy();
    expect(sent("http.start")).toHaveLength(0);
    refused = false;
    await userEvent.click(within(dialog).getByRole("button", { name: "Continue" }));
    await waitFor(() =>
      expect(sent("http.start")).toMatchObject([{ params: { decrypt_hosts: ["*"] } }]),
    );
    expect(created).toBe(1);
  });

  it("can start without the certificate, or not at all", async () => {
    const { sent } = mockBackend({
      answers: { "http.status": () => STOPPED, "http.start": () => RUNNING },
    });
    await open({ type: "http" });
    const start = await screen.findByRole("button", { name: "Start capture" });
    await userEvent.click(start);
    await userEvent.click(await screen.findByRole("button", { name: "Cancel" }));
    expect(sent("http.start")).toHaveLength(0);
    await userEvent.click(start);
    await userEvent.click(await screen.findByRole("button", { name: "Start without it" }));
    await waitFor(() => expect(sent("http.start")).toMatchObject([{ params: SETTINGS }]));
    expect(sent("http.certificate_create")).toHaveLength(0);
    expect(sent("http.certificate_trust")).toHaveLength(0);
  });

  it("explains decryption before it creates or trusts a certificate", async () => {
    const { sent } = mockBackend({
      answers: {
        "http.status": () => STOPPED,
        "http.certificate_create": () => STOPPED,
        "http.certificate_trust": () => STOPPED,
        "http.configure": () => STOPPED,
      },
    });
    await open({ type: "http" });
    await userEvent.click(await screen.findByLabelText("Decrypt HTTPS"));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText(/could pretend to be any website/)).toBeTruthy();
    expect(sent("http.certificate_create")).toHaveLength(0);
    await userEvent.click(within(dialog).getByRole("button", { name: "Continue" }));
    await waitFor(() =>
      expect(sent("http.configure")).toMatchObject([{ params: { decrypt_hosts: ["*"] } }]),
    );
    expect(sent("http.certificate_trust")).toHaveLength(1);
  });

  it("lets the user choose port, Windows proxy and hosts", async () => {
    const { sent } = mockBackend({
      answers: {
        "http.status": () => ({ ...STOPPED, authority: AUTHORITY }),
        "http.configure": () => STOPPED,
      },
    });
    await open({ type: "http" });
    await userEvent.click(await screen.findByRole("button", { name: "Capture settings" }));
    const form = await screen.findByRole("form", { name: "Capture settings" });
    await userEvent.click(within(form).getByLabelText("Set as Windows proxy while capturing"));
    await userEvent.type(within(form).getByLabelText("Decrypt HTTPS of"), "a.example, -b.example");
    await userEvent.click(within(form).getByRole("button", { name: "Apply" }));
    await waitFor(() =>
      expect(sent("http.configure")).toMatchObject([
        { params: { windows_proxy: false, decrypt_hosts: ["a.example", "-b.example"] } },
      ]),
    );
  });

  it("shows a request in the view that fits, and as a tree", async () => {
    mockBackend({
      answers: recorded([
        exchange(0),
        exchange(1, { hidden: true }),
        exchange(2, { state: { state: "failed", reason: "Not safe" }, status: null }),
      ]),
    });
    await open({ type: "http" });
    const grid = await screen.findByRole("grid", { name: "Requests" });
    fireEvent.click(await within(grid).findByText("host0.example"));
    expect(within(grid).queryByText("host1.example")).toBeNull();
    const response = await screen.findByRole("group", { name: "Response" });
    expect((await within(response).findByLabelText("response body")).textContent).toContain(
      '"a": 1',
    );
    await userEvent.click(within(response).getByRole("tab", { name: "JSON" }));
    expect(await within(response).findByText("a")).toBeTruthy();
    expect(screen.getByText(/1.5 ms waiting/)).toBeTruthy();

    await userEvent.click(screen.getByRole("tab", { name: "Filters" }));
    await userEvent.click(screen.getByLabelText("Show what rules hide"));
    expect(within(grid).getByText("host1.example")).toBeTruthy();
    await userEvent.click(screen.getByLabelText("Show only errors"));
    expect(within(grid).queryByText("host0.example")).toBeNull();
    await userEvent.click(screen.getByRole("tab", { name: "Inspectors" }));
    fireEvent.click(within(grid).getByText("host2.example"));
    expect(await screen.findByText("Not safe")).toBeTruthy();
  });

  it("shows which rules applied, and what they changed", async () => {
    mockBackend({
      answers: {
        ...recorded([
          exchange(0, {
            effects: [
              { rule: "Mark it", text: "highlighted it", part: null, before: null, after: null },
              {
                rule: "Pretend",
                text: "set a header",
                part: { part: "header", message: "request", name: "Accept" },
                before: "text/html",
                after: "*/*",
              },
            ],
          }),
          exchange(1),
        ]),
        "http.rules": () => [
          { name: "Mark it", enabled: true, matching: "all", conditions: [], actions: [] },
          { name: "Pretend", enabled: true, matching: "all", conditions: [], actions: [] },
        ],
      },
    });
    await open({ type: "http" });
    const grid = await screen.findByRole("grid", { name: "Requests" });
    expect(await within(grid).findAllByLabelText("Rules: Mark it, Pretend")).toHaveLength(1);
    fireEvent.click(within(grid).getByText("host0.example"));
    const effects = await screen.findByRole("region", { name: "What rules did" });
    expect(within(effects).getByText("text/html")).toBeTruthy();
    const request = await screen.findByRole("group", { name: "Request" });
    expect(within(request).getByTitle(/Changed by a rule/).textContent).toBe("accept*/*");
    await userEvent.click(within(effects).getByRole("button", { name: "Pretend" }));
    const form = await screen.findByRole("region", { name: "Rule" });
    expect((within(form).getByLabelText("Name") as HTMLInputElement).value).toBe("Pretend");
  });

  it("selects several requests and deletes exactly those after asking", async () => {
    const { sent } = mockBackend({
      answers: {
        ...recorded([0, 1, 2, 3, 4].map((id) => exchange(id))),
        "http.delete_requests": ({ ids }) => ids.length,
      },
    });
    await open({ type: "http" });
    const grid = await screen.findByRole("grid", { name: "Requests" });
    const row = (id: number) => within(grid).getByText(`host${id}.example`);
    const chosen = () =>
      within(grid)
        .getAllByRole("row", { selected: true })
        .map((element) => element.dataset["row"]);
    await within(grid).findByText("host4.example");
    fireEvent.click(row(1));
    fireEvent.click(row(3), { shiftKey: true });
    expect(chosen()).toEqual(["1", "2", "3"]);
    fireEvent.click(row(2), { ctrlKey: true });
    expect(chosen()).toEqual(["1", "3"]);
    expect(screen.getByText("2 of 5 selected")).toBeTruthy();

    // Right-click inside keeps the selection, outside starts a new one.
    expect(await menuOf(row(3))).toContain("Delete 2 selected");
    await userEvent.keyboard("{Escape}");
    expect(chosen()).toEqual(["1", "3"]);
    fireEvent.keyDown(grid, { key: "Delete" });
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText("Delete 2 requests?")).toBeTruthy();
    expect(sent("http.delete_requests")).toHaveLength(0);
    await userEvent.click(within(dialog).getByRole("button", { name: "Delete" }));
    await waitFor(() =>
      expect(sent("http.delete_requests")).toMatchObject([{ params: { session: 5, ids: [1, 3] } }]),
    );

    fireEvent.keyDown(grid, { key: "a", ctrlKey: true });
    expect(chosen()).toHaveLength(5);
    expect(await menuOf(row(0))).toContain("Delete 5 selected");
    await userEvent.keyboard("{Escape}");
    fireEvent.keyDown(grid, { key: "Escape" });
    expect(within(grid).queryAllByRole("row", { selected: true })).toHaveLength(0);
  });

  it("turns the filter page into the filter language", async () => {
    const { sent } = mockBackend({ answers: recorded([exchange(0)]) });
    await open({ type: "http" });
    await userEvent.click(await screen.findByRole("tab", { name: "Filters" }));
    await userEvent.click(screen.getByLabelText("Leave out encrypted connections"));
    await userEvent.type(screen.getByLabelText("Leave out these hosts"), "a.example b.example");
    await waitFor(() =>
      expect(sent("http.list").at(-1)).toMatchObject({
        params: { filter: "-is:tunnel -host:a.example -host:b.example" },
      }),
    );
  });

  it("sends a composed request and shows it", async () => {
    const { sent } = mockBackend({
      answers: { ...recorded([exchange(0)]), "http.compose": () => 0 },
    });
    await open({ type: "http" });
    await userEvent.click(await screen.findByRole("tab", { name: "Composer" }));
    const form = await screen.findByRole("form", { name: "Composer" });
    await userEvent.type(within(form).getByLabelText("Address"), "example.com/a");
    await userEvent.type(within(form).getByLabelText("Headers"), "X-A: 1");
    await userEvent.click(within(form).getByRole("button", { name: "Send" }));
    await waitFor(() =>
      expect(sent("http.compose")).toMatchObject([
        {
          params: {
            method: "GET",
            url: "https://example.com/a",
            headers: [{ name: "X-A", value: "1" }],
          },
        },
      ]),
    );
    expect(await screen.findByRole("region", { name: "Request details" })).toBeTruthy();
  });

  it("lets the user change a held request", async () => {
    const held = exchange(0, { state: { state: "request_paused" }, status: null, response: null });
    const { sent } = mockBackend({
      answers: { ...recorded([held]), "http.answer": () => null },
    });
    await open({ type: "http" });
    fireEvent.click(await screen.findByText("Held"));
    const form = await screen.findByRole("form", { name: "Held message" });
    const address = within(form).getByLabelText("Address");
    await userEvent.clear(address);
    await userEvent.type(address, "http://other.example/");
    await userEvent.click(within(form).getByRole("button", { name: "Send with changes" }));
    await waitFor(() =>
      expect(sent("http.answer")).toMatchObject([
        {
          params: {
            id: 0,
            answer: {
              decision: "continue",
              edited: { url: "http://other.example/", status: null, body: null },
            },
          },
        },
      ]),
    );
  });
});

it("builds an HTTP rule from a template, previews it and shows mistakes", async () => {
  const rule: HttpRule = {
    name: "Mark",
    enabled: true,
    matching: "all",
    conditions: [],
    actions: [{ action: "hide" }],
  };
  const { backend, sent } = mockBackend({
    answers: {
      "http.status": () => RUNNING,
      "http.rules": () => [rule],
      "http.try_rule": () => ({ matching: 3, unsure: 0, total: 10 }),
      "http.rules_save": () => {
        throw { code: "invalid_input", message: "Highlight errors: wrong" };
      },
    },
  });
  await open({ type: "http_rules" });
  await userEvent.click(await screen.findByRole("button", { name: "New rule" }));
  await userEvent.click(await screen.findByRole("option", { name: "Highlight errors" }));
  const form = await screen.findByRole("region", { name: "Rule" });
  expect((within(form).getByLabelText("Name") as HTMLInputElement).value).toBe("Highlight errors");
  expect(await within(form).findByText(/Fits 3 of 10 requests/)).toBeTruthy();
  await userEvent.selectOptions(within(form).getByLabelText("Colour"), "Purple");
  await userEvent.click(screen.getByRole("button", { name: "Save" }));
  expect((await screen.findByRole("alert")).textContent).toBe("Highlight errors: wrong");
  const saved = { rules: [] as HttpRule[] };
  backend.answers["http.rules_save"] = (params) => {
    saved.rules = params.rules;
    return params.rules;
  };
  await userEvent.click(screen.getByRole("button", { name: "Move up" }));
  await userEvent.click(screen.getByRole("button", { name: "Save" }));
  await waitFor(() => expect(sent("http.rules_save")).toHaveLength(2));
  expect(saved.rules).toMatchObject([
    {
      name: "Highlight errors",
      conditions: [{ field: "status", operator: "greater", value: "399" }],
      actions: [{ action: "highlight", color: "purple" }],
    },
    { name: "Mark" },
  ]);
});

describe("packet capture", () => {
  const packet: PacketRow = {
    index: 0,
    time: 1_700_000_000_000_000,
    outgoing: true,
    source: "192.0.2.1:50000",
    destination: "198.51.100.2:443",
    protocol: "TLS",
    length: 3,
    info: "Client hello to a.example",
    flow: 0,
    process: "curl.exe (1)",
  };

  it("offers administrator rights when they are missing", async () => {
    mockBackend({
      answers: {
        "packet.status": () => ({ running: null, ended: null }),
        "packet.sessions": () => [],
        "packet.sources": () => {
          throw { code: "platform", message: "administrator rights are needed" };
        },
      },
    });
    await open({ type: "packets" });
    expect(await screen.findByText(/needs administrator rights/)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Restart as administrator" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Start capture" })).toBeNull();
  });

  it("starts, lists packets, and shows layers and bytes", async () => {
    const running = {
      session: 9,
      started_at: 0,
      size_bytes: 100,
      packets: 1,
      missed: 2,
    };
    const { backend, sent } = mockBackend({
      answers: {
        "packet.status": () => ({ running: null, ended: null }),
        "packet.sessions": () => [],
        "packet.sources": () => [{ id: 4, name: "Ethernet" }],
        "packet.start": () => ({ running, ended: null }),
        "packet.list": ({ after }) => ({
          packets: after === 0 ? [packet] : [],
          next: 1,
          total: 1,
        }),
        "packet.get": () => ({
          packet,
          interface: "Ethernet",
          layers: [
            {
              name: "TLS",
              start: 0,
              length: 3,
              fields: [{ name: "Server name", value: "a.example", start: 1, length: 1 }],
            },
          ],
          bytes: [1, 65, 255],
          flow: null,
        }),
      },
    });
    await open({ type: "packets" });
    await userEvent.selectOptions(await screen.findByLabelText("Network interface"), "Ethernet");
    backend.answers["packet.status"] = () => ({ running, ended: null });
    await userEvent.click(screen.getByRole("button", { name: "Start capture" }));
    expect(sent("packet.start")).toMatchObject([{ params: { source: 4, megabytes: 200 } }]);
    expect(await screen.findByText("2 missed")).toBeTruthy();
    fireEvent.click(await screen.findByText("Client hello to a.example"));
    const details = await screen.findByRole("region", { name: "Packet details" });
    fireEvent.mouseEnter(await within(details).findByRole("button", { name: /Server name/ }));
    expect(within(details).getByText("41").className).toContain("bg-accent");
  });
});

it("keeps the window usable when a page has a fault", async () => {
  const log = vi.spyOn(console, "error").mockImplementation(() => undefined);
  mockBackend({ answers: { "http.rules": () => [{ name: "Damaged" }] } });
  await open({ type: "http_rules" });
  expect((await screen.findByRole("alert")).textContent).toContain("The rest keeps working");
  expect(screen.getByRole("tree", { name: "Explorer" })).toBeTruthy();
  log.mockRestore();
});
