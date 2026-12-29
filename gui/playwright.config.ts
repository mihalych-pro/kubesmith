import { cpSync, mkdtempSync, rmSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { defineConfig, devices } from "@playwright/test";

const fixtures = mkdtempSync(join(tmpdir(), "kubesmith-e2e-"));
process.on("exit", () => rmSync(fixtures, { recursive: true, force: true }));
cpSync(fileURLToPath(new URL("./e2e/fixtures", import.meta.url)), fixtures, { recursive: true });
const browserOnlyUrl = process.env.BROWSER_ONLY_URL;

// The end-to-end tests run the real `kubesmith --web` server with the frontend in `gui/dist`.
// `pnpm --dir gui e2e` builds the frontend first. Debug builds of kubesmith read
// `gui/dist` from disk. `task gui-e2e` also builds kubesmith before Playwright starts.
// Install the browser once with `pnpm --dir gui exec playwright install --only-shell chromium`.
// https://playwright.dev/docs/test-configuration
export default defineConfig({
  testDir: "./e2e",
  // Stop the run when a test calls `test.only` by mistake.
  forbidOnly: true,
  reporter: "list",
  use: {
    trace: "retain-on-failure",
    baseURL: browserOnlyUrl,
  },
  projects: [
    {
      name: "chromium",
      use: { ...devices["Desktop Chrome"] },
    },
  ],
  // Use a separate owner for transfers. The startup tests need an empty workspace.
  webServer: browserOnlyUrl ? undefined : [
    /listening on (?<kubesmith_url>http:\/\/\S+)/,
    /listening on (?<transfer_url>http:\/\/\S+)/,
  ].map((stdout) => ({
    // Port 0 tells the operating system to pick a free port, so a running dev server does not collide.
    command:
      `cargo run --locked --package kubesmith-tui -- --web --listen 127.0.0.1:0 --dir "${join(fixtures, "mounted")}"`,
    cwd: "..",
    env: {
      // Keep the build toolchain available with a separate home for Kubesmith.
      CARGO_HOME: process.env.CARGO_HOME ?? join(homedir(), ".cargo"),
      RUSTUP_HOME: process.env.RUSTUP_HOME ?? join(homedir(), ".rustup"),
      HOME: fixtures,
      USERPROFILE: fixtures,
      XDG_CONFIG_HOME: join(fixtures, "xdg"),
      XDG_CONFIG_DIRS: join(fixtures, "xdg-system"),
      APPDATA: join(fixtures, "appdata"),
      PROGRAMDATA: join(fixtures, "programdata"),
      KUBECONFIG: join(fixtures, "environment", "host-fixture-env.yaml"),
      KUBESMITH_CONFIG: join(fixtures, "browser-host-settings.toml"),
    },
    wait: { stdout },
    // Cargo builds kubesmith first when the binary is not current.
    timeout: 300_000,
    // kubesmith stops cleanly on SIGTERM.
    gracefulShutdown: { signal: "SIGTERM" as const, timeout: 5_000 },
  })),
});
