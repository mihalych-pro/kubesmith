import { expect, test } from "@playwright/test";
import { diskFile, records, snapshot } from "../src/test/workspace-fixtures";

test.use({ baseURL: process.env.KUBESMITH_URL, viewport: { width: 1024, height: 768 } });

test("keeps collapsed backups in view below five file rows", async ({ page }) => {
  const config = diskFile("1", "config", { path: "/fictional/.kube/config" });
  const production = diskFile("2", "config.prod", { dirty: true, warnings: 2 });
  const path = "/fictional/Team  West/regional  staging/config.staging";
  const staging = diskFile("3", "config.staging", { path });
  const local = diskFile("4", "k3d-local.yaml");
  const notes = diskFile("5", "notes.yaml");
  const invalid = { kind: "not-kubeconfig", reason: "no-kubeconfig-keys" } as const;
  const backups = Array.from({ length: 7 }, (_, index) =>
    diskFile(String(index + 6), `config.bak.${index + 1}`, { backup: true }),
  );
  const fixture = records(config, production, staging, local, ...backups);
  fixture.rows.splice(4, 0, { ...notes.row, id: { kind: "source", id: notes.source.id } });
  fixture.sources.splice(4, 0, {
    ...notes.source,
    documentId: null,
    observedClass: invalid,
    loadState: { kind: "unavailable", reason: { kind: "content", class: invalid } },
  });
  const publication = snapshot(fixture, { language: "en" });

  // Use the built frontend with a fictional publication for rendering checks.
  await page.route(/\/api\/workspace\/snapshot$/, (route) => route.fulfill({ json: publication }));
  await page.route(/\/api\/workspace\/changes\?/, (route) => route.fulfill({
    json: { workspaceId: publication.workspaceId, cursor: publication.cursor, resyncRequired: false, batches: [] },
  }));
  await page.goto("/");

  const sidebar = page.getByRole("complementary");
  const configRow = sidebar.getByRole("button", { name: "config", exact: true });
  const stagingRow = sidebar.getByRole("button", { name: "config.staging" });
  const backupGroup = sidebar.getByRole("button", { name: "Backups: 7" });
  await expect(configRow).toHaveAttribute("aria-pressed", "true");
  await expect(backupGroup).toHaveAttribute("aria-expanded", "false");
  await expect(backupGroup).toBeInViewport({ ratio: 1 });
  await expect(sidebar.getByRole("button", { name: "config.bak.1" })).toHaveCount(0);

  await expect(stagingRow.getByText(path, { exact: true })).toBeHidden();
  await expect(stagingRow).toHaveAccessibleDescription(/Users: 1.*Current context: context-3/);
  await stagingRow.hover();
  await expect(stagingRow.getByText(path, { exact: true })).toBeVisible();
  await expect(stagingRow.getByText("Users: 1", { exact: true })).toBeVisible();
  await page.getByRole("tab", { name: "Servers", exact: true }).hover();
  await expect(stagingRow.getByText(path, { exact: true })).toBeHidden();

  await sidebar.getByRole("searchbox").focus();
  for (const name of ["config", "config.prod", "config.staging"]) {
    await page.keyboard.press("Tab");
    await expect(sidebar.getByRole("button", { name, exact: true })).toBeFocused();
  }
  const stagingPath = stagingRow.getByText(path, { exact: true });
  await expect(stagingPath).toBeVisible();
  await expect(stagingRow.getByText("Current context: context-3")).toBeVisible();
  const selected = await stagingPath.evaluate((element) => {
    const selection = window.getSelection()!;
    const range = document.createRange();
    range.selectNodeContents(element);
    selection.removeAllRanges();
    selection.addRange(range);
    const text = selection.toString();
    selection.removeAllRanges();
    return text;
  });
  expect(selected).toBe(path);
  await expect(configRow).toHaveAttribute("aria-pressed", "true");

  for (const name of ["k3d-local.yaml", "notes.yaml", "Backups: 7"]) {
    await page.keyboard.press("Tab");
    await expect(sidebar.getByRole("button", { name, exact: true })).toBeFocused();
  }
  await expect(backupGroup).toBeInViewport({ ratio: 1 });
  await page.keyboard.press("Enter");
  await expect(backupGroup).toHaveAttribute("aria-expanded", "true");
  await page.keyboard.press("Tab");
  await expect(sidebar.getByRole("button", { name: "config.bak.1" })).toBeFocused();
});
