import { expect, test } from "@playwright/test";

test("serves the browser-only shell without server controls or later network requests", async ({ page }) => {
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "No files in the workspace" })).toBeVisible();
  await page.route("**/*", (route) => route.abort());

  await page.getByRole("button", { name: "Settings" }).click();
  await expect(page.getByRole("dialog")).toBeVisible();
  await expect(page.getByText("Server files", { exact: true })).toHaveCount(0);
  await expect(page.getByText("Open from server", { exact: true })).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(page.getByRole("heading", { name: "No files in the workspace" })).toBeVisible();
});
