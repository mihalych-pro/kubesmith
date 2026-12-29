import type { FileCompletion } from "@bindings/FileCompletion";
import type { FileHostEventsDto } from "@bindings/FileHostEventsDto";
import { createFileClient } from "@/app/files/file-client";
import { diskFile, fixtureWorkspaceId as workspaceId, records, snapshot } from "@/test/workspace-fixtures";
import { type DesktopFiles, TransportError } from "@/transport/transport";

const ticket = { workspaceId, ticket: "ticket" };
const input = diskFile("1", "fixture.yaml", { dirty: true });
const subject = { id: input.document.id, revision: input.document.revision };
const publication = snapshot(records(input));
const clientHost = () => ({
  pick: vi.fn<DesktopFiles["pick"]>().mockResolvedValue(null),
  submit: vi.fn<DesktopFiles["submit"]>().mockResolvedValue(ticket),
  poll: vi.fn<DesktopFiles["poll"]>().mockResolvedValue({ kind: "pending" }),
  reset: vi.fn<DesktopFiles["reset"]>().mockResolvedValue({ workspaceId, ticket: "cleanup" }),
  event: vi.fn<DesktopFiles["event"]>().mockResolvedValue({ unix: true, event: null }),
});

function start(host = clientHost()) {
  const refresh = vi.fn();
  const select = vi.fn();
  const client = createFileClient(host, workspaceId, refresh);
  const stop = client.subscribe(vi.fn());
  client.published(publication, select);
  return { client, host, stop, refresh, select };
}

beforeEach(() => { vi.useFakeTimers(); });
afterEach(() => { vi.useRealTimers(); });

it("does not overlap event reads and ignores the last drop after unmount", async () => {
  const { host, stop } = start();
  let deliver!: (event: FileHostEventsDto) => void;
  host.event.mockReturnValue(new Promise((resolve) => { deliver = resolve; }));
  await vi.advanceTimersByTimeAsync(900);
  expect(host.event).toHaveBeenCalledTimes(1);
  stop();
  deliver({ unix: true, event: { kind: "drop", selection: { handle: "drop", paths: ["file"] } } });
  await vi.advanceTimersByTimeAsync(500);
  expect(host.submit).not.toHaveBeenCalled();
  expect(host.event).toHaveBeenCalledTimes(1);
});

it("consumes a drop once and does not replace newer deliberate selection after pending work", async () => {
  const { host, client, select, stop } = start();
  host.event.mockResolvedValueOnce({ unix: true, event: { kind: "drop", selection: { handle: "drop", paths: ["file"] } } });
  host.poll.mockResolvedValueOnce({ kind: "pending" }).mockResolvedValueOnce({
    kind: "preview", review: "preview", files: [], folder: null,
  }).mockResolvedValueOnce({ kind: "committed", items: [{ kind: "opened", id: subject.id }] });
  await vi.advanceTimersByTimeAsync(20);
  client.selected();
  client.submit({ kind: "new", name: "blocked" });
  await vi.advanceTimersByTimeAsync(350);
  expect(host.submit).toHaveBeenCalledExactlyOnceWith({ workspaceId, action: { kind: "preview", selection: "drop" } });
  expect(host.poll.mock.calls).toEqual([[ticket], [ticket]]);
  expect(client.getSnapshot().prompt).toMatchObject({ kind: "preview", dropped: true });
  client.submit({ kind: "memory", review: "preview" });
  await vi.advanceTimersByTimeAsync(100);
  client.published(snapshot(records(input)), select);
  expect(select).not.toHaveBeenCalled();
  stop();
});

it("resets an abandoned slot on client replacement and waits for a new snapshot without repeating the write", async () => {
  const original = start();
  const { host } = original;
  let deliver!: (outcome: FileCompletion) => void;
  host.poll.mockReturnValueOnce(new Promise((resolve) => { deliver = resolve; })).mockResolvedValueOnce({ kind: "reset" });
  original.client.submit({ kind: "save", subject });
  await vi.advanceTimersByTimeAsync(40);
  expect(host.reset).not.toHaveBeenCalled();
  original.stop();
  const replacement = start(host);
  await vi.advanceTimersByTimeAsync(500);
  expect(host.reset).toHaveBeenCalledOnce();
  expect(host.poll).toHaveBeenLastCalledWith({ workspaceId, ticket: "cleanup" });
  deliver({ kind: "saved", revision: "100" });
  await vi.advanceTimersByTimeAsync(500);
  expect(original.refresh).not.toHaveBeenCalled();
  expect(replacement.refresh).toHaveBeenCalledOnce();
  replacement.client.submit({ kind: "save", subject });
  expect(host.submit).toHaveBeenCalledOnce();
  replacement.client.published(snapshot(records(input)), replacement.select);
  expect(replacement.client.getSnapshot().busy).toBe(false);
  replacement.stop();
});

it("ignores an unknown poll rejection and queues only cleanup after a lost reply", async () => {
  const { host, client, stop } = start();
  host.poll.mockRejectedValueOnce(new Error("fictional private detail")).mockResolvedValueOnce({ kind: "reset" });
  client.submit({ kind: "save", subject });
  await vi.advanceTimersByTimeAsync(500);
  expect(host.reset).toHaveBeenCalledOnce();
  expect(host.submit).toHaveBeenCalledOnce();
  expect(client.getSnapshot().notice).toEqual({ label: "file-error-action" });
  stop();
});

it("waits for reconciliation even when the new folder overlaps an existing source", async () => {
  const { host, client, stop, select } = start();
  host.pick.mockResolvedValueOnce({ handle: "folder", paths: ["/fictional"] });
  host.poll.mockResolvedValueOnce({ kind: "folder-queued", generation: "9007199254740993" });
  client.submit({ kind: "add-folder" });
  await vi.advanceTimersByTimeAsync(100);
  expect(host.submit).toHaveBeenCalledWith({ workspaceId, action: { kind: "add-folder", selection: "folder" } });
  const next = snapshot(records(input));
  next.monitor = { kind: "ready", generation: "9007199254740992", reconciliation: "1" };
  client.published(next, select);
  expect(client.getSnapshot().busy).toBe(true);
  next.progress.reconciliationPending = true;
  next.monitor = { kind: "degraded", generation: "9007199254740994", reason: { kind: "disconnected" } };
  client.published(next, select);
  expect(client.getSnapshot().busy).toBe(true);
  next.progress.reconciliationPending = false;
  client.published(next, select);
  expect(client.getSnapshot().notice?.label).toBe("file-result-folder");
  expect(select).not.toHaveBeenCalled();
  stop();
});

it("preserves a failed write through a new exit review without replaying it", async () => {
  const { host, client, stop } = start();
  host.poll.mockRejectedValueOnce(new TransportError({ kind: "io", message: "File locked" }))
    .mockResolvedValueOnce({ kind: "cancelled" });
  client.submit({ kind: "save", subject });
  await vi.advanceTimersByTimeAsync(200);
  host.event.mockResolvedValue({ unix: true, event: { kind: "exit-review", decision: "exit", protected: [subject] } });
  await vi.advanceTimersByTimeAsync(500);
  expect(client.getSnapshot().notice?.error).toBe("File locked");
  expect(client.getSnapshot().prompt?.kind).toBe("exit-review");
  client.cancel();
  await vi.advanceTimersByTimeAsync(500);
  expect(client.getSnapshot().prompt).toBeNull();
  expect(host.submit.mock.calls).toEqual([
    [{ workspaceId, action: { kind: "save", subject } }],
    [{ workspaceId, action: { kind: "resolve", decision: "exit", answer: "cancel" } }],
  ]);
  stop();
});

it("honors Escape while the owner is planning names and never commits that plan", async () => {
  const { host, client, stop } = start();
  host.poll.mockResolvedValueOnce({ kind: "preview", review: "r", files: [], folder: null })
    .mockResolvedValueOnce({ kind: "pending" })
    .mockResolvedValueOnce({ kind: "copies", plan: "p", destinations: [] })
    .mockResolvedValueOnce({ kind: "cancelled" });
  client.submit({ kind: "preview", selection: "s" });
  await vi.advanceTimersByTimeAsync(10);
  client.submit({ kind: "plan-copies", folder: "f", names: [], review: "r" });
  await vi.advanceTimersByTimeAsync(20);
  client.cancel();
  await vi.advanceTimersByTimeAsync(100);
  expect(client.getSnapshot().prompt).toBeNull();
  expect(host.submit).toHaveBeenLastCalledWith({ workspaceId, action: { kind: "cancel", review: "r" } });
  stop();
});
