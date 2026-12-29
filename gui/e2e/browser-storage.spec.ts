import { readFileSync, readdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { createHost } from "./browser-host";
import { expect, test, type Page } from "@playwright/test";
import texts from "../src/generated/ui-texts.json" with { type: "json" };

const yaml = readFileSync(new URL("./fixtures/upload.yaml", import.meta.url), "utf8").replace(/\r?\n/g, "\r\n");
const name = "kubeconfig-eu.yaml";
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });

async function drop(page: Page) {
  await page.evaluate(({ yaml, name }) => {
    const dataTransfer = new DataTransfer();
    dataTransfer.items.add(new File([yaml], name));
    window.dispatchEvent(new DragEvent("drop", { dataTransfer, cancelable: true }));
  }, { yaml, name });
}

test("shares a copy, keeps exact bytes after removal and reopens its backup after restart", async ({ page, browser }, info) => {
  const host = createHost();
  const second = await browser.newContext();
  try {
    const url = await host.start();
    const reader = await second.newPage();
    await Promise.all([page.goto(url), reader.goto(url)]);
    const catalog = page.getByRole("region", { name: "Server files" });
    await expect(catalog).toContainText("host-fixture-mounted.yaml");
    const dialog = page.getByRole("dialog");
    const posts: string[] = [];
    page.on("request", (request) => { if (request.method() === "POST") posts.push(new URL(request.url()).pathname); });
    const target = join(host.home, ".kube", "config");
    const original = readFileSync(target);
    await drop(page);
    await expect(dialog.getByRole("radio", { name: "Keep in memory" })).toBeChecked();
    await dialog.getByRole("radio", { name: "Save a copy to a folder" }).check();
    await expect(dialog.getByRole("option")).toHaveText([".kube", "scan", "mounted"]);
    await dialog.getByRole("textbox").fill("config");
    await page.keyboard.press("Escape");
    expect(posts).toEqual([]);
    await drop(page);
    await button(page, "Upload").click();
    await expect(button(reader, name)).toBeVisible();
    const later = button(page, "Save to server…");
    await later.click();
    await page.keyboard.press("Escape");
    await expect(later).toBeFocused();
    expect(posts).toEqual(["/api/workspace/upload"]);
    await later.click();
    await dialog.getByRole("textbox").fill("config");
    await button(page, "Save to server").click();
    await expect(button(page, "Use config (2)")).toBeVisible();
    await expect(button(page, "Cancel")).toBeFocused();
    expect(readFileSync(target)).toEqual(original);
    await page.screenshot({ path: info.outputPath("replace.png") });
    await button(page, "Back up and replace").click();
    await expect(reader.getByText("Saved in .kube · config", { exact: true })).toBeVisible();
    expect(readFileSync(target)).toEqual(Buffer.from(yaml));
    const backup = readdirSync(join(host.home, ".kube")).find((item) => item.startsWith("config.bak-"))!;
    expect(readFileSync(join(host.home, ".kube", backup))).toEqual(original);
    await button(reader, "Remove from shared workspace").click();
    await expect(reader.getByRole("dialog")).toContainText("backups remain available");
    await button(reader, "Remove for everyone").click();
    await expect(button(page, name)).toHaveCount(0);
    expect(readFileSync(target)).toEqual(Buffer.from(yaml));
    await reader.close();
    await page.goto(await host.start());
    await expect(page.getByRole("heading", { name: "No files in the workspace" })).toBeVisible();
    await button(page, "Backups: 1").click();
    await button(page, backup).click();
    await expect(button(page, "Cancel")).toBeFocused();
    await button(page, "Open from server").click();
    await expect(page.getByText("Saved in .kube · " + backup)).toBeVisible();
    await button(page, "Download").click();
    const offered = page.waitForEvent("download");
    await dialog.getByRole("button", { name: "Download" }).click();
    expect(readFileSync(await (await offered).path())).toEqual(original);
    expect(readFileSync(target)).toEqual(Buffer.from(yaml));
  } finally {
    await second.close();
    await host.dispose();
  }
});

test("refreshes the saved location after losing a write reply without retrying", async ({ page }) => {
  const host = createHost();
  try {
    let writes = 0;
    await page.route("**/api/workspace/storage/save", async (route) => {
      writes++;
      const committed = await route.fetch();
      expect(committed.ok()).toBe(true);
      await route.abort();
    });
    await page.goto(await host.start());
    await expect(button(page, "Refresh server files")).toBeVisible();
    const add = button(page, "Add");
    await add.click();
    const chooser = page.waitForEvent("filechooser");
    await page.getByRole("menuitem", { name: "Open file" }).click();
    await (await chooser).setFiles({ name, mimeType: "application/yaml", buffer: Buffer.from(yaml) });
    const dialog = page.getByRole("dialog");
    await dialog.getByRole("radio", { name: "Save a copy to a folder" }).check();
    await dialog.getByRole("combobox").selectOption({ label: "mounted" });
    await dialog.getByRole("textbox").fill("saved.yaml");
    await button(page, "Upload and save").click();
    await expect(page.getByText(/Result unknown/)).toBeVisible();
    await expect(page.getByText("Saved in mounted · saved.yaml")).toBeVisible();
    await expect(button(page, "Save to server…")).toHaveCount(0);
    expect(readFileSync(join(host.home, "mounted", "saved.yaml"))).toEqual(Buffer.from(yaml));
    writeFileSync(join(host.home, "mounted", "extra.yaml"), yaml);
    await button(page, "Refresh server files").click();
    await expect(button(page, "extra.yaml")).toBeVisible();
    await add.click();
    await page.getByRole("menuitem", { name: "Open from server" }).click();
    await expect(button(page, "Cancel")).toBeFocused();
    await dialog.getByRole("combobox").selectOption({ label: "mounted · extra.yaml" });
    await button(page, "Open from server").click();
    await expect(page.getByText("Saved in mounted · extra.yaml")).toBeVisible();
    await expect(page.getByRole("button", { name: "extra.yaml", pressed: true })).toBeVisible();
    expect(writes).toBe(1);
  } finally {
    await host.dispose();
  }
});

for (const language of ["en", "ru", "es", "de", "zh"] as const) {
  test("provides keyboard access to storage and downloads in " + language, async ({ page }, info) => {
    const host = createHost(language);
    const ui = texts[language];
    const dialog = page.getByRole("dialog");
    try {
      await page.goto(await host.start());
      await expect(button(page, ui["web-refresh"].label)).toBeVisible();
      await drop(page);
      await button(page, ui["web-upload"].label).click();
      await expect(button(page, ui["web-server-save"].label)).toBeVisible();
      for (const [width, height] of [[1920, 1200], [1024, 768], [450, 480]]) {
        await page.setViewportSize({ width, height });
        await page.emulateMedia({ colorScheme: "light" });
        if (width >= 1024) await expect(page.getByRole("tab").last()).toBeInViewport({ ratio: 1 });
        await button(page, ui["action-add"].label).click();
        await expect(page.getByRole("menuitem", { name: ui["web-server-open"].label })).toBeVisible();
        await page.screenshot({ path: info.outputPath(language + "-add-" + width + ".png") });
        await page.keyboard.press("Escape");
        await drop(page);
        await expect(button(page, ui["file-action-cancel"].label)).toBeFocused();
        await dialog.getByRole("radio", { name: ui["file-storage-copy"].label }).check();
        await page.keyboard.press("Tab");
        await expect(dialog.getByRole("combobox")).toBeFocused();
        await expect(page.getByRole("tooltip")).toBeVisible();
        await page.keyboard.press("Tab");
        await expect(dialog.getByRole("textbox")).toBeFocused();
        await dialog.getByRole("heading").click();
        await expect(button(page, ui["web-upload-save"].label)).toBeInViewport({ ratio: 1 });
        await page.screenshot({ path: info.outputPath(language + "-copy-" + width + ".png") });
        await page.keyboard.press("Escape");
        await page.emulateMedia({ colorScheme: "dark" });
        await button(page, ui["web-download"].label).click();
        await expect(dialog.getByRole("textbox")).toBeFocused();
        await page.screenshot({ path: info.outputPath(language + "-download-" + width + ".png") });
        await page.keyboard.press("Escape");
        await expect(button(page, ui["web-download"].label)).toBeFocused();
      }
    } finally {
      await host.dispose();
    }
  });
}

test("keeps a rejected copy in memory and requests explicit validation consent for the next file", async ({ page }) => {
  const host = createHost();
  const invalid = yaml.replace("current-context: west", "current-context: missing");
  try {
    await page.goto(await host.start());
    await expect(button(page, "Refresh server files")).toBeVisible();
    await button(page, "Add").click();
    const chooser = page.waitForEvent("filechooser");
    await page.getByRole("menuitem", { name: "Open file" }).click();
    await (await chooser).setFiles([
      { name, mimeType: "application/yaml", buffer: Buffer.from(yaml) },
      { name: "broken.yaml", mimeType: "application/yaml", buffer: Buffer.from(invalid) },
    ]);
    const dialog = page.getByRole("dialog");
    await dialog.getByRole("radio", { name: "Save a copy to a folder" }).check();
    await dialog.getByRole("textbox", { name: "File name " + name }).fill("forbidden/path");
    await dialog.getByRole("textbox", { name: "File name broken.yaml" }).fill("reviewed.yaml");
    await button(page, "Upload and save").click();
    const accept = button(page, "Save anyway (errors: 1)");
    await expect(accept).toBeVisible();
    await expect(button(page, "Cancel")).toBeFocused();
    expect(readdirSync(join(host.home, ".kube"))).not.toContain("reviewed.yaml");
    await accept.click();
    await expect(page.getByText(/Uploaded but not saved/)).toContainText(name);
    await expect(page.getByText("Saved in .kube · reviewed.yaml", { exact: true })).toBeVisible();
    expect(readFileSync(join(host.home, ".kube", "reviewed.yaml"))).toEqual(Buffer.from(invalid));
    await button(page, name).click();
    await expect(button(page, "Save to server…")).toBeEnabled();
  } finally {
    await host.dispose();
  }
});
