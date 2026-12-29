import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { FilePreviewDto } from "@bindings/FilePreviewDto";
import { App } from "@/app/App";
import { diskFile, fixtureWorkspaceId as workspaceId, records, snapshot } from "@/test/workspace-fixtures";
import { type Transport, TransportProvider } from "@/transport";
import type { DesktopFiles } from "@/transport/transport";

const original = diskFile("1", "config", { dirty: true });
const subject = { id: original.document.id, revision: original.document.revision };
const preview: FilePreviewDto = {
  path: "/fictional/Team  West/test.yaml", name: "test.yaml",
  class: { kind: "kubeconfig" }, syntaxError: null,
  counts: { users: 1, contexts: null, clusters: 2 }, diagnostics: { errors: 1, warnings: 2 },
};

async function renderFiles(publication = snapshot(records(original))) {
  const files = {
    submit: vi.fn<DesktopFiles["submit"]>().mockResolvedValue({ ticket: "ticket", workspaceId }),
    poll: vi.fn<DesktopFiles["poll"]>().mockResolvedValue({ kind: "cancelled" }),
    pick: vi.fn<DesktopFiles["pick"]>().mockResolvedValue(null),
    event: vi.fn<DesktopFiles["event"]>().mockResolvedValue({ unix: true, event: null }),
    reset: vi.fn<DesktopFiles["reset"]>(),
  };
  const host = {
    host: "desktop", files, appInfo: () => Promise.resolve({ name: "Kubesmith", version: "0" }),
    workspaceSnapshot: vi.fn<Transport["workspaceSnapshot"]>().mockResolvedValue(publication),
    workspaceChanges: vi.fn<Transport["workspaceChanges"]>().mockResolvedValue({
      workspaceId, cursor: publication.cursor, batches: [], resyncRequired: false,
    }),
  } satisfies Transport;
  const view = render(<TransportProvider transport={host}><App /></TransportProvider>);
  await screen.findByRole("button", { name: "config" });
  return { ...view, ...files, host };
}

function button(name: string) {
  return screen.getByRole("button", { name });
}

async function menu(trigger: string, action: string) {
  fireEvent.keyDown(button(trigger), { key: "Enter" });
  fireEvent.click(await screen.findByRole("menuitem", { name: action }));
}

afterEach(() => vi.restoreAllMocks());

it("requires deliberate paste, keeps multiline text out of the DOM and selects hidden memory work", async () => {
  const { host, submit, poll } = await renderFiles();
  const search = screen.getByRole("searchbox");
  fireEvent.change(search, { target: { value: "config" } });
  await menu("Add", "Paste YAML");
  const field = screen.getByLabelText("Kubeconfig YAML");
  expect(field).toHaveValue("");
  expect(button("Open")).toBeDisabled();
  const text = "apiVersion: v1\nkind: Config\n# fictional-private-tag\n";
  const getData = vi.fn(() => text);
  fireEvent.paste(field, { clipboardData: { getData } });
  expect(getData).toHaveBeenCalledExactlyOnceWith("text/plain");
  expect(field).not.toHaveValue(text);
  expect(window.document.body.innerHTML).not.toContain("fictional-private-tag");
  fireEvent.keyDown(field, { key: "Escape" });
  await waitFor(() => expect(button("Add")).toHaveFocus());
  expect(submit).not.toHaveBeenCalled();
  await menu("Add", "Paste YAML");
  const second = screen.getByLabelText("Kubeconfig YAML");
  expect(second).toHaveValue("");
  fireEvent.paste(second, { clipboardData: { getData } });
  fireEvent.change(screen.getByLabelText("File name"), { target: { value: "hidden" } });
  const memory = diskFile("2", "hidden");
  memory.document.needsDestination = true;
  memory.document.target = null;
  memory.row.displayPath = null;
  memory.row.sourceIds = [];
  host.workspaceSnapshot.mockResolvedValue(snapshot(records(original, memory), { cursor: "8" }));
  poll.mockResolvedValueOnce({ kind: "opened", id: memory.document.id });
  fireEvent.click(button("Open"));
  await screen.findByRole("heading", { name: "hidden" });
  expect(submit).toHaveBeenCalledExactlyOnceWith({ workspaceId, action: { kind: "paste", name: "hidden", text } });
  expect(search).toHaveValue("config");
  expect(screen.queryByRole("button", { name: "hidden" })).toBeNull();
  expect(screen.queryByLabelText("Kubeconfig YAML")).toBeNull();
});

it("opens a new document through the palette using an independent name", async () => {
  const { submit } = await renderFiles();
  vi.spyOn(window.navigator, "platform", "get").mockReturnValue("Linux");
  fireEvent.keyDown(window, { key: "k", ctrlKey: true });
  fireEvent.click(await screen.findByRole("option", { name: "New kubeconfig" }));
  const input = await screen.findByLabelText("File name");
  fireEvent.change(input, { target: { value: "config" } });
  fireEvent.click(button("Create"));
  await waitFor(() => expect(submit).toHaveBeenCalledExactlyOnceWith({ workspaceId, action: { kind: "new", name: "config" } }));
});

it("groups the files, replans after a folder change and binds validation to the last plan", async () => {
  const { pick, poll, submit, host } = await renderFiles();
  const folder = { handle: "folder-a", paths: ["~/old"] };
  const files = [preview, { ...preview, path: "~/second.yaml", name: "second.yaml" }];
  pick.mockResolvedValueOnce({ handle: "paths", paths: files.map((item) => item.path) })
    .mockResolvedValueOnce({ handle: "folder-b", paths: ["~/new"] });
  const failure = { kind: "failed", key: "file-error-in-use", message: "File already open" } as const;
  const item = { kind: "destination", path: "~/old/second (2).yaml", renamed: true, errors: 1 } as const;
  const copy = diskFile("2", "second (2).yaml");
  poll.mockResolvedValueOnce({ kind: "preview", review: "review", files, folder })
    .mockResolvedValueOnce({ kind: "copies", plan: "a", destinations: [failure, item] })
    .mockResolvedValueOnce({ kind: "copies", plan: "b", destinations: [failure, { ...item, path: "~/new/second (2).yaml" }] })
    .mockResolvedValueOnce({ kind: "copy-validation", errors: 1, decision: "validation" })
    .mockResolvedValueOnce({ kind: "committed", items: [failure, { kind: "opened", id: copy.document.id }] });
  await menu("Add", "Open file");
  const dialog = await screen.findByRole("dialog", { name: "Add files" });
  expect(within(dialog).getByRole("radio", { name: "Edit the original file" })).toBeChecked();
  fireEvent.click(within(dialog).getByRole("radio", { name: "Save a copy to a folder" }));
  await screen.findByText(item.path);
  fireEvent.click(button("Choose folder"));
  await screen.findByText("~/new/second (2).yaml");
  expect(submit).toHaveBeenLastCalledWith({
    workspaceId, action: { kind: "plan-copies", review: "review", folder: "folder-b", names: [null, null] },
  });
  fireEvent.click(button("Save copy and open"));
  await screen.findByRole("dialog", { name: "Continue with validation errors?" });
  expect(submit).toHaveBeenLastCalledWith({ workspaceId, action: { kind: "copy", review: "review", plan: "b" } });
  host.workspaceSnapshot.mockResolvedValue(snapshot(records(original, copy), { cursor: "8" }));
  fireEvent.click(button("Continue"));
  await screen.findByRole("heading", { name: "second (2).yaml" });
  expect(screen.getByText("File results")).toBeVisible();
  expect(screen.getByText(/File already open/)).toBeVisible();
  expect(submit).toHaveBeenLastCalledWith({ workspaceId, action: { kind: "resolve", decision: "validation", answer: "acknowledge" } });
});

it("keeps disk writes unavailable in read-only mode and permits memory admission", async () => {
  const data = snapshot(records(original));
  data.settings!.readOnly.value = true;
  const { submit, poll, pick } = await renderFiles(data);
  expect(button("Save")).toHaveAttribute("aria-disabled", "true");
  fireEvent.click(button("Save as…"));
  expect(pick).not.toHaveBeenCalled();
  pick.mockResolvedValueOnce({ handle: "paths", paths: [preview.path] });
  poll.mockResolvedValueOnce({ kind: "preview", review: "r", files: [preview], folder: null });
  await menu("Add", "Open file");
  expect(await screen.findAllByRole("radio")).toHaveLength(2);
  expect(screen.getByText(/cannot write kubeconfig/)).toBeVisible();
  fireEvent.click(screen.getByRole("radio", { name: "Keep in memory" }));
  fireEvent.click(button("Open"));
  await waitFor(() => expect(submit).toHaveBeenLastCalledWith({ workspaceId, action: { kind: "memory", review: "r" } }));
});

it("keeps a closed source selectable without IO until explicit Reopen", async () => {
  const data = snapshot(records(original));
  data.documents = [];
  data.rows[0] = { ...original.row, id: { kind: "source", id: original.source.id } };
  data.sources[0] = { ...original.source, documentId: null, loadState: { kind: "unavailable", reason: { kind: "closed" } } };
  const { submit, poll } = await renderFiles(data);
  fireEvent.click(button("config"));
  expect(submit).not.toHaveBeenCalled();
  poll.mockResolvedValueOnce({ kind: "preview", review: "r", files: [preview], folder: null });
  fireEvent.click(button("Reopen"));
  await screen.findByRole("dialog");
  expect(submit).toHaveBeenLastCalledWith({ workspaceId, action: { kind: "reopen", source: original.source.id } });
  fireEvent.click(button("Cancel"));
  expect(submit).toHaveBeenLastCalledWith({ workspaceId, action: { kind: "cancel", review: "r" } });
});

it.each(["MacIntel", "Linux"])("guards composing and repeated Save shortcuts on %s and keeps B separate from C", async (platform) => {
  vi.spyOn(window.navigator, "platform", "get").mockReturnValue(platform);
  const memory = diskFile("1", "config");
  memory.document.needsDestination = true;
  memory.document.target = null;
  const { host, submit, pick, poll } = await renderFiles(snapshot(records(memory)));
  const chord = { key: "s", metaKey: platform === "MacIntel", ctrlKey: platform === "Linux" };
  fireEvent.compositionStart(window);
  fireEvent.keyDown(window, chord);
  fireEvent.compositionEnd(window);
  fireEvent.keyDown(window, { ...chord, repeat: true });
  fireEvent.keyDown(window, { ...chord, isComposing: true });
  expect(pick).not.toHaveBeenCalled();
  await act(async () => { fireEvent.keyDown(window, chord); await pick.mock.results[0].value; });
  expect(pick).toHaveBeenCalledExactlyOnceWith({ kind: "save-as", subject });
  expect(submit).not.toHaveBeenCalled();
  pick.mockResolvedValueOnce({ handle: "B", paths: ["/fictional/B"] }).mockResolvedValueOnce({ handle: "C", paths: ["/fictional/C"] });
  const saved = diskFile("1", "B", { path: "/fictional/B" });
  saved.document.revision = "9007199254740994";
  const next = { id: saved.document.id, revision: saved.document.revision };
  host.workspaceSnapshot.mockResolvedValue(snapshot(records(saved), { cursor: "8" }));
  poll.mockResolvedValueOnce({ kind: "saved", revision: saved.document.revision })
    .mockResolvedValueOnce({ kind: "exported", subject: next, path: "/fictional/C" });
  fireEvent.keyDown(window, chord);
  await screen.findByRole("heading", { name: "B" });
  expect(submit).toHaveBeenLastCalledWith({ workspaceId, action: { kind: "save-as", subject, selection: "B" } });
  await menu("File actions", "Export without secrets");
  await screen.findByText("/fictional/C");
  expect(submit).toHaveBeenLastCalledWith({ workspaceId, action: { kind: "export", subject: next, selection: "C" } });
  fireEvent.keyDown(window, chord);
  expect(submit).toHaveBeenLastCalledWith({ workspaceId, action: { kind: "save", subject: next } });
});

it("preserves comparison after cancelled Save As and separately confirms discard for Reload", async () => {
  const { poll, pick, submit } = await renderFiles();
  poll.mockResolvedValueOnce({ kind: "comparison", decision: "cmp", subject, status: "different",
    path: original.document.target!, current: { errors: 1, warnings: 0 }, inspected: null, syntax: true })
    .mockResolvedValueOnce({ kind: "discard", decision: "discard", subject, reload: true });
  fireEvent.click(button("Save"));
  await screen.findByRole("dialog", { name: "Replace the file on disk?" });
  expect(button("Cancel")).toHaveFocus();
  expect(screen.queryByRole("tooltip")).toBeNull();
  expect(within(screen.getByRole("dialog")).getAllByText(original.document.target!)).toHaveLength(1);
  await act(async () => { fireEvent.click(button("Save as…")); await pick.mock.results[0].value; });
  expect(submit).toHaveBeenCalledTimes(1);
  fireEvent.click(button("Reload"));
  await screen.findByRole("dialog", { name: "Discard changes and reload?" });
  expect(button("Cancel")).toHaveFocus();
  fireEvent.click(button("Discard"));
  expect(submit).toHaveBeenLastCalledWith({ workspaceId, action: { kind: "resolve", decision: "discard", answer: "discard" } });
});

it("reviews hidden documents on exit and blocks discard on a changed revision", async () => {
  const { event, host, submit } = await renderFiles();
  const search = screen.getByRole("searchbox");
  fireEvent.change(search, { target: { value: "hidden" } });
  const changed = diskFile("1", "config");
  changed.document.revision = "9007199254740994";
  host.workspaceSnapshot.mockResolvedValue(snapshot(records(changed), { cursor: "8" }));
  event.mockResolvedValueOnce({ unix: true, event: { kind: "exit-review", decision: "exit", protected: [subject] } });
  await screen.findByRole("dialog", { name: "Quit without saving?" });
  await waitFor(() => expect(button("Discard and quit")).toBeDisabled());
  expect(button("Cancel")).toHaveFocus();
  fireEvent.keyDown(button("Cancel"), { key: "Escape" });
  expect(submit).toHaveBeenCalledExactlyOnceWith({ workspaceId, action: { kind: "resolve", decision: "exit", answer: "cancel" } });
});

it("blocks an old exit decision if another memory file becomes visible", async () => {
  const { event, host } = await renderFiles();
  const another = diskFile("2", "new");
  another.document.needsDestination = true;
  another.document.target = null;
  host.workspaceSnapshot.mockResolvedValue(snapshot(records(original, another), { cursor: "8" }));
  event.mockResolvedValueOnce({ unix: true, event: { kind: "exit-review", decision: "exit", protected: [subject] } });
  await screen.findByRole("dialog", { name: "Quit without saving?" });
  await waitFor(() => expect(button("Discard and quit")).toBeDisabled());
});

it("keeps navigation available during confirmed replacement and asks again for validation", async () => {
  const { submit, poll } = await renderFiles();
  poll.mockResolvedValueOnce({ kind: "comparison", decision: "cmp", subject, status: "missing",
    path: original.document.target!, current: { errors: 2, warnings: 0 }, inspected: null, syntax: false })
    .mockResolvedValueOnce({ kind: "pending" })
    .mockResolvedValueOnce({ kind: "validation", decision: "validation", subject, path: original.document.target!, errors: 2, export: false });
  fireEvent.click(button("Save"));
  await screen.findByRole("dialog", { name: "Recreate the missing file?" });
  fireEvent.click(button("Recreate file"));
  expect(submit).toHaveBeenLastCalledWith({ workspaceId, action: { kind: "resolve", decision: "cmp", answer: "recreate" } });
  expect(screen.queryByRole("dialog")).toBeNull();
  fireEvent.click(screen.getByRole("tab", { name: "Users" }));
  await screen.findByRole("dialog", { name: "Continue with validation errors?" });
  fireEvent.click(button("Continue"));
  expect(submit).toHaveBeenLastCalledWith({ workspaceId, action: { kind: "resolve", decision: "validation", answer: "acknowledge" } });
});
