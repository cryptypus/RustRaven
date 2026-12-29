import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";

import { App } from "../../src/app/App";
import type { HttpRule } from "../../src/ipc/bindings/HttpRule";
import { useEditors } from "../../src/stores/editors";
import { howOf, select } from "../../src/utils/multiSelect";
import { mockBackend } from "./backend";

// Monaco needs a real browser. The end-to-end tests use it.
vi.mock("../../src/components/CodeView", () => ({ default: () => null }));

async function show(view: string): Promise<HTMLElement> {
  render(<App />);
  await screen.findByRole("tree", { name: "Explorer" });
  await userEvent.click(screen.getByRole("button", { name: view }));
  return screen.findByRole("tree", { name: view });
}

/** Presses Delete in a tree and agrees. Returns what the question said. */
async function agree(tree: HTMLElement): Promise<string> {
  fireEvent.keyDown(tree, { key: "Delete" });
  const dialog = await screen.findByRole("dialog");
  const text = dialog.textContent ?? "";
  await userEvent.click(within(dialog).getByRole("button", { name: "Delete" }));
  return text;
}

it("selects like Windows does", () => {
  const order = ["a", "b", "c", "d"];
  const none = { ids: new Set<string>(), anchor: undefined };
  const b = select(none, order, "b", "only");
  const range = select(b, order, "d", "range");
  expect([...range.ids]).toEqual(["b", "c", "d"]);
  // A range goes on from where it began, also in the other direction.
  expect([...select(range, order, "a", "range").ids]).toEqual(["a", "b"]);
  expect([...select(range, order, "c", "toggle").ids]).toEqual(["b", "d"]);
  expect([...select(none, order, "c", "range").ids]).toEqual(["c"]);
  expect(howOf({ shiftKey: false, ctrlKey: true })).toBe("toggle");
});

describe("deleting several saved things", () => {
  it("deletes HTTP sessions, and names one that could not be deleted", async () => {
    const day = 86_400_000_000;
    const sessions = [3, 2, 1].map((n) => ({
      id: n * day,
      started_at: n * day,
      ended_at: null,
      exchanges: n,
    }));
    const { sent } = mockBackend({
      answers: {
        "http.sessions": () => sessions,
        "http.delete": ({ session }) => {
          if (session === 2 * day) throw { code: "storage", message: "disk error" };
          return null;
        },
      },
    });
    const tree = await show("HTTP inspector");
    await within(tree).findAllByText(/^1970/);
    // The pages above the sessions are never part of the selection.
    fireEvent.keyDown(tree, { key: "a", ctrlKey: true });
    expect(await agree(tree)).toContain("Delete 3 sessions?");
    await waitFor(() => expect(sent("http.delete")).toHaveLength(3));
    expect(await screen.findByText(/was not deleted: disk error/)).toBeTruthy();
    expect(await screen.findByText("Deleted 2 sessions")).toBeTruthy();
  });

  it("deletes packet captures by their file", async () => {
    const { sent } = mockBackend({
      answers: {
        "packet.sessions": () =>
          [2, 1].map((n) => ({
            session: n,
            started_at: n,
            size_bytes: n * 1_024,
            packets: null,
            missed: 0,
          })),
        "packet.delete": () => null,
      },
    });
    const tree = await show("Monitoring");
    fireEvent.click(await within(tree).findByText("2 KB"), { ctrlKey: true });
    fireEvent.click(within(tree).getByText("1 KB"), { ctrlKey: true });
    await agree(tree);
    await waitFor(() =>
      expect(sent("packet.delete")).toMatchObject([
        { params: { session: 2 } },
        { params: { session: 1 } },
      ]),
    );
  });

  it("always leaves one workspace", async () => {
    const { sent } = mockBackend({ workspaces: { Default: null, Night: null, Old: null } });
    const tree = await show("Workspaces");
    await within(tree).findByText("Old");
    fireEvent.keyDown(tree, { key: "a", ctrlKey: true });
    expect(await agree(tree)).toContain("“Default” stays");
    await waitFor(() =>
      expect(sent("workspace.delete")).toMatchObject([
        { params: { name: "Night" } },
        { params: { name: "Old" } },
      ]),
    );
  });

  it("deletes investigations and saved searches", async () => {
    const investigation = (id: number) => ({
      id,
      name: `Case ${id}`,
      description: "",
      status: "open",
      created_at: 0,
      updated_at: 0,
      evidence: 0,
    });
    const { sent } = mockBackend({
      answers: {
        "investigation.list": () => [investigation(1), investigation(2)],
        "investigation.delete": () => null,
        "search.saved": () => ["a", "b", "c"].map((name) => ({ name, query: `pid:${name}` })),
        "search.delete": () => [],
      },
    });
    const cases = await show("Investigations");
    fireEvent.click(await within(cases).findByText("Case 1"));
    fireEvent.click(within(cases).getByText("Case 2"), { shiftKey: true });
    await agree(cases);
    await waitFor(() => expect(sent("investigation.delete")).toHaveLength(2));

    await userEvent.click(screen.getByRole("button", { name: "Search" }));
    const searches = await screen.findByRole("tree", { name: "Saved searches" });
    fireEvent.click(within(searches).getByText("a"), { ctrlKey: true });
    fireEvent.click(within(searches).getByText("c"), { ctrlKey: true });
    await agree(searches);
    await waitFor(() =>
      expect(sent("search.delete")).toMatchObject([
        { params: { name: "a" } },
        { params: { name: "c" } },
      ]),
    );
  });

  it("switches and removes several HTTP rules until they are saved or discarded", async () => {
    const rule = (name: string): HttpRule => ({
      name,
      enabled: true,
      matching: "all",
      conditions: [],
      actions: [{ action: "hide" }],
    });
    mockBackend({ answers: { "http.rules": () => ["One", "Two", "Three"].map(rule) } });
    render(<App />);
    await screen.findByRole("tree", { name: "Explorer" });
    useEditors.getState().open({ type: "http_rules" });
    const list = await screen.findByRole("list", { name: "HTTP rules" });
    const names = () =>
      within(list)
        .getAllByRole("checkbox")
        .map((box) => [box.getAttribute("aria-label"), (box as HTMLInputElement).checked]);
    fireEvent.click(within(list).getByRole("button", { name: /^One/ }));
    fireEvent.click(within(list).getByRole("button", { name: /^Two/ }), { shiftKey: true });
    await userEvent.click(screen.getByRole("button", { name: "Switch off" }));
    expect(names()).toEqual([
      ["Use One", false],
      ["Use Two", false],
      ["Use Three", true],
    ]);
    await userEvent.click(screen.getByRole("button", { name: "Delete selected" }));
    expect(names()).toEqual([["Use Three", true]]);
    await userEvent.click(screen.getByRole("button", { name: "Discard" }));
    expect(names()).toHaveLength(3);
  });
});
