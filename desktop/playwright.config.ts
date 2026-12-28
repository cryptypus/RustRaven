import { defineConfig } from "@playwright/test";

export default defineConfig({
  timeout: 45_000,
  fullyParallel: true,
  workers: 3,
  reporter: "list",
  projects: [
    { name: "e2e", testDir: "tests/e2e" },
    // Takes over the keyboard focus for about ten seconds, so it only runs when asked for.
    { name: "keys", testDir: "tests/keys" },
  ],
});
