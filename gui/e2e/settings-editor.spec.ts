import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";
import { createHost } from "./browser-host";

test.use({ viewport: { width: 1024, height: 768 } });

test("edits shared settings through the real browser transport", async ({ page }) => {
  const host = createHost("en", false);
  const settings = join(host.home, "browser-host-settings.toml");
  try {
    const url = await host.start();
    await page.goto(url);
    await expect(page.getByRole("heading", { name: "No files in the workspace" })).toBeVisible();
    await page.waitForTimeout(5000);
    const settingsButton = page.getByRole("button", { name: "Settings", exact: true });
    await expect(settingsButton).not.toHaveAttribute("aria-disabled");
    await settingsButton.click();

    const dialog = page.getByRole("dialog", { name: "Settings" });
    await expect(dialog).toBeVisible();
    await expect(dialog.getByLabel("Language", { exact: true })).toHaveValue("en");
    await expect(dialog.getByRole("button", { name: "Apply", exact: true })).toBeEnabled();

    await dialog.getByRole("tab", { name: "Files", exact: true }).click({ force: true });
    const depth = dialog.getByLabel("Scan depth", { exact: true });
    await expect(depth).toHaveValue("1");
    await depth.fill("7");

    await dialog.getByRole("tab", { name: "Secrets", exact: true }).click({ force: true });
    const args = dialog.getByLabel("Secret argument patterns", { exact: true });
    const env = dialog.getByLabel("Secret environment patterns", { exact: true });
    await args.fill("--token\n--password");
    await env.fill("TOKEN_*\nPASSWORD_*");
    await expect(args).toHaveValue("--token\n--password");
    await expect(env).toHaveValue("TOKEN_*\nPASSWORD_*");
    await expect(dialog.getByRole("button", { name: "Apply", exact: true })).toBeEnabled();
    await dialog.getByRole("button", { name: "Apply", exact: true }).click({ force: true });
    await expect(dialog.getByRole("button", { name: "Apply", exact: true })).toBeEnabled();

    const saved = readFileSync(settings, "utf8");
    expect(saved).toContain("max_depth = 7");
    expect(saved).toContain('arg_patterns = ["--token", "--password"]');
    expect(saved).toContain('env_patterns = ["TOKEN_*", "PASSWORD_*"]');
  } finally {
    await host.dispose();
  }
});
