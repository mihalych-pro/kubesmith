import { defineConfig, devices } from "@playwright/test";

export default defineConfig({
  testDir: "./e2e",
  testMatch: "docs-screenshots.spec.ts",
  forbidOnly: true,
  reporter: "list",
  use: {
    ...devices["Desktop Chrome"],
    viewport: { width: 1680, height: 1050 },
    colorScheme: "light",
  },
});
