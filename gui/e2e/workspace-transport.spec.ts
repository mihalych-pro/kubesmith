import { fileURLToPath } from "node:url";
import { expect, type Page, test } from "@playwright/test";
import { build } from "vite";
import type { WorkspaceSnapshotDto } from "@bindings/WorkspaceSnapshotDto";

type TransportModule = typeof import("../src/transport");

const MODULE_ROOT = "/__test_workspace_transport/";
const PROBE_PATH = "/__test_workspace_transport.html";

test.use({ baseURL: process.env.KUBESMITH_URL });

let entryPath: string;
const modules = new Map<string, string>();

test.beforeAll(async () => {
  // Bundle the production transport entry in memory for the browser to import.
  const bundle = await build({
    configFile: fileURLToPath(new URL("../vite.config.ts", import.meta.url)),
    define: { "process.env.NODE_ENV": JSON.stringify("production") },
    build: {
      write: false,
      lib: {
        entry: fileURLToPath(new URL("../src/transport/index.ts", import.meta.url)),
        formats: ["es"],
      },
    },
  });
  const [output, ...otherBundles] = Array.isArray(bundle) ? bundle : [bundle];
  if (!output || !("output" in output) || otherBundles.length > 0) {
    throw new Error("Expected one browser transport bundle");
  }
  for (const file of output.output) {
    if (file.type !== "chunk") continue;
    const path = MODULE_ROOT + file.fileName;
    modules.set(path, file.code);
    if (file.isEntry) entryPath = path;
  }
  if (!entryPath) throw new Error("Missing browser transport entry");
});

test.beforeEach(async ({ page }) => {
  // Keep the probe's requests separate from the shell's automatic reads.
  await page.route(PROBE_PATH, (route) =>
    route.fulfill({ contentType: "text/html", body: "<!doctype html><title>Transport probe</title>" }),
  );
  for (const [path, body] of modules) {
    await page.route(path, (route) => route.fulfill({ contentType: "text/javascript", body }));
  }
  await page.goto(PROBE_PATH);
});

async function readSnapshot(page: Page): Promise<WorkspaceSnapshotDto> {
  return page.evaluate(async (modulePath) => {
    const { createTransport } = (await import(modulePath)) as TransportModule;
    return (await createTransport()).workspaceSnapshot();
  }, entryPath);
}

test("reads the browser workspace and polls the real server through the frontend transport", async ({
  page,
}) => {
  const requests: URL[] = [];
  page.on("request", (request) => {
    const url = new URL(request.url());
    if (url.pathname.startsWith("/api/workspace/")) {
      requests.push(url);
    }
  });
  const hasTauriRuntime = await page.evaluate(async (modulePath) => {
    const { createTransport } = (await import(modulePath)) as TransportModule;
    await createTransport();
    return "__TAURI_INTERNALS__" in window;
  }, entryPath);
  expect(hasTauriRuntime).toBe(false);
  expect(requests).toEqual([]);

  await expect.poll(async () => (await readSnapshot(page)).startup.kind).toBe("browser-empty");
  const snapshot = await readSnapshot(page);
  const { workspaceId, cursor } = snapshot;
  expect(workspaceId).toMatch(/.+/);
  expect(cursor).toMatch(/^[1-9][0-9]*$/);
  expect(snapshot).toEqual({
    workspaceId,
    cursor,
    mode: "browser",
    startup: { kind: "browser-empty" },
    progress: { attempted: 0, remaining: 0, reconciliationPending: false },
    monitor: { kind: "off" },
    settings: {
      language: { value: "en", origin: "user-file", overridden: false },
      theme: { value: "dark", origin: "user-file", overridden: false },
      readOnly: { value: true, origin: "user-file", overridden: false },
      backup: { value: false, origin: "user-file", overridden: false },
      problems: [],
    },
    sources: [],
    documents: [],
    rows: [],
    totals: {
      openDocumentCount: 0,
      fileRowCount: 0,
      backupRowCount: 0,
      changedDocumentCount: 0,
      knownErrorCount: 0,
      knownWarningCount: 0,
      pendingSourceCount: 0,
      unavailableSourceCount: 0,
      unavailableDocumentCount: 0,
    },
  } satisfies WorkspaceSnapshotDto);
  expect(await readSnapshot(page)).toEqual(snapshot);

  const futureCursors = ["9007199254740993", "18446744073709551615"];
  const otherWorkspaceId = "fictional workspace +&=%ö";
  const changes = await page.evaluate(async (input) => {
    const { createTransport } = (await import(input.modulePath)) as TransportModule;
    const transport = await createTransport();
    const [first, second, current, otherWorkspace, ...future] = await Promise.all([
      transport.workspaceChanges(input.workspaceId, "0"),
      (await createTransport()).workspaceChanges(input.workspaceId, "0"),
      transport.workspaceChanges(input.workspaceId, input.cursor),
      transport.workspaceChanges(input.otherWorkspaceId, "0"),
      ...input.futureCursors.map((cursor) => transport.workspaceChanges(input.workspaceId, cursor)),
    ]);
    return { first, second, current, otherWorkspace, future };
  }, { modulePath: entryPath, workspaceId, cursor, futureCursors, otherWorkspaceId });

  expect(changes.first).toEqual({
    workspaceId,
    cursor,
    resyncRequired: false,
    batches: [{ cursor, events: [{ kind: "status" }] }],
  });
  expect(changes.second).toEqual(changes.first);
  expect(changes.current).toEqual({ workspaceId, cursor, resyncRequired: false, batches: [] });
  const resync = { workspaceId, cursor, resyncRequired: true, batches: [] };
  expect(changes.otherWorkspace).toEqual(resync);
  expect(changes.future).toEqual([resync, resync]);

  const polls = requests
    .filter((url) => url.pathname === "/api/workspace/changes")
    .map((url) => [url.searchParams.get("workspaceId"), url.searchParams.get("cursor")]);
  expect(polls).toEqual(expect.arrayContaining([
    [otherWorkspaceId, "0"],
    ...futureCursors.map((future) => [workspaceId, future]),
  ]));
});

test("keeps safe invalid-input errors from the real server", async ({ page }) => {
  const errors = await page.evaluate(async (modulePath) => {
    const { createTransport, TransportError } = (await import(modulePath)) as TransportModule;
    const transport = await createTransport();
    return Promise.all(
      ["01", "18446744073709551616", "fictional-cursor-marker"].map(async (cursor) => {
        try {
          await transport.workspaceChanges("fictional-workspace-marker", cursor);
          return null;
        } catch (reason) {
          if (!(reason instanceof TransportError)) {
            throw reason;
          }
          return { name: reason.name, message: reason.message, error: reason.error };
        }
      }),
    );
  }, entryPath);

  const message = "The workspace ID or changes cursor is invalid.";
  expect(errors).toEqual(Array.from({ length: 3 }, () => ({
    name: "TransportError",
    message,
    error: { kind: "invalid-input", message },
  })));
});
