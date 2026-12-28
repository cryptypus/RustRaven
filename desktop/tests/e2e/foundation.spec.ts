import { mkdirSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { hostname } from "node:os";
import path from "node:path";

import { expect } from "@playwright/test";

import { test } from "./rustraven";

test("shows this computer and a healthy database", async ({ app }) => {
  const page = await app.start();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText(new RegExp(hostname(), "i"));
  await expect(page.getByRole("contentinfo")).not.toContainText("problem");
  await page.getByRole("button", { name: "Settings" }).click();
  await page.getByRole("tab", { name: "Database" }).click();
  await page.getByRole("button", { name: "Check database" }).click();
  await expect(page.getByText(/No damage found/)).toBeVisible();
});

test("a saved theme survives a restart", async ({ app }) => {
  let page = await app.start();
  await page.keyboard.press("Control+,");
  await page.getByLabel("Theme").selectOption("light");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  const closing = Date.now();
  expect(await app.close()).toBe(0);
  expect(Date.now() - closing).toBeLessThan(10_000);

  page = await app.start();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
});

test("a broken settings file is reported and left alone", async ({ app }) => {
  const file = path.join(app.data, "config.toml");
  mkdirSync(app.data, { recursive: true });
  writeFileSync(file, "broken [");
  const page = await app.start();
  await expect(page.getByText("1 problem")).toBeVisible();
  await page.keyboard.press("Control+,");
  await expect(page.getByLabel("Theme")).toBeDisabled();
  await app.close();
  expect(readFileSync(file, "utf8")).toBe("broken [");
});

test("an unusable database is explained instead of crashing", async ({ app }) => {
  mkdirSync(path.join(app.data, "rustraven.db"), { recursive: true });
  const page = await app.start();
  await expect(page.getByRole("alert")).toContainText("RustRaven could not start");
  await expect(page.getByRole("alert")).toContainText("rustraven.db");
  await app.close();
  const logs = path.join(app.data, "logs");
  const text = readdirSync(logs).map((name) => readFileSync(path.join(logs, name), "utf8"));
  expect(text.join("")).toContain("could not start");
});

test("the page cannot call anything except ipc_request", async ({ app }) => {
  const page = await app.start();
  const outcome = await page.evaluate(async () => {
    const { __TAURI_INTERNALS__: tauri } = window as unknown as {
      __TAURI_INTERNALS__: { invoke: (command: string, args?: unknown) => Promise<unknown> };
    };
    const attempt = (command: string, args?: unknown) =>
      tauri.invoke(command, args).then(
        () => "allowed",
        (error: unknown) => String(error),
      );
    return {
      window: await attempt("plugin:window|set_title", { label: "main", value: "changed" }),
      saveDialog: await attempt("plugin:dialog|save", { options: {} }),
      unknownMethod: await attempt("ipc_request", { request: { method: "system.shutdown" } }),
      network: await fetch("https://example.com").then(
        () => "allowed",
        () => "blocked",
      ),
    };
  });
  expect(outcome.window).toContain("not allowed");
  expect(outcome.saveDialog).toContain("not allowed");
  expect(outcome.unknownMethod).toContain("unknown variant");
  expect(outcome.network).toBe("blocked");
});
