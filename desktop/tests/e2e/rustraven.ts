import { type ChildProcess, execFileSync, spawn } from "node:child_process";
import { existsSync, mkdtempSync } from "node:fs";
import { rm } from "node:fs/promises";
import { connect } from "node:net";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { type Browser, chromium, type Page, test as base } from "@playwright/test";

export const BINARY =
  process.env["RUSTRAVEN_BINARY"] ??
  fileURLToPath(new URL("../../../target/debug/rustraven-desktop.exe", import.meta.url));

async function retry<T>(limitMs: number, action: () => Promise<T>): Promise<T> {
  const deadline = Date.now() + limitMs;
  for (;;) {
    try {
      return await action();
    } catch (error) {
      if (Date.now() > deadline) throw error;
      await new Promise((resolve) => setTimeout(resolve, 100));
    }
  }
}

function isListening(port: number): Promise<boolean> {
  return new Promise((resolve) => {
    const socket = connect(port, "127.0.0.1");
    socket.once("connect", () => {
      socket.destroy();
      resolve(true);
    });
    socket.once("error", () => resolve(false));
  });
}

/** The real desktop application, running against its own temporary data folder. */
export class RustRaven {
  readonly folder = mkdtempSync(path.join(tmpdir(), "rustraven-e2e-"));
  readonly data = path.join(this.folder, "data");
  #process: ChildProcess | undefined;
  #browser: Browser | undefined;
  readonly #port: number;

  constructor(port: number) {
    this.#port = port;
  }

  get pid(): number | undefined {
    return this.#process?.pid;
  }

  async start(): Promise<Page> {
    if (!existsSync(BINARY)) {
      throw new Error("Build the app first: pnpm tauri build --debug --no-bundle");
    }
    this.#process = spawn(BINARY, {
      stdio: "ignore",
      env: {
        ...process.env,
        RUSTRAVEN_DATA_DIR: this.data,
        WEBVIEW2_USER_DATA_FOLDER: path.join(this.folder, "webview"),
        WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${this.#port}`,
      },
    });
    this.#browser = await this.#connect();
    const page = this.#browser.contexts()[0]?.pages()[0];
    if (!page) throw new Error("The application opened no window");
    // Either the workbench with its saved layout, or the reason why it could not start.
    const editors = page.getByRole("region", { name: "Editor group" }).first();
    await editors.or(page.getByRole("heading", { name: "could not start" })).waitFor();
    return page;
  }

  #connect(): Promise<Browser> {
    return retry(20_000, () => chromium.connectOverCDP(`http://127.0.0.1:${this.#port}`));
  }

  /** Closes the window the way a user does, so the normal shutdown path runs. */
  async close(): Promise<number | null> {
    const child = this.#process;
    if (!child?.pid || child.exitCode !== null) return child?.exitCode ?? null;
    const exited = new Promise<number | null>((resolve) => child.once("exit", resolve));
    // Without /F, taskkill asks the window to close instead of ending the process.
    execFileSync("taskkill", ["/PID", String(child.pid)], { stdio: "ignore" });
    const code = await exited;
    await this.#browser?.close();
    // WebView2's browser process outlives the window for a moment. A restart before it
    // is gone would attach to the old one.
    await retry(20_000, async () => {
      if (await isListening(this.#port)) throw new Error("WebView2 is still running");
    });
    return code;
  }

  async dispose() {
    await this.close();
    await retry(20_000, () => rm(this.folder, { recursive: true, force: true }));
  }
}

export const test = base.extend<{ app: RustRaven }>({
  // oxlint-disable-next-line no-empty-pattern -- Playwright requires a destructured argument
  app: async ({}, use, info) => {
    const app = new RustRaven(9_400 + info.parallelIndex);
    await use(app);
    await app.dispose();
  },
});
