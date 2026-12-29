import { readFileSync } from "node:fs";
import { expect, test, type Locator, type Page } from "@playwright/test";
import { diskFile, records, snapshot } from "../src/test/workspace-fixtures";

test.use({ baseURL: process.env.KUBESMITH_URL, viewport: { width: 1024, height: 768 } });

async function modifier(page: Page) {
  return page.evaluate(() => /Mac|iPhone|iPad|iPod/i.test(navigator.platform) ? "Meta" : "Control");
}

async function expectInsideViewport(locator: Locator, width = 1024, height = 768) {
  await expect(locator).toBeInViewport({ ratio: 1 });
  const box = await locator.boundingBox();
  expect(box).not.toBeNull();
  expect(box!.x).toBeGreaterThanOrEqual(0);
  expect(box!.y).toBeGreaterThanOrEqual(0);
  expect(box!.x + box!.width).toBeLessThanOrEqual(width);
  expect(box!.y + box!.height).toBeLessThanOrEqual(height);
}

test("navigates and explains browser stubs on the actual empty workspace", async ({ page }) => {
  const commands: string[] = [];
  let chooserOpened = false;
  page.on("filechooser", () => { chooserOpened = true; });
  page.on("request", (request) => {
    const path = new URL(request.url()).pathname;
    if (path.startsWith("/api/")) commands.push(`${request.method()} ${path}`);
  });
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "No files in the workspace" })).toBeVisible();
  const shortcut = await modifier(page);
  const search = page.getByRole("searchbox", { name: "Search files" });
  await search.fill("literal  input");
  await page.keyboard.press(`${shortcut}+A`);
  expect(await search.evaluate((el: HTMLInputElement) => [el.selectionStart, el.selectionEnd])).toEqual([0, 14]);

  await page.keyboard.press(`${shortcut}+k`);
  const palette = page.getByRole("dialog", { name: "Command palette" });
  await expectInsideViewport(palette);
  const input = palette.getByRole("combobox", { name: "Search commands" });
  await expect(input).toBeFocused();
  await input.fill("Users");
  await expect(palette.getByRole("option", { name: "Users" })).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(palette).toHaveCount(0);
  await expect(page.getByRole("tab", { name: "Users" })).toHaveAttribute("aria-selected", "true");
  await expect(search).toBeFocused();
  await expect(search).toHaveValue("literal  input");

  const add = page.getByRole("button", { name: "Add", exact: true });
  await add.hover();
  const addHelp = page.getByRole("tooltip").filter({ hasText: "Show actions for adding a kubeconfig" });
  await expectInsideViewport(addHelp);
  await page.keyboard.press("Escape");
  await expect(addHelp).toHaveCount(0);
  await add.click();
  const menu = page.getByRole("menu", { name: "Add" });
  await expectInsideViewport(menu);
  await expect(menu.getByRole("menuitem")).toHaveCount(4);
  await expect(menu.getByRole("menuitem", { name: "Open folder" })).toHaveCount(0);
  const openFile = menu.getByRole("menuitem", { name: "Open file" });
  await expect(openFile).toHaveAccessibleDescription("Upload from this computer");
  await expect(openFile).toHaveAttribute("aria-disabled", "false");
  await openFile.focus();
  await page.keyboard.press("ArrowDown");
  await expect(menu.getByRole("menuitem", { name: "Open from server" })).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(menu.getByRole("menuitem", { name: "Paste YAML" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(menu).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(add).toBeFocused();

  await add.click();
  await expect(menu).toBeVisible();
  await search.click();
  await expect(menu).toHaveCount(0);
  await page.evaluate(() => new Promise<number>((resolve) => {
    requestAnimationFrame(() => requestAnimationFrame(resolve));
  }));
  await expect(search).toBeFocused();
  await search.fill("literal  input");

  await search.focus();
  await page.keyboard.press(`${shortcut}+o`);
  await expect(menu).toBeVisible();
  await page.keyboard.press(`${shortcut}+k`);
  await expect(menu).toHaveCount(0);
  await expect(input).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(search).toBeFocused();
  await page.keyboard.press(`${shortcut}+Comma`);
  const settingsDialog = page.getByRole("dialog", { name: "Settings" });
  await expect(settingsDialog).toBeVisible();
  await expect(page.getByRole("tooltip")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(search).toBeFocused();

  expect(chooserOpened).toBe(false);
  expect(new Set(commands)).toContain("GET /api/workspace/snapshot");
  expect(commands.every((command) =>
    ["GET /api/app-info", "GET /api/workspace/snapshot", "GET /api/workspace/changes", "GET /api/workspace/storage", "GET /api/workspace/settings"].includes(command),
  )).toBe(true);
});

test("keeps literal path help inside the viewport and dismisses a tooltip before its dialog", async ({ page }) => {
  const path = "/fictional/Team  West/区域  文件/<literal>/a-very-long-directory/primary  alpha.yaml";
  const publication = snapshot(records(diskFile("1", "fixture.yaml", { path })), { language: "en" });
  const config = JSON.parse(readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8")) as {
    app: { security: { csp: string } };
  };
  const violations: string[] = [];
  await page.exposeFunction("reportOverlayCsp", (directive: string) => { violations.push(directive); });
  await page.addInitScript(() => {
    document.addEventListener("securitypolicyviolation", (event) => {
      const report = (window as unknown as { reportOverlayCsp: (directive: string) => void }).reportOverlayCsp;
      report(event.effectiveDirective);
    });
  });
  await page.route("/", async (route) => {
    const response = await route.fetch();
    await route.fulfill({ response, headers: { ...response.headers(), "content-security-policy": config.app.security.csp } });
  });
  // Supply a fictional publication for renderer coverage.
  await page.route(/\/api\/workspace\/snapshot$/, (route) => route.fulfill({ json: publication }));
  await page.route(/\/api\/workspace\/changes\?/, (route) => route.fulfill({
    json: { workspaceId: publication.workspaceId, cursor: publication.cursor, resyncRequired: false, batches: [] },
  }));
  await page.goto("/");
  const file = page.getByRole("button", { name: "fixture.yaml" });
  await file.focus();
  const pathHelp = page.getByRole("tooltip").filter({ hasText: "primary" });
  await expectInsideViewport(pathHelp);
  expect((await pathHelp.boundingBox())!.width).toBeLessThanOrEqual(300);
  expect(await pathHelp.locator("bdi").evaluate((el: HTMLElement) => el.innerText)).toBe(path);
  await expect(pathHelp.locator("literal")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await expect(pathHelp).toHaveCount(0);
  await expect(file).toBeFocused();

  const save = page.getByRole("button", { name: "Save" });
  await save.hover();
  await expectInsideViewport(page.getByRole("tooltip").filter({ hasText: "Saving files is unavailable" }));
  await page.keyboard.press("Escape");
  const shortcut = await modifier(page);
  await page.keyboard.press(`${shortcut}+k`);
  const palette = page.getByRole("dialog", { name: "Command palette" });
  const search = palette.getByRole("combobox", { name: "Search commands" });
  const close = palette.getByRole("button", { name: "Close" });
  await expect(search).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(close).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(search).toBeFocused();
  await page.keyboard.press("Shift+Tab");
  await expect(close).toBeFocused();
  const closeHelp = page.getByRole("tooltip").filter({ hasText: "Close this overlay" });
  await expectInsideViewport(closeHelp);
  await page.keyboard.press("Escape");
  await expect(closeHelp).toHaveCount(0);
  await expect(palette).toBeVisible();
  await expect(close).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(palette).toHaveCount(0);
  await expect(file).toBeFocused();
  await expect(file).toHaveAttribute("aria-pressed", "true");
  await page.keyboard.press(`${shortcut}+o`);
  const add = page.getByRole("menu", { name: "Add" });
  await expectInsideViewport(add);
  await page.keyboard.press("Escape");
  await expect(add).toHaveCount(0);
  await expect(file).toBeFocused();
  expect(violations).toEqual([]);
});

test("keeps a palette navigation command active after restoring the old tab on the real server", async ({ page }) => {
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "No files in the workspace" })).toBeVisible();
  await page.getByRole("button", { name: "Settings", exact: true }).focus();
  await page.keyboard.press("Tab");
  const servers = page.getByRole("tab", { name: "Servers", exact: true });
  const users = page.getByRole("tab", { name: "Users", exact: true });
  await expect(servers).toBeFocused();
  const shortcut = await modifier(page);
  await page.keyboard.press(`${shortcut}+k`);
  const palette = page.getByRole("dialog", { name: "Command palette" });
  await palette.getByRole("combobox").fill("Users");
  await page.keyboard.press("Enter");
  await expect(palette).toHaveCount(0);
  await expect(servers).toBeFocused();
  await expect(users).toHaveAttribute("aria-selected", "true");
});

test("separates tab focus restoration from palette execution and cancellation for a selected file", async ({ page }) => {
  const publication = snapshot(records(diskFile("1", "fixture.yaml")), { language: "en" });
  await page.route(/\/api\/workspace\/snapshot$/, (route) => route.fulfill({ json: publication }));
  await page.route(/\/api\/workspace\/changes\?/, (route) => route.fulfill({
    json: { workspaceId: publication.workspaceId, cursor: publication.cursor, resyncRequired: false, batches: [] },
  }));
  await page.goto("/");
  const file = page.getByRole("button", { name: "fixture.yaml" });
  await expect(file).toHaveAttribute("aria-pressed", "true");
  const servers = page.getByRole("tab", { name: "Servers", exact: true });
  const users = page.getByRole("tab", { name: "Users", exact: true });
  const palette = page.getByRole("dialog", { name: "Command palette" });
  const input = palette.getByRole("combobox");
  const shortcut = await modifier(page);
  for (const activation of ["keyboard", "pointer"] as const) {
    await servers.click();
    await expect(servers).toBeFocused();
    await page.keyboard.press(`${shortcut}+k`);
    await input.fill("Users");
    if (activation === "keyboard") await page.keyboard.press("Enter");
    else await palette.getByRole("option", { name: "Users", exact: true }).click();
    await expect(palette).toHaveCount(0);
    await expect(servers).toBeFocused();
    await expect.soft(users, activation).toHaveAttribute("aria-selected", "true", { timeout: 1000 });
    await expect(file).toHaveAttribute("aria-pressed", "true");
  }

  await users.click();
  await page.keyboard.press(`${shortcut}+k`);
  await input.fill("Servers");
  await page.keyboard.press("Escape");
  await expect(palette).toHaveCount(0);
  await expect(users).toBeFocused();
  await expect(users).toHaveAttribute("aria-selected", "true");
});
