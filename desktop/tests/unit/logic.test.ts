import { describe, expect, it } from "vitest";

import { COMMANDS } from "../../src/commands/commands";
import { chordOf } from "../../src/commands/keys";
import { commandFor, shortcutFor } from "../../src/commands/shortcuts";
import { ancestry, arrange, type Arrangement } from "../../src/processes/arrange";
import { reuseUnchanged } from "../../src/stores/processes";
import { formatDuration, formatLinkSpeed, formatStarted } from "../../src/utils/format";
import { fuzzyFilter, fuzzyScore } from "../../src/utils/fuzzy";
import { childOf, processFixture } from "./fixtures";

const press = (key: string, code: string, modifiers = "") => ({
  key,
  code,
  ctrlKey: modifiers.includes("c"),
  altKey: modifiers.includes("a"),
  shiftKey: modifiers.includes("s"),
  metaKey: modifiers.includes("w"),
});

describe("key names", () => {
  it.each([
    [press("P", "KeyP", "cs"), "Ctrl+Shift+P"],
    [press("`", "Backquote", "c"), "Ctrl+`"],
    [press("|", "Backslash", "cs"), "Ctrl+Shift+\\"],
    [press("Tab", "Tab", "cs"), "Ctrl+Shift+Tab"],
    [press("ArrowLeft", "ArrowLeft", "a"), "Alt+Left"],
    [press("F6", "F6"), "F6"],
    [press("!", "Digit1", "cs"), "Ctrl+Shift+1"],
    // On a French keyboard the key marked A is where Q is on a US one.
    [press("a", "KeyQ", "c"), "Ctrl+A"],
    // Keys from on-screen keyboards and remapping tools have no code.
    [press(",", "", "c"), "Ctrl+,"],
    [press("ArrowLeft", "", "a"), "Alt+Left"],
    [press("Tab", "", "c"), "Ctrl+Tab"],
  ])("%o is %s", (event, expected) => {
    expect(chordOf(event)).toBe(expected);
  });

  it.each([
    press("a", "KeyA"),
    press("A", "KeyA", "s"),
    press("Control", "ControlLeft", "c"),
    press("e", "KeyE", "w"),
  ])("%o is not a shortcut", (event) => {
    expect(chordOf(event)).toBeUndefined();
  });
});

describe("shortcuts", () => {
  it("has no two commands with the same default or id", () => {
    const keys = COMMANDS.flatMap((command) => command.keys ?? []);
    expect(new Set(keys).size).toBe(keys.length);
    expect(new Set(COMMANDS.map((command) => command.id)).size).toBe(COMMANDS.length);
  });

  it("prefers the user's choice, and an empty one disables the default", () => {
    const overrides = { "view.sidebar": "Ctrl+Alt+S", "view.panel": "" };
    expect(commandFor("Ctrl+Alt+S", overrides)).toBe("view.sidebar");
    expect(commandFor("Ctrl+B", overrides)).toBeUndefined();
    expect(shortcutFor("view.panel", overrides)).toBeUndefined();
    expect(shortcutFor("editor.close", overrides)).toBe("Ctrl+W");
  });
});

describe("fuzzy search", () => {
  const names = ["svchost.exe", "SearchHost.exe", "explorer.exe", "Open Search"];

  it("ranks matches at the start, then at word starts", () => {
    expect(fuzzyFilter("search", names, String)).toEqual(["SearchHost.exe", "Open Search"]);
    expect(fuzzyFilter("sehost", names, String)).toEqual(["SearchHost.exe"]);
    expect(fuzzyFilter("explr", names, String)).toEqual(["explorer.exe"]);
  });

  it("needs every character in order", () => {
    expect(fuzzyScore("xyz", "explorer.exe")).toBeUndefined();
    expect(fuzzyFilter("", names, String)).toBe(names);
  });
});

describe("process tree", () => {
  const root = processFixture(1, "root.exe");
  const child = processFixture(2, "child.exe", childOf(root));
  const grandchild = processFixture(3, "grandchild.exe", childOf(child));
  const orphan = processFixture(4, "orphan.exe", { parent: { state: "ended", pid: 99 } });
  const all = [root, child, grandchild, orphan];
  const base: Arrangement = {
    mode: "tree",
    filter: "",
    sort: { column: "pid", descending: false },
    collapsed: new Set(),
  };
  const shape = (change: Partial<Arrangement>) =>
    arrange(all, { ...base, ...change }).map(
      ({ depth, process, context }) => `${depth} ${process.name}${context ? " (context)" : ""}`,
    );

  it("nests children and keeps orphans at the top level", () => {
    expect(shape({})).toEqual(["0 root.exe", "1 child.exe", "2 grandchild.exe", "0 orphan.exe"]);
  });

  it("sorts among siblings only", () => {
    expect(shape({ sort: { column: "name", descending: true } })).toEqual([
      "0 root.exe",
      "1 child.exe",
      "2 grandchild.exe",
      "0 orphan.exe",
    ]);
    expect(shape({ sort: { column: "pid", descending: true } })[0]).toBe("0 orphan.exe");
  });

  it("hides what is below a collapsed process", () => {
    expect(shape({ collapsed: new Set(["1:1"]) })).toEqual(["0 root.exe", "0 orphan.exe"]);
  });

  it("keeps the parents of what matches a filter, even when collapsed", () => {
    expect(shape({ filter: "grand", collapsed: new Set(["1:1"]) })).toEqual([
      "0 root.exe (context)",
      "1 child.exe (context)",
      "2 grandchild.exe",
    ]);
  });

  it("lists matches by name, path or exact ID", () => {
    const list = (filter: string) => shape({ mode: "list", filter });
    expect(list("CHILD")).toEqual(["0 child.exe", "0 grandchild.exe"]);
    expect(list("test\\orphan")).toEqual(["0 orphan.exe"]);
    expect(list("4")).toEqual(["0 orphan.exe"]);
  });

  it("follows ancestors up to one that has ended", () => {
    expect(ancestry(grandchild, all).ancestors).toEqual([root, child]);
    expect(ancestry(orphan, all)).toEqual({ ancestors: [], endedPid: 99 });
  });

  it("reuses unchanged entries but not those of a reused PID", () => {
    const changed = { ...child, threads: 9 };
    const reused = { ...orphan, key: { pid: 4, created_filetime: "777" } };
    const next = reuseUnchanged(all, [structuredClone(root), changed, reused]);
    expect(next[0]).toBe(root);
    expect(next[1]).toBe(changed);
    expect(next[2]).toBe(reused);
  });
});

describe("formatting", () => {
  it("shows only the time for today", () => {
    const now = new Date(2026, 5, 10, 18);
    const at = (day: number) => new Date(2026, 5, day, 9, 5, 7).getTime() * 1000;
    expect(formatStarted(at(10), now)).toBe("09:05:07");
    expect(formatStarted(at(9), now)).toBe("2026-06-09");
  });

  it("shows the two largest units of a duration", () => {
    expect(formatDuration(93_600)).toBe("1 d 2 h");
    expect(formatDuration(3_700)).toBe("1 h 1 min");
    expect(formatDuration(20)).toBe("less than a minute");
  });

  it("counts link speeds in bits", () => {
    expect(formatLinkSpeed(100_000_000)).toBe("100 Mbps");
    expect(formatLinkSpeed(2_500_000_000)).toBe("2.5 Gbps");
  });
});
