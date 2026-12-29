import { act, fireEvent, render, screen } from "@testing-library/react";
import { useState, useSyncExternalStore } from "react";
import type { SourceSummaryDto } from "@bindings/SourceSummaryDto";
import type { WorkspaceChangesDto } from "@bindings/WorkspaceChangesDto";
import type { WorkspaceSnapshotDto } from "@bindings/WorkspaceSnapshotDto";
import { createWorkspaceClient, type WorkspacePollScheduler } from "@/app/workspace-client";
import type { Transport } from "@/transport/transport";

const WORKSPACE = "workspace +% / alpha";
const RESTARTED = "other / workspace";
const LARGE_CURSOR = "9007199254740993";
const MAX_CURSOR = "18446744073709551615";

function initializing(workspaceId = WORKSPACE): WorkspaceSnapshotDto {
  return {
    workspaceId,
    cursor: "0",
    mode: "local",
    startup: { kind: "initializing" },
    progress: { attempted: null, remaining: null, reconciliationPending: true },
    monitor: { kind: "off" },
    settings: null,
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
  };
}

function loaded(workspaceId: string, cursor: string, displayName = "demo.yaml"): WorkspaceSnapshotDto {
  const initial = initializing(workspaceId);
  const documentId = { workspaceId, sequence: "1" };
  const sourceId = { workspaceId, sequence: "1" };
  const revision = "1";
  const path = `/fictional/${displayName}`;
  return {
    ...initial,
    cursor,
    startup: { kind: "ready" },
    progress: { attempted: 1, remaining: 0, reconciliationPending: false },
    monitor: { kind: "ready", generation: "1", reconciliation: "1" },
    settings: {
      language: { value: "system", origin: "built-in", overridden: false },
      theme: { value: "system", origin: "built-in", overridden: false },
      readOnly: { value: false, origin: "built-in", overridden: false },
      backup: { value: true, origin: "built-in", overridden: false },
      problems: [],
    },
    sources: [
      {
        id: sourceId,
        documentId,
        loadState: { kind: "loaded" },
        displayName,
        displayPath: path,
        origin: "file",
        observedClass: { kind: "kubeconfig" },
        isBackup: false,
      },
    ],
    documents: [
      {
        id: documentId,
        revision,
        displayName,
        origin: { kind: "disk", sourcePath: path },
        target: path,
        dirty: false,
        needsDestination: false,
        canUndo: false,
        canRedo: false,
        loadedClass: { kind: "kubeconfig" },
        syntaxError: null,
        externalState: { kind: "unchanged" },
        diagnostics: { errors: 0, warnings: 0 },
        counts: { clusters: 0, users: 1, contexts: 0 },
        entries: {
          clusters: { kind: "available", rows: [] },
          users: {
            kind: "available",
            rows: [
              {
                id: { workspaceId, documentId, revision, kind: "user", index: 0 },
                index: 0,
                name: "demo-user",
                nameState: "present",
              },
            ],
          },
          contexts: { kind: "available", rows: [] },
        },
        currentContext: { kind: "unset" },
      },
    ],
    rows: [
      {
        id: { kind: "document", id: documentId },
        sourceIds: [sourceId],
        primarySource: sourceId,
        displayName,
        displayPath: path,
        isBackup: false,
      },
    ],
    totals: { ...initial.totals, openDocumentCount: 1, fileRowCount: 1 },
  };
}

function changes(
  { workspaceId, cursor }: WorkspaceSnapshotDto,
  batches: WorkspaceChangesDto["batches"] = [],
  resyncRequired = false,
): WorkspaceChangesDto {
  return { workspaceId, cursor, batches, resyncRequired };
}

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((settle) => {
    resolve = settle;
  });
  return { promise, resolve };
}

function scheduler() {
  const pending = new Set<() => Promise<void>>();
  const schedule: WorkspacePollScheduler = (poll) => {
    pending.add(poll);
    return () => pending.delete(poll);
  };
  function next() {
    const poll = pending.values().next().value;
    if (!poll) {
      throw new Error("No poll is scheduled");
    }
    pending.delete(poll);
    return poll();
  }
  return { schedule, next, pending };
}

function fakeTransport() {
  return {
    workspaceSnapshot: vi.fn<Transport["workspaceSnapshot"]>(),
    workspaceChanges: vi.fn<Transport["workspaceChanges"]>(),
  };
}

it("loads on subscription and replaces all data from one snapshot after metadata", async () => {
  const initial = initializing();
  const materialized = loaded(WORKSPACE, "7");
  const recovery = deferred<WorkspaceSnapshotDto>();
  const clock = scheduler();
  const transport = fakeTransport();
  transport.workspaceSnapshot.mockResolvedValueOnce(initial).mockReturnValueOnce(recovery.promise);
  transport.workspaceChanges
    .mockResolvedValueOnce(changes(
      { ...initial, cursor: "1" },
      [{ cursor: "1", events: [{ kind: "status" }] }],
    ))
    .mockResolvedValueOnce(changes(materialized));
  const client = createWorkspaceClient(transport, clock.schedule);
  const notify = vi.fn();

  expect(client.getSnapshot()).toMatchObject({ status: "loading", snapshot: null });
  expect(transport.workspaceSnapshot).not.toHaveBeenCalled();
  const unsubscribe = client.subscribe(notify);
  await Promise.resolve();
  const previous = client.getSnapshot();
  expect(previous.snapshot).toBe(initial);

  const recoveryPoll = clock.next();
  await Promise.resolve();
  expect(clock.pending.size).toBe(0);
  expect(transport.workspaceSnapshot).toHaveBeenCalledTimes(2);
  expect(client.getSnapshot()).toBe(previous);
  recovery.resolve(materialized);
  await recoveryPoll;

  expect(client.getSnapshot()).toMatchObject({
    status: "ready",
    selectionGeneration: previous.selectionGeneration,
  });
  expect(client.getSnapshot().snapshot).toBe(materialized);
  expect(notify).toHaveBeenCalledTimes(2);
  const accepted = client.getSnapshot();
  await clock.next();
  expect(transport.workspaceChanges).toHaveBeenNthCalledWith(1, WORKSPACE, "0");
  expect(transport.workspaceChanges).toHaveBeenNthCalledWith(2, WORKSPACE, "7");
  expect(transport.workspaceSnapshot).toHaveBeenCalledTimes(2);
  expect(client.getSnapshot()).toBe(accepted);
  unsubscribe();
  expect(clock.pending.size).toBe(0);
});

it.each([
  { reason: "a history gap", cursor: "90", resync: true },
  { reason: "journal metadata", cursor: "8", resync: false },
])("recovers $reason independently for two readers", async ({ cursor, resync }) => {
  const initial = loaded(WORKSPACE, "7");
  const next: WorkspaceSnapshotDto = {
    ...initial,
    cursor,
    monitor: { kind: "ready", generation: "1", reconciliation: cursor },
  };
  const batches: WorkspaceChangesDto["batches"] = resync
    ? []
    : [{ cursor, events: [{ kind: "status" }] }];
  const firstClock = scheduler();
  const secondClock = scheduler();
  const transport = fakeTransport();
  transport.workspaceSnapshot
    .mockResolvedValueOnce(initial)
    .mockResolvedValueOnce(initial)
    .mockResolvedValue(next);
  transport.workspaceChanges.mockImplementation((_workspaceId, after) =>
    Promise.resolve(after === initial.cursor ? changes(next, batches, resync) : changes(next)),
  );
  const first = createWorkspaceClient(transport, firstClock.schedule);
  const second = createWorkspaceClient(transport, secondClock.schedule);
  const stopFirst = first.subscribe(vi.fn());
  const stopSecond = second.subscribe(vi.fn());
  await Promise.resolve();

  await firstClock.next();
  expect(first.getSnapshot().snapshot).toBe(next);
  expect(second.getSnapshot().snapshot).toBe(initial);
  await secondClock.next();
  expect(second.getSnapshot().snapshot).toBe(next);
  expect(transport.workspaceChanges).toHaveBeenNthCalledWith(1, WORKSPACE, "7");
  expect(transport.workspaceChanges).toHaveBeenNthCalledWith(2, WORKSPACE, "7");
  stopFirst();
  await secondClock.next();
  expect(firstClock.pending.size).toBe(0);
  expect(transport.workspaceChanges).toHaveBeenNthCalledWith(3, WORKSPACE, cursor);
  expect(transport.workspaceSnapshot).toHaveBeenCalledTimes(4);
  stopSecond();
});

it("keeps a source-only publication even when the document revision is unchanged", async () => {
  const initial = loaded(WORKSPACE, "7");
  const id = { workspaceId: WORKSPACE, sequence: "2" };
  const initialClass = { kind: "unreadable", reason: "not-found" } as const;
  const missing: SourceSummaryDto = {
    id,
    documentId: null,
    loadState: { kind: "unavailable", reason: { kind: "content", class: initialClass } },
    displayName: "absent.yaml",
    displayPath: "/fictional/absent.yaml",
    origin: "file",
    observedClass: initialClass,
    isBackup: false,
  };
  const before: WorkspaceSnapshotDto = {
    ...initial,
    progress: { ...initial.progress, attempted: 2 },
    totals: { ...initial.totals, fileRowCount: 2, unavailableSourceCount: 1 },
    sources: [...initial.sources, missing],
    rows: [...initial.rows, {
      id: { kind: "source", id },
      sourceIds: [id],
      primarySource: id,
      displayName: missing.displayName,
      displayPath: missing.displayPath,
      isBackup: false,
    }],
  };
  const observedClass = { kind: "not-kubeconfig", reason: "no-kubeconfig-keys" } as const;
  const after: WorkspaceSnapshotDto = {
    ...before,
    cursor: "8",
    sources: [...initial.sources, {
      ...missing,
      observedClass,
      loadState: { kind: "unavailable", reason: { kind: "content", class: observedClass } },
    }],
  };
  const clock = scheduler();
  const transport = fakeTransport();
  transport.workspaceSnapshot.mockResolvedValueOnce(before).mockResolvedValueOnce(after);
  transport.workspaceChanges.mockResolvedValueOnce(changes(
    after,
    [{ cursor: after.cursor, events: [{ kind: "source", id }] }],
  ));
  const client = createWorkspaceClient(transport, clock.schedule);
  const unsubscribe = client.subscribe(vi.fn());
  await Promise.resolve();
  const { selectionGeneration } = client.getSnapshot();

  await clock.next();

  expect(client.getSnapshot().snapshot).toBe(after);
  expect(client.getSnapshot().snapshot?.documents[0].revision).toBe(before.documents[0].revision);
  expect(client.getSnapshot().selectionGeneration).toBe(selectionGeneration);
  unsubscribe();
});

it("preserves exact cursor strings and rejects a lower snapshot after a future-cursor resync", async () => {
  const initial = loaded(WORKSPACE, LARGE_CURSOR);
  const current = loaded(WORKSPACE, MAX_CURSOR);
  const lower = loaded(WORKSPACE, "18446744073709551614");
  const clock = scheduler();
  const transport = fakeTransport();
  transport.workspaceSnapshot
    .mockResolvedValueOnce(initial)
    .mockResolvedValueOnce(current)
    .mockResolvedValueOnce(lower);
  transport.workspaceChanges
    .mockResolvedValueOnce(changes(current, [], true))
    .mockResolvedValueOnce(changes(lower, [], true))
    .mockResolvedValueOnce(changes(current));
  const client = createWorkspaceClient(transport, clock.schedule);
  const unsubscribe = client.subscribe(vi.fn());
  await Promise.resolve();

  await clock.next();
  expect(client.getSnapshot().snapshot).toBe(current);
  const accepted = client.getSnapshot();
  await clock.next();
  expect(client.getSnapshot()).toBe(accepted);
  await clock.next();

  expect(transport.workspaceChanges.mock.calls).toEqual([
    [WORKSPACE, LARGE_CURSOR],
    [WORKSPACE, MAX_CURSOR],
    [WORKSPACE, MAX_CURSOR],
  ]);
  expect(transport.workspaceSnapshot).toHaveBeenCalledTimes(3);
  unsubscribe();
});

it("resets the selection scope for a new workspace", async () => {
  const initial = loaded(WORKSPACE, MAX_CURSOR);
  const replacement = loaded(RESTARTED, "7", "restarted.yaml");
  const clock = scheduler();
  const transport = fakeTransport();
  transport.workspaceSnapshot.mockResolvedValueOnce(initial).mockResolvedValueOnce(replacement);
  transport.workspaceChanges
    .mockResolvedValueOnce(changes(replacement, [], true))
    .mockResolvedValueOnce(changes(replacement));
  const client = createWorkspaceClient(transport, clock.schedule);
  const notifications: ReturnType<typeof client.getSnapshot>[] = [];
  const unsubscribe = client.subscribe(() => notifications.push(client.getSnapshot()));
  await Promise.resolve();
  const previous = client.getSnapshot();

  await clock.next();

  expect(notifications).toEqual([
    previous,
    { status: "ready", snapshot: replacement, selectionGeneration: previous.selectionGeneration + 1 },
  ]);
  expect(client.getSnapshot().snapshot?.documents[0].id).toEqual({
    workspaceId: RESTARTED,
    sequence: initial.documents[0].id.sequence,
  });
  expect(client.getSnapshot().snapshot?.sources[0].id.workspaceId).toBe(RESTARTED);
  expect(client.getSnapshot().snapshot?.documents[0].entries.users).toMatchObject({
    kind: "available",
    rows: [{ id: { workspaceId: RESTARTED, revision: "1", index: 0 } }],
  });
  await clock.next();
  expect(transport.workspaceChanges).toHaveBeenNthCalledWith(2, RESTARTED, "7");
  unsubscribe();
});

it("discards slow recovery and changes responses from superseded retries", async () => {
  const initial = loaded(WORKSPACE, "7");
  const replacement = loaded(RESTARTED, "7");
  const oldRecovery = deferred<WorkspaceSnapshotDto>();
  const oldChanges = deferred<WorkspaceChangesDto>();
  const clock = scheduler();
  const transport = fakeTransport();
  transport.workspaceSnapshot
    .mockResolvedValueOnce(initial)
    .mockReturnValueOnce(oldRecovery.promise)
    .mockResolvedValueOnce(initial)
    .mockResolvedValueOnce(replacement);
  transport.workspaceChanges
    .mockResolvedValueOnce(changes({ ...initial, cursor: "8" }, [], true))
    .mockReturnValueOnce(oldChanges.promise);
  const client = createWorkspaceClient(transport, clock.schedule);
  const unsubscribe = client.subscribe(vi.fn());
  await Promise.resolve();
  const oldRecoveryPoll = clock.next();
  await Promise.resolve();

  client.retry();
  await Promise.resolve();
  const oldChangesPoll = clock.next();
  client.retry();
  await Promise.resolve();
  const accepted = client.getSnapshot();
  expect(accepted.snapshot).toBe(replacement);

  const superseded = loaded(WORKSPACE, MAX_CURSOR);
  oldRecovery.resolve(superseded);
  oldChanges.resolve(changes(superseded, [], true));
  await Promise.all([oldRecoveryPoll, oldChangesPoll]);

  expect(client.getSnapshot()).toBe(accepted);
  expect(transport.workspaceSnapshot).toHaveBeenCalledTimes(4);
  expect(clock.pending.size).toBe(1);
  unsubscribe();
});

it("keeps the accepted snapshot stale on failure until an explicit retry succeeds", async () => {
  const initial = loaded(WORKSPACE, "7");
  const recovered = loaded(WORKSPACE, "8");
  const retry = deferred<WorkspaceSnapshotDto>();
  const clock = scheduler();
  const transport = fakeTransport();
  transport.workspaceSnapshot
    .mockRejectedValueOnce(new Error("Initial read failed"))
    .mockResolvedValueOnce(initial)
    .mockReturnValueOnce(retry.promise);
  transport.workspaceChanges.mockRejectedValueOnce(new Error("Changes read failed"));
  const client = createWorkspaceClient(transport, clock.schedule);
  const unsubscribe = client.subscribe(vi.fn());
  await Promise.resolve();
  expect(client.getSnapshot()).toMatchObject({ status: "failed", snapshot: null });
  expect(clock.pending.size).toBe(0);

  client.retry();
  expect(client.getSnapshot().status).toBe("loading");
  await Promise.resolve();
  const accepted = client.getSnapshot();
  await clock.next();

  expect(client.getSnapshot()).toEqual({ ...accepted, status: "stale" });
  expect(client.getSnapshot().snapshot).toBe(initial);
  expect(clock.pending.size).toBe(0);
  client.retry();
  expect(client.getSnapshot().status).toBe("stale");
  retry.resolve(recovered);
  await retry.promise;
  expect(client.getSnapshot()).toEqual({ ...accepted, snapshot: recovered });
  expect(clock.pending.size).toBe(1);
  unsubscribe();
});

it("keeps React input and cached rows usable during a delayed read and detaches on unmount", async () => {
  const initial = loaded(WORKSPACE, "7");
  const next: WorkspaceSnapshotDto = {
    ...initial,
    cursor: "8",
    startup: { kind: "awaiting-reconciliation" },
    progress: { attempted: 25, remaining: 75, reconciliationPending: true },
    monitor: { kind: "reconciling", generation: "2" },
  };
  const late = deferred<WorkspaceSnapshotDto>();
  const clock = scheduler();
  const transport = fakeTransport();
  transport.workspaceSnapshot.mockResolvedValueOnce(initial).mockReturnValueOnce(late.promise);
  transport.workspaceChanges.mockResolvedValueOnce(changes(
    next,
    [{ cursor: "8", events: [{ kind: "status" }] }],
  ));
  const client = createWorkspaceClient(transport, clock.schedule);

  function Harness() {
    const { snapshot } = useSyncExternalStore(client.subscribe, client.getSnapshot);
    const [query, setQuery] = useState("");
    return (
      <>
        <input value={query} onChange={(event) => setQuery(event.target.value)} />
        <ul>
          {snapshot?.rows.filter((row) => row.displayName.includes(query)).map((row) => (
            <li key={row.id.id.sequence}>{row.displayName}</li>
          ))}
        </ul>
      </>
    );
  }

  const view = render(<Harness />);
  expect(await screen.findByText("demo.yaml")).toBeInTheDocument();
  const reading = clock.next();
  await Promise.resolve();
  expect(transport.workspaceSnapshot).toHaveBeenCalledTimes(2);
  expect(clock.pending.size).toBe(0);
  const input = screen.getByRole("textbox");
  fireEvent.change(input, { target: { value: "elsewhere" } });
  expect(screen.queryByText("demo.yaml")).not.toBeInTheDocument();
  fireEvent.change(input, { target: { value: "demo" } });
  expect(screen.getByText("demo.yaml")).toBeInTheDocument();
  expect(client.getSnapshot().snapshot).toBe(initial);

  view.unmount();
  await act(async () => {
    late.resolve(next);
    await reading;
  });

  expect(client.getSnapshot().snapshot).toBe(initial);
  expect(clock.pending.size).toBe(0);
  expect(transport.workspaceChanges).toHaveBeenCalledOnce();
});
