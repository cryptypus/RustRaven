import { once } from "node:events";
import { mkdirSync, readFileSync } from "node:fs";
import { createServer, request as send } from "node:http";
import type { AddressInfo } from "node:net";
import path from "node:path";

import { expect } from "@playwright/test";

import { test } from "./rustraven";

/** Sends one request through the proxy. */
async function through(proxy: string, url: string, body = ""): Promise<[number, string]> {
  const [host, port] = proxy.split(":");
  const request = send({ host, port, method: "POST", path: url, agent: false });
  request.end(body);
  const [response] = await once(request, "response");
  let text = "";
  for await (const part of response) text += String(part);
  return [response.statusCode, text];
}

test("the proxy records, holds and changes requests, and keeps them", async ({ app }) => {
  const origin = createServer(async (request, response) => {
    let body = "";
    for await (const part of request) body += String(part);
    response.setHeader("Content-Type", "application/json");
    response.end(JSON.stringify({ path: request.url, body }));
  });
  origin.listen(0, "127.0.0.1");
  await once(origin, "listening");
  const server = `http://127.0.0.1:${(origin.address() as AddressInfo).port}`;

  let page = await app.start();
  await page.getByRole("button", { name: "HTTP inspector" }).click();
  await page.getByRole("treeitem", { name: "Capture" }).click();
  // The proxy of this computer must not change during a test.
  await page.getByRole("button", { name: "Capture settings" }).click();
  await page.getByLabel("Set as Windows proxy while capturing").uncheck();
  await page.getByLabel("Port", { exact: true }).fill("0");
  await page.getByRole("button", { name: "Apply" }).click();
  await expect(page.getByRole("form", { name: "Capture settings" })).toHaveCount(0);
  await page.getByRole("button", { name: "Start capture" }).click();
  // Nor may Windows trust a certificate because of a test.
  await page.getByRole("dialog").getByRole("button", { name: "Start without it" }).click();
  const proxy = await page.getByRole("button", { name: /^127\.0\.0\.1:\d+$/ }).textContent();
  if (!proxy) throw new Error("The proxy shows no address");

  expect(await through(proxy, `${server}/first?a=1`, "hello")).toEqual([
    200,
    '{"path":"/first?a=1","body":"hello"}',
  ]);
  const requests = page.getByRole("grid", { name: "Requests" });
  await requests.getByText("/first?a=1").click();
  const response = page.getByRole("group", { name: "Response" });
  // Formatted and coloured by the same editor that rules are written in.
  await expect(response.locator(".view-line").nth(1)).toContainText('"path": "/first?a=1"');
  const colors = response.locator(".view-line").nth(1).locator("span[class*=mtk]");
  expect(
    new Set(await colors.evaluateAll((spans) => spans.map((s) => s.className))).size,
  ).toBeGreaterThan(1);
  await response.getByRole("tab", { name: "JSON" }).click();
  await expect(response.getByText("hello", { exact: true })).toBeVisible();
  await response.getByRole("tab", { name: "Raw" }).click();
  await expect(response.getByText("HTTP/1.1 200")).toBeVisible();
  const sent = page.getByRole("group", { name: "Request" });
  await sent.getByRole("tab", { name: "Query" }).click();
  await expect(sent.getByText("1", { exact: true })).toBeVisible();

  // One drag in several steps, because each step has to go on from the one before.
  const border = page.getByRole("region", { name: "Request details" }).getByRole("separator");
  const [from, height] = [await border.boundingBox(), await response.boundingBox()];
  if (!from || !height) throw new Error("The inspectors are not visible");
  await page.mouse.move(from.x + 60, from.y + 1);
  await page.mouse.down();
  await page.mouse.move(from.x + 60, from.y - 79, { steps: 8 });
  await page.mouse.up();
  const taller = await response.boundingBox();
  expect(Math.abs((taller?.height ?? 0) - height.height - 80)).toBeLessThan(4);

  await page.getByRole("tab", { name: "Composer" }).click();
  const composer = page.getByRole("form", { name: "Composer" });
  await composer.getByLabel("Address").fill(`${server}/composed`);
  await composer.getByRole("button", { name: "Send" }).click();
  await expect(requests.getByText("/composed")).toBeVisible();
  await page.getByRole("button", { name: "Send again" }).click();
  await expect(requests.getByText("/composed")).toHaveCount(2);

  await requests.getByText("/first?a=1").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Hold requests to this host" }).click();
  await expect(page.getByLabel("Name", { exact: true })).toHaveValue("Hold 127.0.0.1");
  await expect(page.getByText("Fits 3 of 3 requests in the latest session")).toBeVisible();
  await page.getByRole("tab", { name: /HTTP capture/ }).click();
  const answer = through(proxy, `${server}/second`, "original");
  await requests.getByText("Held").click();
  await page.getByLabel("Body", { exact: true }).fill("changed");
  await page.getByRole("button", { name: "Send with changes" }).click();
  expect(await answer).toEqual([200, '{"path":"/second","body":"changed"}']);
  const effects = page.getByRole("region", { name: "What rules did" });
  await expect(effects.getByText("held the request")).toBeVisible();
  await expect(effects.getByText("changed", { exact: true })).toBeVisible();
  await expect(effects.getByText("original", { exact: true })).toBeVisible();

  // Deleting two of the requests removes them for good.
  await requests.getByText("/composed").first().click();
  await requests
    .getByText("/composed")
    .last()
    .click({ modifiers: ["Shift"] });
  await expect(page.getByText("2 of 4 selected")).toBeVisible();
  await page.keyboard.press("Delete");
  await page.getByRole("dialog").getByRole("button", { name: "Delete" }).click();
  await expect(requests.getByText("/composed")).toHaveCount(0);
  await expect(requests.getByText("/second")).toBeVisible();

  // Closing the window ends the proxy. The session and the rule are still there afterwards.
  await page.waitForTimeout(600);
  await app.close();
  await expect(through(proxy, `${server}/late`)).rejects.toThrow();
  page = await app.start();
  await expect(page.getByRole("grid", { name: "Requests" }).getByText("/second")).toBeVisible();
  await expect(page.getByText("2 requests", { exact: true })).toBeVisible();
  await expect(page.getByRole("button", { name: "Start capture" })).toBeVisible();
  await page.getByRole("treeitem", { name: "Rules", exact: true }).click();
  await expect(page.getByRole("button", { name: /^Hold 127.0.0.1/ })).toBeVisible();

  const inspector = page.getByRole("tree", { name: "HTTP inspector" });
  const sessions = inspector.getByRole("treeitem", { name: /^\d{4}-/ });
  await expect(sessions).toHaveCount(1);
  await sessions.first().click({ modifiers: ["Control"] });
  await page.keyboard.press("Delete");
  await page.getByRole("dialog").getByRole("button", { name: "Delete" }).click();
  await expect(sessions).toHaveCount(0);
  origin.close();
});

test("saved packets are listed, filtered and explained without administrator rights", async ({
  app,
}) => {
  // Two packets as Packet Monitor would deliver them, in a file like RustRaven writes.
  const captures = path.join(app.data, "captures");
  mkdirSync(captures, { recursive: true });
  const { writeCapture } = await import("./capture");
  const file = path.join(captures, "1800000000000000.pcapng");
  writeCapture(file);
  const before = readFileSync(file);

  const page = await app.start();
  await page.keyboard.press("Control+p");
  await page.getByRole("combobox").fill("Packet capture");
  await page.keyboard.press("Enter");
  const packets = page.getByRole("grid", { name: "Packets" });
  await expect(packets.getByRole("row")).toHaveCount(3);
  await page.getByLabel("Filter packets").fill("port:53");
  await expect(packets.getByRole("row")).toHaveCount(2);
  await packets.getByText(/Looks up A example.com/).click();
  const details = page.getByRole("region", { name: "Packet details" });
  await expect(details.getByText("DNS", { exact: true })).toBeVisible();
  await expect(details.getByText(/UDP connection of/)).toBeVisible();
  expect(readFileSync(file).equals(before)).toBe(true);
});
