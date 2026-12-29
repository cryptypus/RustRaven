import { spawn } from "node:child_process";

import { expect, type Page } from "@playwright/test";

import { test } from "./rustraven";

const RULE = `schema: 1
id: ping-started
name: Ping was started
description: Someone checked whether a computer answers.
version: 1
severity: medium
severity_reason: Rare in everyday use.
confidence: 60
source: process_created
conditions:
  all:
    - field: process.name
      operator: equals
      value: ping.exe
false_positives: Administrators use it.
`;

async function goTo(page: Page, text: string) {
  await page.keyboard.press("Control+p");
  await page.getByRole("combobox").last().fill(text);
  await page.getByRole("option", { name: text }).first().waitFor();
  await page.keyboard.press("Enter");
}

/** Pastes like a user, because typed lines would be indented by the editor. */
async function replaceRule(page: Page, text: string) {
  await page.locator(".monaco-editor .view-lines").click();
  await page.keyboard.press("Control+a");
  await page.evaluate((pasted) => {
    const clipboardData = new DataTransfer();
    clipboardData.setData("text/plain", pasted);
    document.activeElement?.dispatchEvent(
      new ClipboardEvent("paste", { clipboardData, bubbles: true, cancelable: true }),
    );
  }, text);
}

test("a rule raises an alert that becomes evidence and survives a restart", async ({ app }) => {
  let page = await app.start();
  await page.keyboard.press("Control+Shift+D");
  await page.getByRole("button", { name: "New rule" }).click();
  const save = page.getByRole("button", { name: "Save", exact: true });

  await replaceRule(page, "schema: 1\nid: x\n");
  await expect(page.getByText(/A rule needs `severity`/)).toBeVisible();
  await expect(save).toBeDisabled();
  await replaceRule(page, RULE);
  await save.click();
  await expect(page.getByRole("tab", { name: /ping-started/ })).toBeVisible();
  await expect(page.getByRole("tab", { name: /New rule/ })).toHaveCount(0);

  // Long enough to be seen by the process list, which is read every two seconds.
  spawn("C:\\Windows\\System32\\PING.EXE", ["-n", "6", "127.0.0.1"], { stdio: "ignore" });
  // Other rules may have found something in what this computer logged earlier.
  await page.getByRole("button", { name: /\d new alert/ }).click({ timeout: 20_000 });
  const alerts = page.getByRole("grid", { name: "Alerts" });
  await alerts.getByText("Ping was started").dblclick({ timeout: 20_000 });
  await expect(page.getByText("Rare in everyday use.")).toBeVisible();
  await expect(page.getByText("PING.EXE", { exact: true }).first()).toBeVisible();

  await page.getByRole("button", { name: "Add to investigation" }).click();
  await page.getByRole("option", { name: /New investigation/ }).click();
  await page.getByRole("dialog").getByRole("textbox").fill("Who asked");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("heading", { name: "Who asked" })).toBeVisible();
  await page.getByLabel("Note", { exact: true }).fill("It was a test.");
  await page.getByRole("button", { name: "Add note" }).click();
  await expect(page.getByText("It was a test.")).toBeVisible();
  await page.waitForTimeout(600);
  await app.close();

  page = await app.start();
  await expect(page.getByRole("heading", { name: "Who asked" })).toBeVisible();
  await expect(page.getByText("It was a test.")).toBeVisible();
  await expect(page.getByText(/was changed after it was collected/)).toHaveCount(0);
});

test("events, network, services and collection show this computer", async ({ app }) => {
  const page = await app.start();
  await page.keyboard.press("Control+Shift+L");
  const events = page.getByRole("grid", { name: "Events" });
  await expect(events.getByText("Log record").first()).toBeVisible({ timeout: 20_000 });
  await events.getByRole("row").nth(1).dblclick();
  await expect(page.getByRole("heading", { name: "Fields" })).toBeVisible();

  await goTo(page, "Network");
  const network = page.getByRole("grid", { name: "Network connections" });
  await expect(
    network.getByText("Listening").or(network.getByText("Connected")).first(),
  ).toBeVisible();

  await goTo(page, "Services");
  await page.getByLabel("Filter services").fill("EventLog");
  await expect(page.getByRole("grid", { name: "Services" }).getByText("Running")).toBeVisible({
    timeout: 20_000,
  });

  await page.keyboard.press("Control+,");
  await page.getByRole("tab", { name: "Collection" }).click();
  await page.getByRole("checkbox", { name: "Services" }).click();
  await expect(page.getByText("Off", { exact: true })).toBeVisible();
});
