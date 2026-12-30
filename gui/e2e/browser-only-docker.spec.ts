import { readFileSync } from "node:fs";
import { expect, test, type Page } from "@playwright/test";
import texts from "../src/generated/ui-texts.json" with { type: "json" };

test.skip(!process.env.BROWSER_ONLY_URL, "Run this suite against the static site.");

const yaml = readFileSync(new URL("./fixtures/upload.yaml", import.meta.url), "utf8");
const first = "west.yaml";
const second = "east.yaml";
const button = (page: Page, name: string) => page.getByRole("button", { name, exact: true });
const tab = (page: Page, name: string) => page.getByRole("tab", { name, exact: true });
const row = (page: Page, name: RegExp) => page.getByRole("tabpanel").getByRole("button", { name });

async function open(page: Page) {
  await page.goto("./");
  await expect(page.getByRole("heading", { name: "No files in the workspace" })).toBeVisible();
  await button(page, "Add").click();
  const chooser = page.waitForEvent("filechooser");
  await page.getByRole("menuitem", { name: "Open file" }).click();
  await (await chooser).setFiles([
    { name: first, mimeType: "application/yaml", buffer: Buffer.from(yaml) },
    { name: second, mimeType: "application/yaml", buffer: Buffer.from(yaml.replaceAll("west", "east")) },
  ]);
  const dialog = page.getByRole("dialog");
  await expect(dialog).toContainText(first);
  await expect(dialog).toContainText(second);
  await expect(dialog).not.toContainText(/shared|server memory/i);
  await expect(button(page, "Cancel")).toBeFocused();
  await button(page, "Open").click();
  await expect(button(page, first)).toHaveAttribute("aria-pressed", "true");
  await expect(button(page, second)).toBeVisible();
}

async function download(page: Page, redacted: boolean) {
  const dialog = page.getByRole("dialog");
  await button(page, "Download").click();
  await expect(dialog).toContainText("plain text");
  await expect(dialog).not.toContainText(/shared|the server/i);
  await expect(dialog.getByRole("textbox")).toBeFocused();
  await dialog.getByRole("textbox").fill("团队.yaml");
  await page.keyboard.press("Tab");
  const checkbox = dialog.getByRole("checkbox", { name: "Remove secrets (for sharing)" });
  await expect(checkbox).toBeFocused();
  await expect(checkbox).not.toBeChecked();
  if (redacted) await checkbox.check();
  const offered = page.waitForEvent("download");
  await dialog.getByRole("button", { name: "Download", exact: true }).click();
  const attachment = await offered;
  expect(attachment.suggestedFilename()).toBe("团队.yaml");
  return readFileSync(await attachment.path(), "utf8");
}

test("opens multiple local files, reviews each download and removes only the chosen file", async ({ page }) => {
  const api: string[] = [];
  page.on("request", (request) => { if (new URL(request.url()).pathname.includes("/api/")) api.push(request.url()); });
  await open(page);
  await page.route("**/*", (route) => route.abort());
  await expect(page.getByText("Server files", { exact: true })).toHaveCount(0);
  await expect(button(page, "Save to server…")).toHaveCount(0);
  await button(page, second).click();
  await expect(row(page, /^east\b/)).toBeVisible();
  await expect(row(page, /^west\b/)).toHaveCount(0);
  await button(page, first).click();
  await button(page, "Download").focus();
  await page.keyboard.press("ControlOrMeta+s");
  await expect(page.getByRole("dialog").getByRole("textbox")).toHaveValue(first);
  await page.keyboard.press("Escape");
  await expect(button(page, "Download")).toBeFocused();
  expect(await download(page, true)).toBe(yaml.replace("fictional-transfer-value", "'<redacted>'"));
  expect(await download(page, false)).toBe(yaml);
  await button(page, "Remove from workspace").click();
  await expect(button(page, "Cancel")).toBeFocused();
  await button(page, "Remove").click();
  await expect(button(page, first)).toHaveCount(0);
  await expect(button(page, second)).toBeVisible();
  expect(api).toEqual([]);
});

test("edits a context and creates a link in only the active document", async ({ page }) => {
  await open(page);
  await row(page, /^west\b/).click();
  await expect(page.getByLabel("Cluster name", { exact: true })).toHaveValue("west");
  await tab(page, "Users").click();
  await row(page, /^dev-sa\b/).click();
  await expect(page.getByLabel("User name", { exact: true })).toHaveValue("dev-sa");
  await expect(page.locator("body")).not.toContainText(/fictional-transfer-value|Shared edits|shares these credentials/);
  await tab(page, "Contexts").click();
  await row(page, /^west\b/).click();
  const namespace = page.getByLabel("Namespace", { exact: true });
  await namespace.fill("example");
  await button(page, second).click();
  await button(page, "Stay").click();
  await expect(namespace).toHaveValue("example");
  await button(page, "Apply").click();
  await expect(button(page, "Undo")).toBeEnabled();
  await tab(page, "Linker").click();
  await row(page, /^west$/).click();
  await row(page, /^dev-sa$/).click();
  await button(page, "Link").click();
  await page.getByLabel("Context name", { exact: true }).fill("west-copy");
  await button(page, "Apply").click();
  await expect(row(page, /^west-copy$/)).toBeVisible();
  await tab(page, "YAML").click();
  await expect(page.getByRole("tabpanel")).toContainText("namespace: example");
  await expect(page.getByRole("tabpanel")).toContainText("west-copy");
  await button(page, second).click();
  await expect(page.getByRole("tabpanel")).toContainText("current-context: east");
  await expect(page.getByRole("tabpanel")).not.toContainText(/namespace: example|west-copy/);
});

test("saves all files and settings on request, refuses a conflicting restore and unlocks after reload", async ({ page }) => {
  await open(page);
  await button(page, "Settings").click();
  const dialog = page.getByRole("dialog");
  await expect(dialog.getByRole("tab", { name: "Sources" })).toHaveCount(0);
  await tab(page, "Appearance").click();
  const font = dialog.getByLabel("Font family", { exact: true });
  await font.fill("monospace");
  await dialog.getByLabel("Font size", { exact: true }).fill("16");
  await dialog.getByRole("button", { name: "Dark", exact: true }).click();
  await dialog.getByRole("button", { name: "Apply", exact: true }).click();
  const password = dialog.getByLabel("Vault passphrase");
  await password.fill("fictional passphrase");
  await button(page, "Save locally").click();
  await expect(dialog).toContainText("Saved locally");
  await button(page, "Lock").click();
  await expect(password).toHaveValue("");
  await password.fill("fictional passphrase");
  await button(page, "Unlock").click();
  await expect(dialog).toContainText("Close the open files first");
  await page.reload();
  await expect(page.getByRole("heading", { name: "No files in the workspace" })).toBeVisible();
  const requests: string[] = [];
  await page.route("**/*", (route) => {
    requests.push(route.request().url());
    return route.abort();
  });
  await button(page, "Settings").click();
  await password.fill("fictional passphrase");
  await button(page, "Unlock").click();
  await expect(dialog).toContainText("Unlocked");
  await page.keyboard.press("Escape");
  await expect(button(page, first)).toBeVisible();
  await expect(button(page, second)).toBeVisible();
  expect(requests).toEqual([]);
  await button(page, "Settings").click();
  await tab(page, "Appearance").click();
  await expect(font).toHaveValue("monospace");
  await expect(dialog.getByLabel("Font size", { exact: true })).toHaveValue("16");
  await expect(dialog.getByRole("button", { name: "Dark", exact: true })).toHaveAttribute("aria-pressed", "true");
});

for (const locale of ["ru", "zh"] as const) {
  test(`reviews local drops and downloads in ${locale}`, async ({ browser, baseURL }, info) => {
    const wide = locale === "zh";
    const context = await browser.newContext({ baseURL, locale, colorScheme: wide ? "light" : "dark",
      viewport: wide ? { width: 1920, height: 1200 } : { width: 1024, height: 768 } });
    try {
      const page = await context.newPage();
      const labels = texts[locale];
      await page.goto("./");
      await expect(page.getByText(labels["browser-offline"].label, { exact: true })).toBeVisible();
      await page.evaluate(({ yaml, first }) => {
        const dataTransfer = new DataTransfer();
        dataTransfer.items.add(new File([yaml], first));
        window.dispatchEvent(new DragEvent("drop", { dataTransfer, cancelable: true }));
      }, { yaml, first });
      await button(page, labels["file-action-open"].label).click();
      await button(page, labels["web-download"].label).click();
      await expect(page.getByRole("dialog").getByRole("checkbox", { name: labels["web-mask"].label })).toBeVisible();
      await page.screenshot({ animations: "disabled", path: info.outputPath("download.png") });
      await page.keyboard.press("Escape");
      await expect(button(page, labels["web-download"].label)).toBeFocused();
    } finally {
      await context.close();
    }
  });
}
