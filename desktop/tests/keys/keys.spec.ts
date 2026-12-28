import { execFileSync, spawn } from "node:child_process";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";

import { expect } from "@playwright/test";

import { test } from "../e2e/rustraven";

const SCRIPT = fileURLToPath(new URL("send-keys.ps1", import.meta.url));

/**
 * The other end-to-end tests inject keys inside the web view. These come from Windows, so
 * they also cover what WebView2 and other programs do with a key before the page sees it.
 */
test("shortcuts work with real key presses", async ({ app }) => {
  const page = await app.start();
  const sender = spawn(
    "powershell",
    ["-NoProfile", "-ExecutionPolicy", "Bypass", "-File", SCRIPT, String(app.pid)],
    { stdio: ["pipe", "pipe", "inherit"] },
  );
  const replies = createInterface({ input: sender.stdout })[Symbol.asyncIterator]();
  const ask = async (line: string) => {
    sender.stdin.write(`${line}\n`);
    return (await replies.next()).value as string;
  };
  const press = async (keys: string) =>
    expect(await ask(keys), `${keys} needs RustRaven in front`).toBe("sent");

  const picker = page.getByRole("combobox");
  const sidebar = page.getByRole("complementary");
  const panel = page.getByRole("region", { name: "Panel", exact: true });
  const groups = page.getByRole("region", { name: "Editor group" });
  const active = page
    .getByRole("tablist", { name: "Editors" })
    .getByRole("tab", { selected: true });

  await press("^p");
  await expect(picker).toHaveValue("");
  await press("{ESC}");
  await expect(picker).toHaveCount(0);
  await press("^+p");
  await expect(picker).toHaveValue(">");
  await press("{ESC}");
  await expect(picker).toHaveCount(0);

  await press("^b");
  await expect(sidebar).toHaveCount(0);
  await press("^j");
  await expect(panel).toBeVisible();
  await press("^j");
  await expect(panel).toHaveCount(0);
  await press("^+f");
  await expect(page.getByLabel("Search", { exact: true }).last()).toBeFocused();
  await press("^+e");
  await expect(page.getByRole("tree", { name: "Explorer" })).toBeFocused();

  await press("^,");
  await expect(active).toHaveText("Settings");
  await press("^{TAB}");
  await expect(active).toHaveText("Overview");
  // Another program can own this combination, and then no window receives it.
  if ((await ask("hotkey 6 9")) === "free") {
    await press("^+{TAB}");
    await expect(active).toHaveText("Settings");
  } else {
    test.info().annotations.push({ type: "skipped", description: "Ctrl+Shift+Tab is taken" });
    await press("^{TAB}");
    await expect(active).toHaveText("Settings");
  }
  await press("%{LEFT}");
  await expect(active).toHaveText("Overview");
  await press("%{RIGHT}");
  await expect(active).toHaveText("Settings");
  await press("^\\");
  await expect(groups).toHaveCount(2);
  await press("^w");
  await expect(groups).toHaveCount(1);
  await press("^`");
  await expect(page.getByLabel("RustRaven command")).toBeFocused();
  await press("^`");
  await expect(panel).toHaveCount(0);

  // Browser shortcuts must not reload the page or open the browser's own windows.
  await page.evaluate(() => document.body.setAttribute("data-loaded-once", ""));
  for (const keys of ["{F5}", "^r", "^+r", "^{F5}", "^f", "^g", "^h", "^u", "^s", "{F3}", "{F7}"]) {
    await press(keys);
  }
  await expect(page.locator("body[data-loaded-once]")).toHaveCount(1);
  expect(await page.evaluate(() => document.hasFocus())).toBe(true);
  sender.stdin.end();
});

/** Here and not with the other tests, because it replaces what is on the clipboard. */
test("copying from a menu reaches the Windows clipboard", async ({ app }) => {
  const page = await app.start();
  await page.getByRole("treeitem", { name: "Processes" }).click();
  await page.getByLabel("Filter processes").fill(String(app.pid));
  await page.getByTitle("rustraven-desktop.exe").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Copy process ID" }).click();
  await expect(page.getByText("Copied process ID")).toBeVisible();
  const clipboard = execFileSync("powershell", ["-NoProfile", "-Command", "Get-Clipboard"]);
  expect(clipboard.toString().trim()).toBe(String(app.pid));
});
