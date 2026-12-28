import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { cpus, release } from "node:os";

import { expect, type Page } from "@playwright/test";

import { BINARY, test } from "./rustraven";

const tab = (page: Page, name: string) => page.getByRole("tab", { name, exact: true });
const groups = (page: Page) => page.getByRole("region", { name: "Editor group" });

async function goTo(page: Page, text: string) {
  await page.keyboard.press("Control+p");
  await page.getByRole("combobox").fill(text);
  await page.keyboard.press("Enter");
}

test("a split layout with a pinned tab survives a restart", async ({ app }) => {
  let page = await app.start();
  await goTo(page, "Settings");
  await tab(page, "Settings Close Settings").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Pin" }).click();
  await page.keyboard.press("Control+\\");
  await goTo(page, "Processes");
  await expect(groups(page)).toHaveCount(2);
  await page.keyboard.press("Control+j");
  await expect(page.getByRole("region", { name: "Panel", exact: true })).toBeVisible();
  // Saving waits briefly for further changes.
  await page.waitForTimeout(600);
  await app.close();

  page = await app.start();
  await expect(groups(page)).toHaveCount(2);
  await expect(groups(page).first().getByRole("tab").first()).toHaveAccessibleName(
    /Unpin Settings/,
  );
  await expect(groups(page).last().getByRole("grid", { name: "Processes" })).toBeVisible();
  await expect(page.getByRole("region", { name: "Panel", exact: true })).toBeVisible();
});

test("dragging a tab to an edge splits, and back to the tabs merges", async ({ app }) => {
  const page = await app.start();
  await goTo(page, "Settings");
  const body = groups(page).first().getByRole("tabpanel").first();
  const box = await body.boundingBox();
  if (!box) throw new Error("The editor is not visible");
  await tab(page, "Settings Close Settings").dragTo(body, {
    targetPosition: { x: box.width - 20, y: box.height / 2 },
  });
  await expect(groups(page)).toHaveCount(2);
  const editors = groups(page).last().getByRole("tablist", { name: "Editors" });
  await expect(editors.getByRole("tab")).toHaveCount(1);

  await tab(page, "Settings Close Settings").dragTo(tab(page, "Overview Close Overview"), {
    targetPosition: { x: 5, y: 10 },
  });
  await expect(groups(page)).toHaveCount(1);
  await expect(page.getByRole("main").getByRole("tab").first()).toHaveAccessibleName(/Settings/);
});

test("the sidebar and panel resize by dragging", async ({ app }) => {
  const page = await app.start();
  const sidebar = page.getByRole("complementary", { name: "Sidebar" });
  const before = await sidebar.boundingBox();
  const sash = await page.getByRole("separator", { name: "Resize sidebar" }).boundingBox();
  if (!before || !sash) throw new Error("The sidebar is not visible");
  await page.mouse.move(sash.x + 1, 300);
  await page.mouse.down();
  await page.mouse.move(sash.x + 101, 300, { steps: 5 });
  await page.mouse.up();
  const after = await sidebar.boundingBox();
  expect(Math.round((after?.width ?? 0) - before.width)).toBe(100);
});

test("the workbench can be used with the keyboard alone", async ({ app }) => {
  const page = await app.start();
  const pid = String(app.pid);

  await page.keyboard.press("Control+Shift+E");
  // From Overview over Usage to Processes.
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("grid", { name: "Processes" })).toBeVisible();

  await goTo(page, pid);
  await expect(page.getByRole("heading", { name: "rustraven-desktop.exe" })).toBeVisible();
  await page.keyboard.press("Alt+ArrowLeft");
  await expect(page.getByRole("grid", { name: "Processes" })).toBeVisible();
  await page.keyboard.press("Alt+ArrowRight");
  await expect(page.getByText(`Process ${pid}`)).toBeVisible();
  await page.keyboard.press("Control+w");
  await expect(page.getByText(`Process ${pid}`)).toHaveCount(0);

  await page.keyboard.press("Control+Shift+F");
  await page.keyboard.type(`pid:${pid}`);
  await expect(page.getByRole("treeitem", { name: /rustraven-desktop/ })).toBeVisible();

  await page.keyboard.press("Control+`");
  await page.keyboard.type(`process inspect ${pid}`);
  await page.keyboard.press("Enter");
  await expect(page.getByRole("log", { name: "Terminal output" })).toContainText("Children");
});

test("workspaces keep separate layouts", async ({ app }) => {
  const page = await app.start();
  await page.keyboard.press("Control+Shift+P");
  await page.keyboard.type("new workspace");
  await page.keyboard.press("Enter");
  await page.getByLabel("Name", { exact: true }).fill("Triage");
  await page.keyboard.press("Enter");
  const showWorkspaces = () =>
    page.getByRole("button", { name: "Workspaces", exact: true }).first().click();
  await showWorkspaces();
  const inUse = page.getByRole("treeitem").locator(".text-accent");
  await expect(inUse.last()).toHaveText("Triage");
  await page.keyboard.press("Control+\\");
  await expect(groups(page)).toHaveCount(2);

  await page.getByRole("treeitem", { name: "Default" }).click();
  // Each workspace remembers its own sidebar, and this one only shows the Explorer.
  await expect(page.getByRole("tree", { name: "Workspaces" })).toHaveCount(0);
  await showWorkspaces();
  await expect(inUse.last()).toHaveText("Default");
  await expect(groups(page)).toHaveCount(1);
  await page.getByRole("treeitem", { name: "Triage" }).click();
  await expect(groups(page)).toHaveCount(2);
});

test("a changed shortcut is written to the settings file and survives a restart", async ({
  app,
}) => {
  let page = await app.start();
  await goTo(page, "Keyboard shortcuts");
  await page.getByLabel("Filter commands").fill("Toggle Sidebar");
  await page.getByRole("button", { name: "Change shortcut for Toggle Sidebar" }).click();
  await page.keyboard.press("Control+Alt+K");
  await expect(page.getByText("Ctrl+Alt+K")).toBeVisible();
  await app.close();

  page = await app.start();
  await page.keyboard.press("Control+Alt+K");
  await expect(page.getByRole("tree", { name: "Explorer" })).toHaveCount(0);
});

test("the overview reads this computer", async ({ app }) => {
  const page = await app.start();
  const card = (kind: RegExp) => page.getByRole("region", { name: kind }).first();
  await expect(card(/^Processor: /)).toContainText(`Threads${cpus().length}`);
  await expect(card(/^Memory: /).getByRole("meter")).toBeVisible();
  await expect(card(/^Windows: Windows/)).toContainText(release());
  await expect(page.getByText("Could not be read")).toHaveCount(0);
});

test("a process leads to its file and back", async ({ app }) => {
  const page = await app.start();
  await goTo(page, "Processes");
  await page.getByLabel("Filter processes").fill(String(app.pid));
  await page.getByTitle("rustraven-desktop.exe").click({ button: "right" });
  await page.getByRole("menuitem", { name: "View file properties" }).click();
  await expect(page.getByText("Windows program", { exact: true }).first()).toBeVisible();
  await page.getByRole("button", { name: "Analyze", exact: true }).click();
  const expected = createHash("sha256").update(readFileSync(BINARY)).digest("hex");
  await expect(page.getByText(expected)).toBeVisible();
  await page.getByRole("button", { name: `rustraven-desktop.exe ${app.pid}` }).click();
  await expect(page.getByText(`Process ${app.pid}`)).toBeVisible();
});

test("sidebar views open below each other and survive a restart", async ({ app }) => {
  let page = await app.start();
  const sections = () => page.getByRole("complementary", { name: "Sidebar" }).getByRole("region");
  await page.getByRole("button", { name: "Monitoring", exact: true }).click();
  await expect(sections()).toHaveCount(2);
  const [upper, lower] = [
    await sections().first().boundingBox(),
    await sections().last().boundingBox(),
  ];
  await sections()
    .last()
    .getByRole("button", { name: "Monitoring", exact: true })
    .dragTo(sections().first(), { targetPosition: { x: 60, y: 5 } });
  await expect(sections().first()).toHaveAccessibleName("Monitoring");
  expect(lower?.y).toBeGreaterThanOrEqual((upper?.y ?? 0) + (upper?.height ?? 0) - 1);
  // Saving waits briefly for further changes.
  await page.waitForTimeout(600);
  await app.close();

  page = await app.start();
  await expect(sections().first()).toHaveAccessibleName("Monitoring");
  await expect(sections().last()).toHaveAccessibleName("Explorer");
});
