import { expect, test, type Locator } from "@playwright/test";
import { diskFile, entry, records, snapshot } from "../src/test/workspace-fixtures";

test.use({ baseURL: process.env.KUBESMITH_URL, viewport: { width: 1024, height: 768 } });

async function expectLiteralText(locator: Locator, original: string, field: string) {
  await expect(locator).toBeVisible();
  const rendered = await locator.evaluate((element: HTMLElement) => {
    const selection = window.getSelection()!;
    const range = document.createRange();
    range.selectNodeContents(element);
    selection.removeAllRanges();
    selection.addRange(range);
    const selected = selection.toString();
    selection.removeAllRanges();
    return { selected, displayed: element.innerText };
  });
  expect.soft(rendered.selected, `${field}: selected text`).toBe(original);
  expect.soft(rendered.displayed, `${field}: displayed text`).toBe(original);
}

test("preserves literal spaces in displayed and selected workspace metadata", async ({ page }) => {
  const name = "cluster  alpha.yaml";
  const path = `/fictional/Team  West/${name}`;
  const user = "审阅  账号 <mark>literal</mark> {name}";
  const context = "Team  West";
  const file = diskFile("1", name, { path });
  file.document.entries.users = { kind: "available", rows: [entry(file.document, "user", 0, user)] };
  file.document.entries.contexts = { kind: "available", rows: [entry(file.document, "context", 0, context)] };
  file.document.currentContext = { kind: "set", name: context };
  const publication = snapshot(records(file), { language: "en" });

  // Use the built frontend with a fictional publication for rendering checks.
  await page.route(/\/api\/workspace\/snapshot$/, (route) => route.fulfill({ json: publication }));
  await page.route(/\/api\/workspace\/changes\?/, (route) => route.fulfill({
    json: { workspaceId: publication.workspaceId, cursor: publication.cursor, resyncRequired: false, batches: [] },
  }));
  await page.goto("/");

  const sidebar = page.getByRole("complementary");
  const row = sidebar.getByRole("button", { name: /cluster\s+alpha\.yaml/ });
  const main = page.getByRole("main");
  const contextLabel = `Current context: ${context}`;
  await expectLiteralText(row.locator(".workspace-file-name"), name, "sidebar filename");
  await expectLiteralText(row.locator(".workspace-path"), path, "sidebar path");
  await row.focus();
  await expectLiteralText(row.locator(".workspace-path"), path, "focused sidebar path");
  await expectLiteralText(row.getByText(contextLabel, { exact: true }), contextLabel, "sidebar current context");
  await expectLiteralText(main.getByRole("heading", { name: /cluster\s+alpha\.yaml/ }), name, "selected filename");
  await expectLiteralText(main.locator(".workspace-path"), path, "selected path");
  await expectLiteralText(main.getByText(contextLabel, { exact: true }), contextLabel, "selected current context");

  await page.getByRole("tab", { name: "Users", exact: true }).click();
  const panel = page.getByRole("tabpanel");
  const entryRow = panel.getByRole("button", { name: /审阅\s+账号/ });
  await expectLiteralText(entryRow.locator(".workspace-name"), user, "entry name");
  await entryRow.click();
  await expectLiteralText(panel.getByRole("heading", { name: /审阅\s+账号/ }), user, "selected entry name");
  await expect(panel.locator("mark")).toHaveCount(0);
});
