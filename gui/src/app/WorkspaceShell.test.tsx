import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import type { LanguageDto } from "@bindings/LanguageDto";
import type { SourceSummaryDto } from "@bindings/SourceSummaryDto";
import type { WorkspaceSnapshotDto } from "@bindings/WorkspaceSnapshotDto";
import { App } from "@/app/App";
import { diskFile, entry, fixtureWorkspaceId, records, revise, snapshot } from "@/test/workspace-fixtures";
import { TransportProvider, type Transport } from "@/transport";

function renderWorkspace(initial: WorkspaceSnapshotDto, failure?: Error) {
  let published = initial;
  const workspaceSnapshot = vi.fn<Transport["workspaceSnapshot"]>(() => Promise.resolve(published));
  if (failure) {
    workspaceSnapshot.mockRejectedValueOnce(failure);
  }
  const workspaceChanges = vi.fn<Transport["workspaceChanges"]>((workspaceId, cursor) =>
    Promise.resolve({
      workspaceId: published.workspaceId,
      cursor: published.cursor,
      resyncRequired: workspaceId !== published.workspaceId,
      batches: workspaceId === published.workspaceId && published.cursor !== cursor
        ? [{ cursor: published.cursor, events: [{ kind: "status" }] }]
        : [],
    }),
  );
  const transport: Transport = {
    appInfo: () => Promise.resolve({ name: "Kubesmith", version: "9.9.9" }),
    workspaceSnapshot,
    workspaceChanges,
  };
  render(<TransportProvider transport={transport}><App /></TransportProvider>);
  return {
    workspaceSnapshot,
    workspaceChanges,
    publish: async (next: WorkspaceSnapshotDto) => {
      published = next;
      await poll();
    },
  };
}

async function poll() {
  await act(async () => vi.advanceTimersByTimeAsync(1000));
}

async function settle() {
  await act(async () => {
    await Promise.resolve();
  });
}

function sidebar() {
  return within(screen.getByRole("complementary"));
}

function main() {
  return within(screen.getByRole("main"));
}

function panel() {
  return within(screen.getByRole("tabpanel"));
}

function totals() {
  return within(screen.getByRole("contentinfo"));
}

function file(name: string) {
  return sidebar().getByRole("button", { name });
}

function search(query: string) {
  fireEvent.change(sidebar().getByRole("searchbox"), { target: { value: query } });
}

function selectTab(name: string) {
  fireEvent.click(main().getByRole("tab", { name }));
}

beforeEach(() => vi.useFakeTimers());
afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

it("follows a pending source to its document and retains it through primary-alias changes", async () => {
  const loaded = diskFile("1", "demo.yaml");
  const pending: SourceSummaryDto = { ...loaded.source, documentId: null, loadState: { kind: "pending" } };
  const first = snapshot({
    rows: [{ ...loaded.row, id: { kind: "source", id: pending.id } }],
    sources: [pending],
    documents: [],
  });
  first.startup = { kind: "loading" };
  first.progress = { attempted: 0, remaining: 1, reconciliationPending: true };
  first.monitor = { kind: "off" };
  const workspace = renderWorkspace(first);
  await settle();
  expect(file("demo.yaml")).toHaveAttribute("aria-pressed", "true");
  expect(main().getByText("Pending load")).toBeVisible();
  selectTab("Users");
  expect(panel().getByText("Entries unavailable")).toBeVisible();
  expect(workspace.workspaceSnapshot).toHaveBeenCalledTimes(1);

  const alias = {
    ...loaded.source,
    id: { ...loaded.source.id, sequence: "2" },
    displayName: "alias.yaml",
    displayPath: "/fictional/alias.yaml",
  };
  const both = records(loaded);
  both.sources.push(alias);
  both.rows[0] = { ...loaded.row, sourceIds: [loaded.source.id, alias.id] };
  await workspace.publish(snapshot(both, { cursor: "8" }));
  expect(file("demo.yaml")).toHaveAttribute("aria-pressed", "true");
  expect(panel().getByText("user-1")).toBeVisible();
  expect(sidebar().queryByRole("button", { name: "alias.yaml" })).toBeNull();

  const rebased = { ...loaded.row, displayName: alias.displayName, displayPath: alias.displayPath, primarySource: alias.id, sourceIds: [alias.id] };
  await workspace.publish(snapshot({
    rows: [rebased],
    sources: [alias],
    documents: [loaded.document],
  }, { cursor: "9" }));
  expect(file("alias.yaml")).toHaveAttribute("aria-pressed", "true");
  await workspace.publish(snapshot({
    rows: [{ ...loaded.row, primarySource: null, sourceIds: [] }],
    sources: [],
    documents: [loaded.document],
  }, { cursor: "10" }));
  expect(file("demo.yaml")).toHaveAttribute("aria-pressed", "true");
  expect(panel().getByText("user-1")).toBeVisible();
  expect(totals().getByText("Open documents: 1")).toBeVisible();
});

it("keeps the selected basename by identity and uses the first visible file only after removal", async () => {
  const one = diskFile("1", "same.yaml");
  const two = diskFile("2", "same.yaml");
  const three = diskFile("3", "third.yaml");
  const workspace = renderWorkspace(snapshot(records(one, two, three)));
  await settle();
  fireEvent.click(screen.getAllByRole("button", { name: "same.yaml" })[1]);
  expect(main().getByText("/fictional/2/same.yaml")).toBeVisible();

  await workspace.publish(snapshot(records(three, one, two), { cursor: "8" }));
  expect(main().getByText("/fictional/2/same.yaml")).toBeVisible();
  search("/fictional/1/");
  expect(main().getByText("Selected file is hidden")).toBeVisible();
  expect(main().getByText("/fictional/2/same.yaml")).toBeVisible();
  expect(sidebar().getAllByRole("button", { name: "same.yaml" })).toHaveLength(1);

  await workspace.publish(snapshot(records(three, one), { cursor: "9" }));
  expect(file("same.yaml")).toHaveAttribute("aria-pressed", "true");
  expect(main().getByText("/fictional/1/same.yaml")).toBeVisible();
  await workspace.publish(snapshot(records(three), { cursor: "10" }));
  expect(panel().getByText("No file selected")).toBeVisible();
  expect(sidebar().getByText("No matching files")).toBeVisible();
});

it("selects the first backup when all rows are backups and preserves nine producer counts", async () => {
  const one = diskFile("1", "backup-one.yaml", { backup: true, errors: 2, dirty: true });
  const two = diskFile("2", "backup-two.yaml", { backup: true, warnings: 1 });
  const workspace = renderWorkspace(snapshot(records(one, two)));
  await settle();
  expect(main().getByRole("heading", { name: "backup-one.yaml" })).toBeVisible();
  expect(main().getByText("Selected file is hidden")).toBeVisible();
  const toggle = sidebar().getByRole("button", { name: "Backups: 2" });
  expect(toggle).toHaveAttribute("aria-expanded", "false");
  expect(sidebar().queryByRole("button", { name: "backup-one.yaml" })).toBeNull();
  const status = totals();
  for (const text of [
    "Files: 2", "Open documents: 2", "Backups: 2", "Changed files: 1", "Errors: 2", "Warnings: 1",
    "Pending sources: 0", "Unavailable sources: 0", "Unavailable documents: 0",
  ]) {
    expect(status.getByText(text)).toBeVisible();
  }
  fireEvent.click(toggle);
  expect(file("backup-one.yaml")).toHaveAttribute("aria-pressed", "true");
  fireEvent.click(file("backup-two.yaml"));
  fireEvent.click(toggle);
  expect(main().getByRole("heading", { name: "backup-two.yaml" })).toBeVisible();
  expect(main().getByRole("tab", { name: /^Problems/ })).toHaveAccessibleName("Problems, Errors: 0, Warnings: 1");
  expect(workspace.workspaceChanges).not.toHaveBeenCalled();
});

it("keeps producer grouping, one alias row, and selected problems separate from a hidden backup", async () => {
  const memory = diskFile("6", "draft.yaml");
  memory.document.origin = { kind: "pasted" };
  memory.document.target = null;
  memory.document.externalState = { kind: "not-tracked" };
  memory.document.needsDestination = true;
  memory.row.primarySource = null;
  memory.row.sourceIds = [];
  memory.row.displayPath = null;
  const disk = diskFile("1", "active.yaml", { dirty: true });
  const backup = diskFile("2", "old.yaml", { backup: true, errors: 2 });
  const other = diskFile("3", "other.yaml");
  const alias = { ...disk.source, id: { ...disk.source.id, sequence: "4" }, displayName: "alias.yaml" };
  disk.row.sourceIds.push(alias.id);
  const fixture = records(memory, disk, backup, other);
  fixture.sources = [disk.source, alias, backup.source, other.source];
  const workspace = renderWorkspace(snapshot(fixture));
  await settle();
  expect(file("draft.yaml")).toHaveAttribute("aria-pressed", "true");
  expect(within(file("draft.yaml")).getByText("Pasted")).toBeVisible();
  expect(sidebar().getAllByRole("button").slice(0, 3).map((button) => button.getAttribute("aria-label"))).toEqual([
    "draft.yaml", "active.yaml", "other.yaml",
  ]);
  expect(sidebar().queryByRole("button", { name: "alias.yaml" })).toBeNull();
  fireEvent.click(file("active.yaml"));
  expect(within(file("active.yaml")).getByText("Unsaved changes")).toBeVisible();
  expect(main().getByRole("tab", { name: /^Problems/ })).toHaveAccessibleName("Problems, Errors: 0, Warnings: 0");
  expect(totals().getByText("Errors: 2")).toBeVisible();
  expect(totals().getByText("Changed files: 1")).toBeVisible();
  backup.document = { ...backup.document, dirty: true, diagnostics: { errors: 2, warnings: 1 } };
  await workspace.publish(snapshot({ ...fixture, documents: records(memory, disk, backup, other).documents }, { cursor: "8" }));
  expect(totals().getByText("Changed files: 2")).toBeVisible();
  expect(totals().getByText("Warnings: 1")).toBeVisible();
  expect(main().getByRole("tab", { name: /^Problems/ })).toHaveAccessibleName("Problems, Errors: 0, Warnings: 0");
});

it("shows independent collection counts, tagged contexts and original malformed positions", async () => {
  const fixture = diskFile("1", "<mark>配置</mark>{name}.yaml");
  fixture.document.counts = { clusters: null, users: 0, contexts: 0 };
  fixture.document.entries = {
    clusters: { kind: "unavailable", reason: "wrong-collection-type" },
    users: { kind: "available", rows: [] },
    contexts: { kind: "available", rows: [] },
  };
  fixture.document.currentContext = { kind: "set", name: "<mark>悬空</mark>{count}" };
  fixture.document.diagnostics.errors = 1;
  const workspace = renderWorkspace(snapshot(records(fixture)));
  await settle();
  expect(file("<mark>配置</mark>{name}.yaml")).toBeVisible();
  expect(main().getByText("Current context: <mark>悬空</mark>{count}").childElementCount).toBe(0);
  expect(panel().getByText("Servers: Unavailable")).toBeVisible();
  expect(panel().getByText("Invalid list format")).toBeVisible();
  selectTab("Users");
  expect(panel().getByText("Users: 0")).toBeVisible();
  expect(panel().getByText("No entries")).toBeVisible();

  const document = { ...fixture.document, revision: "9007199254740994" };
  document.currentContext = { kind: "unset" };
  document.counts = { ...document.counts, users: 4 };
  document.entries = {
    ...document.entries,
    users: {
      kind: "available",
      rows: [
        entry(document, "user", 0, "duplicate"),
        entry(document, "user", 1, "duplicate"),
        { ...entry(document, "user", 2, null), nameState: "invalid-entry" },
        { ...entry(document, "user", 3, null), nameState: "invalid-type" },
      ],
    },
  };
  await workspace.publish(snapshot(records({ ...fixture, document }), { cursor: "8" }));
  expect(main().getByText("Current context is unset")).toBeVisible();
  expect(panel().getByText("Users: 4")).toBeVisible();
  expect(panel().getAllByRole("button").map((button) => button.textContent)).toEqual([
    "0 duplicate", "1 duplicate", "2 Invalid entry", "3 Invalid name",
  ]);
  selectTab("YAML");
  expect(panel().getByText("YAML view unavailable")).toBeVisible();
  selectTab("Contexts");
  expect(panel().getByText("Contexts: 0")).toBeVisible();
  expect(file(fixture.row.displayName)).toHaveAttribute("aria-pressed", "true");
  await workspace.publish(snapshot(records({
    ...fixture,
    document: { ...document, currentContext: { kind: "unavailable" } },
  }), { cursor: "9" }));
  expect(main().getByText("Current context unavailable")).toBeVisible();
});

it("preserves entry selection across a cursor change and clears it after a revision or incarnation change", async () => {
  const fileOne = diskFile("18446744073709551615", "first.yaml");
  const fileTwo = diskFile("2", "second.yaml");
  const workspace = renderWorkspace(snapshot(records(fileOne, fileTwo), { cursor: "9007199254740993" }));
  await settle();
  fireEvent.click(file("second.yaml"));
  selectTab("Users");
  fireEvent.click(panel().getByRole("button", { name: "0 user-2" }));

  const alias = { ...fileTwo.source, id: { ...fileTwo.source.id, sequence: "5" }, origin: "folder" as const };
  const next = records(fileOne, fileTwo);
  next.sources.push(alias);
  next.rows[1] = { ...fileTwo.row, sourceIds: [fileTwo.source.id, alias.id] };
  await workspace.publish(snapshot(next, { cursor: "9007199254740994" }));
  expect(workspace.workspaceChanges).toHaveBeenLastCalledWith(fixtureWorkspaceId, "9007199254740993");
  expect(panel().getByRole("button", { name: "0 user-2" })).toHaveAttribute("aria-pressed", "true");

  const revised = revise(fileTwo.document, "18446744073709551615");
  await workspace.publish(snapshot(records(fileOne, { ...fileTwo, document: revised }), { cursor: "9007199254740995" }));
  expect(file("second.yaml")).toHaveAttribute("aria-pressed", "true");
  expect(main().getByRole("tab", { name: "Users" })).toHaveAttribute("aria-selected", "true");
  expect(panel().getByRole("button", { name: "0 user-2" })).toHaveAttribute("aria-pressed", "false");

  const workspaceId = "replacement";
  await workspace.publish(snapshot(records(
    diskFile(fileOne.document.id.sequence, "first.yaml", { workspaceId }),
    diskFile(fileTwo.document.id.sequence, "second.yaml", { workspaceId }),
  ), { workspaceId, cursor: "7" }));
  expect(file("first.yaml")).toHaveAttribute("aria-pressed", "true");
  expect(main().getByRole("tab", { name: "Servers" })).toHaveAttribute("aria-selected", "true");
});

it.each([
  { mode: "browser", completed: "browser-empty" },
  { mode: "local", completed: "ready" },
] as const)("distinguishes initializing zero rows from a completed $mode", async ({ mode, completed }) => {
  const initial: WorkspaceSnapshotDto = {
    ...snapshot(),
    cursor: "0",
    mode,
    settings: null,
    startup: { kind: "initializing" },
    monitor: { kind: "off" },
    progress: { attempted: null, remaining: null, reconciliationPending: false },
  };
  const workspace = renderWorkspace(initial);
  await settle();
  expect(main().getByText("Initializing workspace")).toBeVisible();
  expect(main().getByText("Loads attempted: Unavailable")).toBeVisible();
  expect(main().getByText("Loads remaining: Unavailable")).toBeVisible();
  expect(main().queryByText("No files in the workspace")).toBeNull();
  await workspace.publish({ ...initial, cursor: "1", startup: { kind: completed } });
  expect(panel().getByRole("heading", { name: "No files in the workspace" })).toBeVisible();
  expect(totals().getByText("Files: 0")).toBeVisible();
  expect(main().queryByText("Initializing workspace")).toBeNull();
});

it("retains loaded data on failure and retries through the cached client", async () => {
  const loaded = snapshot(records(diskFile("1", "safe.yaml")));
  const workspace = renderWorkspace(loaded, new Error("fictional raw transport detail"));
  await settle();
  expect(main().getByText("Could not read the workspace")).toBeVisible();
  expect(screen.queryByText("fictional raw transport detail")).toBeNull();
  fireEvent.click(main().getByRole("button", { name: "Retry" }));
  await settle();
  expect(file("safe.yaml")).toHaveAttribute("aria-pressed", "true");
  workspace.workspaceChanges.mockRejectedValueOnce(new Error("fictional raw poll detail"));
  await poll();
  expect(main().getByText("Workspace data is out of date")).toBeVisible();
  expect(main().getByRole("heading", { name: "safe.yaml" })).toBeVisible();
  expect(screen.queryByText("fictional raw poll detail")).toBeNull();
  fireEvent.click(main().getByRole("button", { name: "Retry" }));
  await settle();
  expect(main().queryByText("Workspace data is out of date")).toBeNull();
  expect(workspace.workspaceSnapshot).toHaveBeenCalledTimes(3);
});

it("keeps a loaded user and diagnostics during progress, cancellation and paused reads", async () => {
  const loaded = diskFile("1", "one-user.yaml", { warnings: 2 });
  const initial = snapshot(records(loaded));
  const beforeBarrier: WorkspaceSnapshotDto = {
    ...initial,
    startup: { kind: "awaiting-reconciliation" },
    monitor: { kind: "reconciling", generation: "1" },
    progress: { attempted: 1, remaining: 0, reconciliationPending: true },
  };
  const workspace = renderWorkspace(beforeBarrier);
  await settle();
  expect(main().getByText("Checking disk files")).toBeVisible();
  expect(main().queryByText("File monitoring active")).toBeNull();
  expect(main().queryByText("Workspace ready")).toBeNull();
  selectTab("Users");
  expect(panel().getByText("user-1")).toBeVisible();

  await workspace.publish({
    ...beforeBarrier,
    cursor: "8",
    progress: { attempted: 25, remaining: 75, reconciliationPending: true },
  });
  expect(main().getByText("Loads attempted: 25")).toBeVisible();
  expect(main().getByText("Loads remaining: 75")).toBeVisible();
  expect(panel().getByText("Users: 1")).toBeVisible();
  const document = {
    ...revise(loaded.document, "9007199254740994"),
    externalState: { kind: "unknown", reason: "permission-denied" } as const,
  };
  await workspace.publish({
    ...beforeBarrier,
    cursor: "9",
    documents: [document],
    startup: { kind: "incomplete", reason: "cancelled" },
    monitor: { kind: "degraded", generation: "1", reason: { kind: "cancelled" } },
    progress: { attempted: 25, remaining: 75, reconciliationPending: true },
  });
  expect(main().getByText("Startup incomplete")).toBeVisible();
  expect(main().getByText("Cancelled")).toBeVisible();
  expect(main().getByText("Disk state unknown: Access denied")).toBeVisible();
  expect(main().queryByText("Unchanged on disk")).toBeNull();
  expect(main().queryByRole("button", { name: "Cancelled" })).toBeNull();
  expect(main().getByRole("tab", { name: /^Problems/ })).toHaveAccessibleName("Problems, Errors: 0, Warnings: 2");

  workspace.workspaceChanges.mockReturnValueOnce(new Promise(() => undefined));
  await poll();
  const users = main().getByRole("tab", { name: "Users" });
  act(() => users.focus());
  fireEvent.keyDown(users, { key: "ArrowRight" });
  expect(main().getByRole("tab", { name: "Contexts" })).toHaveFocus();
  fireEvent.keyDown(main().getByRole("tab", { name: "Contexts" }), { key: "ArrowLeft" });
  expect(panel().getByText("user-1")).toBeVisible();
  expect(panel().getByText("Users: 1")).toBeVisible();
  expect(file("one-user.yaml")).toHaveAttribute("aria-pressed", "true");
  expect(workspace.workspaceSnapshot).toHaveBeenCalledTimes(3);
});

it("retains names through Changed and Missing notices and keeps source IO out of diagnostics", async () => {
  const loaded = diskFile("1", "loaded.yaml");
  const missing = diskFile("2", "missing.yaml");
  const classification = { kind: "unreadable", reason: "not-found" } as const;
  const source: SourceSummaryDto = {
    ...missing.source,
    documentId: null,
    observedClass: classification,
    loadState: { kind: "unavailable", reason: { kind: "content", class: classification } },
  };
  const fixture = {
    rows: [loaded.row, { ...missing.row, id: { kind: "source" as const, id: source.id } }],
    sources: [loaded.source, source],
    documents: [loaded.document],
  };
  const workspace = renderWorkspace(snapshot(fixture));
  await settle();
  expect(within(file("missing.yaml")).getByText("File not found")).toBeVisible();
  expect(within(file("missing.yaml")).getByText("Validation unavailable")).toBeVisible();
  expect(totals().getByText("Unavailable sources: 1")).toBeVisible();
  expect(totals().getByText("Errors: 0")).toBeVisible();
  selectTab("Users");
  for (const [cursor, revision, kind, message] of [
    ["8", "9007199254740994", "changed", "Changed on disk"],
    ["9", "9007199254740995", "missing", "Missing on disk"],
  ] as const) {
    await workspace.publish(snapshot({
      ...fixture,
      documents: [{ ...revise(loaded.document, revision), externalState: { kind } }],
    }, { cursor }));
    expect(main().getByText(message)).toBeVisible();
    expect(panel().getByText("user-1")).toBeVisible();
    expect(panel().getByText("Users: 1")).toBeVisible();
  }
  fireEvent.click(file("missing.yaml"));
  expect(panel().getByText("Entries unavailable")).toBeVisible();
  expect(workspace.workspaceSnapshot).toHaveBeenCalledTimes(3);
});

it("shows an invalid YAML file as unavailable instead of reporting empty collections", async () => {
  const fixture = diskFile("1", "broken.yaml");
  const error = { kind: "syntax", line: 2, column: 3, problem: "unclosed-flow-sequence" } as const;
  const unavailable = { kind: "unavailable", reason: "invalid-syntax" } as const;
  fixture.document.loadedClass = { kind: "yaml-error", error };
  fixture.document.syntaxError = error;
  fixture.document.diagnostics = { errors: 1, warnings: 0 };
  fixture.document.counts = { clusters: null, users: null, contexts: null };
  fixture.document.entries = { clusters: unavailable, users: unavailable, contexts: unavailable };
  fixture.document.currentContext = { kind: "unavailable" };
  fixture.source.observedClass = fixture.document.loadedClass;
  renderWorkspace(snapshot(records(fixture)));
  await settle();
  expect(within(file("broken.yaml")).getByText("Invalid YAML")).toBeVisible();
  expect(within(file("broken.yaml")).getByText("Validation errors")).toBeVisible();
  expect(panel().getByText("Servers: Unavailable")).toBeVisible();
  expect(panel().queryByText("No entries")).toBeNull();
  expect(totals().getByText("Errors: 1")).toBeVisible();
  expect(totals().getByText("Unavailable documents: 1")).toBeVisible();
});

it.each([
  { language: "en", label: "Search files" },
  { language: "ru", label: "Поиск файлов" },
  { language: "es", label: "Buscar archivos" },
  { language: "de", label: "Dateien suchen" },
  { language: "zh", label: "搜索文件" },
] satisfies { language: LanguageDto; label: string }[])(
  "uses $language and gives inert controls localized explanations",
  async ({ language, label }) => {
    const workspace = renderWorkspace(snapshot(records(), { language }));
    await settle();
    const input = sidebar().getByRole("searchbox", { name: label });
    expect(input.closest("[lang]")).toHaveAttribute("lang", language);
    const [add, settings] = sidebar().getAllByRole("button");
    expect(add).toHaveAttribute("aria-haspopup", "menu");
    expect(add).toHaveAccessibleDescription();
    expect(settings).toHaveAttribute("aria-disabled", "true");
    expect(settings).toHaveAccessibleDescription();
    fireEvent.click(settings);
    expect(workspace.workspaceSnapshot).toHaveBeenCalledTimes(1);
    expect(workspace.workspaceChanges).not.toHaveBeenCalled();
  },
);
