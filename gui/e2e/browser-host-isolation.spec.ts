import { fileURLToPath } from "node:url";
import { expect, test } from "@playwright/test";
import type { WorkspaceChangesDto } from "@bindings/WorkspaceChangesDto";
import type { WorkspaceSnapshotDto } from "@bindings/WorkspaceSnapshotDto";

test.use({ baseURL: process.env.KUBESMITH_URL });

test("keeps the first Browser workspace empty with populated host sources", async ({ page, baseURL }) => {
  const snapshotPath = "/api/workspace/snapshot";
  const changesPath = "/api/workspace/changes";
  const metadataPath = "/api/app-info";
  const origin = new URL("/", baseURL).origin;
  const requests: { method: string; url: URL }[] = [];
  page.on("request", (request) => requests.push({ method: request.method(), url: new URL(request.url()) }));
  await page.route((url) => url.origin !== origin, (route) => route.abort());

  const completedSnapshot = page.waitForResponse(async (response) => {
    if (new URL(response.url()).pathname !== snapshotPath || !response.ok()) return false;
    const snapshot = await response.json() as WorkspaceSnapshotDto;
    return snapshot.startup.kind === "browser-empty";
  });

  await page.goto("/");
  await expect(page.getByRole("heading", { name: "No files in the workspace" })).toBeVisible();
  const snapshot = await (await completedSnapshot).json() as WorkspaceSnapshotDto;
  expect(snapshot).toMatchObject({
    mode: "browser",
    startup: { kind: "browser-empty" },
    progress: { attempted: 0, remaining: 0, reconciliationPending: false },
    monitor: { kind: "off" },
    settings: { readOnly: { value: true, origin: "user-file" } },
    sources: [],
    rows: [],
    documents: [],
    totals: { fileRowCount: 0, openDocumentCount: 0, backupRowCount: 0 },
  });

  const poll = await page.waitForResponse((response) => {
    const url = new URL(response.url());
    return response.ok() && url.pathname === changesPath && url.searchParams.get("cursor") === snapshot.cursor;
  });
  const changes = await poll.json() as WorkspaceChangesDto;
  expect(changes).toEqual({ workspaceId: snapshot.workspaceId, cursor: snapshot.cursor, batches: [], resyncRequired: false });

  const catalog = page.getByRole("region", { name: "Server files" });
  await expect(catalog.getByRole("button", { name: "config", exact: true })).toBeVisible();
  await expect(catalog).toContainText("host-fixture-settings-scan.yaml");
  await expect(catalog).toContainText("host-fixture-mounted.yaml");
  expect(JSON.stringify({ snapshot, changes })).not.toContain("host-fixture-");
  const text = await page.locator("body").innerText();
  const html = await page.content();
  const payload = JSON.stringify({ snapshot, changes });
  const fixtureRoot = fileURLToPath(new URL("./fixtures", import.meta.url));
  for (const marker of ["fictional-playwright", "host-fixture-settings.yaml", "host-fixture-env.yaml", "kubesmith-e2e-", fixtureRoot, JSON.stringify(fixtureRoot).slice(1, -1)]) {
    expect(payload).not.toContain(marker);
    expect(text).not.toContain(marker);
    expect(html).not.toContain(marker);
  }

  expect(requests.every(({ method, url }) => method === "GET" && url.origin === origin)).toBe(true);
  const api = new Set(requests.map(({ url }) => url.pathname).filter((path) => path.startsWith("/api/")));
  expect(api.delete(metadataPath)).toBe(true);
  expect(api).toEqual(new Set([snapshotPath, changesPath, "/api/workspace/storage"]));
});
