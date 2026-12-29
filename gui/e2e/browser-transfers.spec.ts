import { readFileSync } from "node:fs";
import { expect, test, type Page } from "@playwright/test";
import desktopSettings from "../src-tauri/tauri.conf.json" with { type: "json" };

test.use({ baseURL: process.env.TRANSFER_URL });

const yaml = readFileSync(new URL("./fixtures/upload.yaml", import.meta.url), "utf8").replace(/\r?\n/g, "\r\n");
const name = "kubeconfig-eu.yaml";
const file = (page: Page) => page.getByRole("button", { name, exact: true });
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });

async function drop(page: Page) {
  await page.evaluate(({ yaml, name }) => {
    const dataTransfer = new DataTransfer();
    dataTransfer.items.add(new File([yaml], name));
    window.dispatchEvent(new DragEvent("drop", { dataTransfer, cancelable: true }));
  }, { yaml, name });
}

test("shares reviewed uploads, downloads both copies and removes the upload for everyone", async ({ page, browser, baseURL }, info) => {
  const second = await browser.newContext({ baseURL, colorScheme: "dark", viewport: { width: 1024, height: 768 } });
  const reader = await second.newPage();
  // Use the existing desktop policy on the second client. Keep all API requests intact.
  await reader.route("/", async (route) => {
    const response = await route.fetch();
    const csp = desktopSettings.app.security.csp;
    await route.fulfill({ response, headers: { ...response.headers(), "content-security-policy": csp } });
  });
  const posts: string[] = [];
  const failures: string[] = [];
  for (const client of [page, reader]) {
    client.on("request", (request) => {
      if (request.method() === "POST") posts.push(new URL(request.url()).pathname);
    });
    client.on("pageerror", (error) => failures.push(error.message));
    client.on("console", (message) => { if (message.type() === "error") failures.push(message.text()); });
    await client.goto("/");
    await expect(client.getByRole("heading", { name: "No files in the workspace" })).toBeVisible();
  }
  await page.setViewportSize({ width: 1920, height: 1200 });
  const dialog = page.getByRole("dialog");
  const add = button(page, "Add");
  await add.click();
  const chooser = page.waitForEvent("filechooser");
  await page.getByRole("menuitem", { name: "Open file" }).click();
  await (await chooser).setFiles({ name, mimeType: "application/yaml", buffer: Buffer.from(yaml) });
  await expect(dialog).toContainText("Anyone with access");
  await expect(dialog).toContainText("server memory");
  await expect(dialog).toContainText(name);
  await expect(button(page, "Cancel")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(add).toBeFocused();
  await drop(page);
  await expect(button(page, "Cancel")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(add).toBeFocused();
  await drop(page);
  await expect(dialog).toContainText("download them with secrets");
  expect(posts).toEqual([]);
  await page.screenshot({ path: info.outputPath("consent.png") });
  await button(page, "Upload").click();
  await expect(file(page)).toBeVisible();
  await expect(file(reader)).toBeVisible();
  await page.reload();
  await expect(file(page)).toBeVisible();
  await add.click();
  await page.getByRole("menuitem", { name: "Open file" }).hover();
  await page.screenshot({ path: info.outputPath("add.png") });
  await page.close();

  await reader.reload();
  await expect(file(reader)).toBeVisible();
  await expect(reader.locator("body")).not.toContainText("fictional-transfer-value");
  const review = reader.getByRole("dialog");
  const download = button(reader, "Download");
  await download.focus();
  await reader.keyboard.press("ControlOrMeta+s");
  await expect(review.getByRole("textbox")).toBeFocused();
  await reader.keyboard.press("Tab");
  await expect(review.getByRole("checkbox")).toBeFocused();
  await expect(reader.getByRole("tooltip")).toBeVisible();
  await reader.keyboard.press("Escape");
  await expect(download).toBeFocused();
  expect(posts).toEqual(["/api/workspace/upload"]);

  for (const mask of [true, false]) {
    await download.click();
    await expect(review.getByRole("checkbox")).not.toBeChecked();
    await expect(review).toContainText("plain text");
    if (mask) await review.getByRole("checkbox").check();
    await review.getByRole("textbox").fill("团队.yaml");
    await review.getByRole("heading").click();
    await reader.screenshot({ path: info.outputPath(mask ? "masked.png" : "download.png") });
    const offered = reader.waitForEvent("download");
    await review.getByRole("button", { name: "Download" }).click();
    const attachment = await offered;
    expect(attachment.suggestedFilename()).toBe("团队.yaml");
    const bytes = readFileSync(await attachment.path());
    const expected = mask ? yaml.replace("fictional-transfer-value", "'<redacted>'") : yaml;
    expect(bytes).toEqual(Buffer.from(expected));
    await expect(download).toBeFocused();
  }
  const other = await page.context().newPage();
  await other.goto("/");
  await button(other, "Download").click();
  await expect(other.getByRole("dialog")).toBeVisible();
  const remove = button(reader, "Remove from shared workspace");
  await remove.click();
  await expect(button(reader, "Cancel")).toBeFocused();
  await reader.keyboard.press("Escape");
  await expect(remove).toBeFocused();
  await remove.click();
  await expect(review).toContainText(name);
  await expect(review).toContainText("Everyone");
  await button(reader, "Remove for everyone").click();
  for (const client of [other, reader]) {
    await expect(client.getByRole("dialog")).toHaveCount(0);
    await expect(file(client)).toHaveCount(0);
    await expect(client.getByRole("heading", { name: "No files in the workspace" })).toBeVisible();
  }
  expect(posts).toEqual(["upload", "download", "download", "remove"].map((item) => "/api/workspace/" + item));
  await button(reader, "config").click();
  await button(reader, "Open from server").click();
  await expect(reader.getByText("Saved in .kube · config")).toBeVisible();
  await expect(button(reader, "Save to server…")).toHaveCount(0);
  await expect(download).toHaveAttribute("aria-disabled", "false");
  await remove.click();
  await button(reader, "Remove for everyone").click();
  await expect(reader.getByRole("heading", { name: "No files in the workspace" })).toBeVisible();
  expect(failures).toEqual([]);
  await second.close();
});
