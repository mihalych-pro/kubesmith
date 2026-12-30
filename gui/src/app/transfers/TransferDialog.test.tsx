import type { BrowserStorage } from "@bindings/BrowserStorage";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { WorkspaceSnapshotDto } from "@bindings/WorkspaceSnapshotDto";
import { WorkspaceShell } from "@/app/WorkspaceShell";
import { createHttpTransport } from "@/transport";
import { createUiTexts } from "@/i18n/ui-texts";
import { UiTextProvider } from "@/i18n/UiTextProvider";
import { diskFile, snapshot, fixtureWorkspaceId as workspaceId } from "@/test/workspace-fixtures";

const first = "company.yaml";
const second = "company (2).yaml";
const remove = "Remove from shared workspace";
const button = (name: string) => screen.getByRole("button", { name });
const dialog = () => within(screen.getByRole("dialog"));
const confirm = () => dialog().getByRole("button", { name: "Download" });

function publication(...names: string[]) {
  const data = snapshot();
  data.mode = "browser";
  if (!names.length) data.startup = { kind: "browser-empty" };
  for (const displayName of names) {
    const { document, row } = diskFile(displayName === first ? "1" : "2", displayName);
    data.documents.push({ ...document, origin: { kind: "uploaded" }, target: null, needsDestination: true });
    data.rows.push({ ...row, displayPath: null, primarySource: null, sourceIds: [] });
  }
  return data;
}

function setup(initial = publication(first), catalog: BrowserStorage = {
  workspaceId, writable: false, folders: [], files: [], bindings: [],
}, browserOnly = false, language = "en") {
  const refresh = vi.fn();
  const fetch = vi.fn<typeof window.fetch>();
  const transfers = createHttpTransport((url, options) => url === "/api/workspace/storage"
    ? Promise.resolve(Response.json(catalog))
    : fetch(url, options)).transfers!;
  function shell(snapshot: WorkspaceSnapshotDto) {
    return (
      <UiTextProvider language={language}>
        <WorkspaceShell key={snapshot.workspaceId} state={{ snapshot, status: "ready", selectionGeneration: 1 }}
          desktop={false} browserOnly={browserOnly} product="Kubesmith" transfers={transfers} retry={refresh} />
      </UiTextProvider>
    );
  }
  const { rerender, unmount } = render(shell(initial));
  return { refresh, fetch, transfers, publish: (data: WorkspaceSnapshotDto) => rerender(shell(data)), unmount };
}

function drop(...names: string[]) {
  const files = names.map((name) => new File(["fictional"], name));
  fireEvent.drop(window, { dataTransfer: { files } });
}

it("requires fresh consent, reports individual results in order and refreshes the publication", async () => {
  const { fetch, refresh, publish } = setup(publication());
  const search = screen.getByRole("searchbox");
  act(() => search.focus());
  drop(first);
  expect(button("Cancel")).toHaveFocus();
  expect(dialog().getByText(/Anyone with access/)).toBeVisible();
  fireEvent.keyDown(window, { key: "Escape" });
  await waitFor(() => expect(search).toHaveFocus());
  drop(first, second, "third.yaml", "fourth.yaml");
  expect(dialog().getByText(first)).toBeVisible();
  expect(dialog().getByText(second)).toBeVisible();
  expect(fetch).not.toHaveBeenCalled();
  fetch.mockResolvedValueOnce(Response.json({ workspaceId, sequence: "1" }))
    .mockResolvedValueOnce(Response.json({ kind: "invalid-input", message: "Invalid fixture" }, { status: 400 }))
    .mockRejectedValueOnce(new Error("fictional private detail"));
  fireEvent.click(button("Upload"));
  await waitFor(() => expect(refresh).toHaveBeenCalledOnce());
  expect(fetch).toHaveBeenCalledTimes(3);
  expect(screen.getByText(/Invalid fixture/)).toHaveTextContent(second);
  expect(screen.getByText(/Result unknown/)).toHaveTextContent("third.yaml");
  expect(screen.getByText(/Cancelled/)).toHaveTextContent("fourth.yaml");
  expect(screen.queryByText(/fictional private detail/)).toBeNull();
  publish(publication(first));
  expect(button(first)).toHaveAttribute("aria-pressed", "true");
  drop(first);
  expect(button("Cancel")).toHaveFocus();
  fireEvent.click(button("Cancel"));
  expect(fetch).toHaveBeenCalledTimes(3);
});

it("keeps the selected identity when another file disappears and invalidates a same-name replacement", () => {
  const { fetch, publish } = setup(publication(first, second));
  fireEvent.click(button(second));
  fireEvent.click(button(remove));
  expect(button("Cancel")).toHaveFocus();
  expect(dialog().getByRole("heading")).toHaveTextContent(second);
  publish(publication(second));
  expect(dialog().getByRole("heading")).toHaveTextContent(second);
  fireEvent.click(button("Cancel"));
  expect(button(second)).toHaveAttribute("aria-pressed", "true");
  fireEvent.click(button(remove));
  const next = publication(second);
  next.documents[0].id.sequence = "3";
  publish(next);
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(fetch).not.toHaveBeenCalled();
  publish(publication());
  expect(screen.getByRole("heading", { name: "No files in the workspace" })).toBeVisible();
});

it("submits a confirmed removal once and refreshes the snapshot on a lost reply", async () => {
  const { fetch, refresh } = setup();
  fetch.mockRejectedValue(new Error("fictional private detail"));
  fireEvent.click(button(remove));
  fireEvent.click(button("Remove for everyone"));
  await waitFor(() => expect(refresh).toHaveBeenCalledOnce());
  expect(fetch).toHaveBeenCalledOnce();
  expect(JSON.parse(fetch.mock.calls[0][1]?.body as string)).toEqual({
    documentId: { workspaceId, sequence: "1" }, revision: "9007199254740993", confirmForEveryone: true,
  });
  expect(screen.getByText(/Result unknown/)).toBeVisible();
  expect(screen.queryByText(/fictional private detail/)).toBeNull();
});

it("opens with the save shortcut and requests fresh error confirmation for each output mode", async () => {
  const { fetch } = setup();
  const review = { documentId: { workspaceId, sequence: "1" }, revision: "9007199254740993", mode: "redacted", errorCount: 3 };
  fetch.mockResolvedValueOnce(Response.json({ ...review, mode: "full", errorCount: 1 }))
    .mockResolvedValueOnce(Response.json(review))
    .mockResolvedValueOnce(Response.json({ kind: "invalid-input", message: "Masking refused" }, { status: 400 }));
  expect(fireEvent.keyDown(window, { key: "s", ctrlKey: true })).toBe(false);
  expect(dialog().getByRole("checkbox")).not.toBeChecked();
  fireEvent.click(confirm());
  await screen.findByRole("button", { name: "Download anyway (errors: 1)" });
  expect(button("Cancel")).toHaveFocus();
  fireEvent.click(dialog().getByRole("checkbox"));
  expect(dialog().getByText(/plain text/)).toBeVisible();
  expect(dialog().queryByRole("alert")).toBeNull();
  fireEvent.click(confirm());
  fireEvent.click(await screen.findByRole("button", { name: "Download anyway (errors: 3)" }));
  await screen.findByText(/Masking refused/);
  const bodies = fetch.mock.calls.map(([, options]) => JSON.parse(options?.body as string) as object);
  expect(bodies).toEqual([
    expect.objectContaining({ mode: "full", acknowledgement: null }),
    expect.objectContaining({ mode: "redacted", acknowledgement: null }),
    expect.objectContaining({ mode: "redacted", acknowledgement: review }),
  ]);
  fireEvent.click(button("Download"));
  expect(dialog().getByRole("checkbox")).not.toBeChecked();
});

it("aborts an in-flight download when a new workspace appears", () => {
  const { fetch, publish } = setup();
  fetch.mockReturnValue(new Promise<Response>(() => {}));
  fireEvent.click(button("Download"));
  fireEvent.click(confirm());
  publish({ ...publication(), workspaceId: "replacement" });
  expect(fetch.mock.calls[0][1]?.signal?.aborted).toBe(true);
  expect(screen.queryByRole("dialog")).toBeNull();
});

it("explains why syntax failures cannot download and still permits removal", () => {
  const data = publication(first);
  data.documents[0].syntaxError = { kind: "multiple-documents" };
  const { fetch } = setup(data);
  expect(button("Download")).toHaveAttribute("aria-disabled", "true");
  fireEvent.keyDown(window, { key: "s", ctrlKey: true });
  expect(screen.getByText(/invalid YAML/)).toBeVisible();
  fireEvent.click(button(remove));
  expect(button("Cancel")).toHaveFocus();
  expect(fetch).not.toHaveBeenCalled();
});

const storage: BrowserStorage = {
  workspaceId, writable: true, folders: [{ id: "1", label: ".kube" }, { id: "2", label: "west" }],
  files: [{ id: "42", folderId: "2", name: "test.yaml.bak", backup: true }], bindings: [],
};
const saveLater = "Save to server…";
const submit = "Save to server";
const available = { reviewId: "15", suggestion: null, errorCount: 0 };
const conflict = { ...available, reviewId: "14", suggestion: second };

it("keeps batch destinations local until consent and continues after one failed write", async () => {
  const { fetch, refresh } = setup(publication(), storage);
  await screen.findByText("Server files");
  drop(first, second);
  expect(dialog().getByRole("radio", { name: "Keep in memory" })).toBeChecked();
  expect(dialog().getByText(/any upload to disk/)).toBeVisible();
  fireEvent.click(dialog().getByRole("radio", { name: "Save a copy to a folder" }));
  const folder = dialog().getByRole("combobox");
  expect(folder).toHaveValue("1");
  fireEvent.change(folder, { target: { value: "2" } });
  fireEvent.change(dialog().getAllByRole("textbox")[0], { target: { value: "renamed.yaml" } });
  expect(fetch).not.toHaveBeenCalled();
  const data = publication(first, second);
  for (const [index, document] of data.documents.entries()) {
    fetch.mockResolvedValueOnce(Response.json(document.id))
      .mockResolvedValueOnce(Response.json(data))
      .mockResolvedValueOnce(Response.json({ ...available, reviewId: String(index) }))
      .mockResolvedValueOnce(index === 0
        ? Response.json({ kind: "io", message: "Disk full" }, { status: 400 })
        : Response.json(document.id));
  }
  fireEvent.click(button("Upload and save"));
  await waitFor(() => expect(refresh).toHaveBeenCalledOnce());
  expect(screen.getByText(/Uploaded but not saved/)).toHaveTextContent("Disk full");
  expect(screen.getByText(/Saved in west/)).toHaveTextContent(second);
  expect(fetch.mock.calls.map(([url]) => url)).toEqual(
    [1, 2].flatMap(() => ["upload", "snapshot", "storage/review", "storage/save"].map((path) => "/api/workspace/" + path)));
  expect(JSON.parse(fetch.mock.calls[2][1]?.body as string)).toMatchObject({ name: "renamed.yaml", folderId: "2" });
  expect(JSON.parse(fetch.mock.calls[6][1]?.body as string)).toMatchObject({ name: second, folderId: "2" });
});

it("discards a late review after an edit and checks the suggested name before saving", async () => {
  const { fetch, refresh } = setup(publication(first), storage);
  await screen.findByText("Server files");
  fireEvent.click(button(saveLater));
  let reply!: (response: Response) => void;
  fetch.mockReturnValueOnce(new Promise((resolve) => { reply = resolve; }))
    .mockResolvedValueOnce(Response.json(conflict))
    .mockResolvedValueOnce(Response.json(available))
    .mockResolvedValueOnce(Response.json({ workspaceId, sequence: "1" }));
  fireEvent.click(button(submit));
  fireEvent.change(dialog().getByRole("combobox"), { target: { value: "2" } });
  await act(() => Promise.resolve(reply(Response.json(available))));
  expect(fetch).toHaveBeenCalledOnce();
  fireEvent.click(button(submit));
  fireEvent.click(await screen.findByRole("button", { name: "Use " + second }));
  await waitFor(() => expect(refresh).toHaveBeenCalledOnce());
  expect(JSON.parse(fetch.mock.calls[2][1]?.body as string)).toMatchObject({ folderId: "2", name: second });
  expect(JSON.parse(fetch.mock.calls[3][1]?.body as string)).toMatchObject({
    reviewId: "15", acknowledgedErrors: null, replace: false,
  });
});

it("requires distinct validation and replacement decisions, then reconciles a lost reply once", async () => {
  const { fetch, refresh } = setup(publication(first), storage);
  await screen.findByText("Server files");
  fireEvent.click(button(saveLater));
  fetch.mockResolvedValueOnce(Response.json({ ...conflict, errorCount: 3 })).mockRejectedValueOnce(new Error("private"));
  fireEvent.click(button(submit));
  fireEvent.click(await screen.findByRole("button", { name: "Save anyway (errors: 3)" }));
  expect(button("Cancel")).toHaveFocus();
  expect(fetch).toHaveBeenCalledOnce();
  fireEvent.click(button("Back up and replace"));
  await waitFor(() => expect(refresh).toHaveBeenCalledOnce());
  expect(fetch).toHaveBeenCalledTimes(2);
  expect(JSON.parse(fetch.mock.calls[1][1]?.body as string)).toMatchObject({
    reviewId: "14", replace: true, acknowledgedErrors: 3, revision: "9007199254740993",
  });
  expect(screen.getByText(/Result unknown/)).toBeVisible();
});

it("allows read-only backup opening with shared consent and no host paths", async () => {
  const { fetch, publish } = setup(publication(first), { ...storage, writable: false });
  fireEvent.click(await screen.findByRole("button", { name: "Backups: 1" }));
  expect(screen.queryByRole("button", { name: saveLater })).toBeNull();
  fireEvent.click(button("test.yaml.bak"));
  expect(button("Cancel")).toHaveFocus();
  expect(fetch).not.toHaveBeenCalled();
  const next = publication(first, "test.yaml.bak");
  fetch.mockResolvedValueOnce(Response.json(next.documents[1].id));
  fireEvent.click(button("Open from server"));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(JSON.parse(fetch.mock.calls[0][1]?.body as string)).toEqual({ workspaceId, fileId: "42", acknowledgeShared: true });
  publish(next);
  expect(screen.getByRole("button", { name: "test.yaml.bak", pressed: true })).toBeVisible();
});

it("retains the saved state if a folder disappears and leaves other folders usable", async () => {
  const data = publication(first, second);
  data.documents[0].needsDestination = false;
  setup(data, { ...storage, bindings: [{ documentId: data.documents[0].id, folderId: "gone", name: "saved.yaml" }] });
  await screen.findByText("Saved in … · saved.yaml");
  expect(screen.queryByRole("button", { name: saveLater })).toBeNull();
  fireEvent.click(button(remove));
  expect(dialog().getByText(/backups remain available/)).toBeVisible();
  fireEvent.click(button("Cancel"));
  fireEvent.click(button(second));
  expect(button(saveLater)).toBeEnabled();
});

it("cancels a batch after admission without saving or sending the remaining file", async () => {
  const { fetch, refresh } = setup(publication(), storage);
  await screen.findByText("Server files");
  drop(first, second);
  fireEvent.click(dialog().getByRole("radio", { name: "Save a copy to a folder" }));
  const data = publication(first);
  fetch.mockResolvedValueOnce(Response.json(data.documents[0].id)).mockResolvedValueOnce(Response.json(data))
    .mockResolvedValueOnce(Response.json(conflict));
  fireEvent.click(button("Upload and save"));
  await screen.findByRole("button", { name: "Back up and replace" });
  fireEvent.keyDown(window, { key: "Escape" });
  expect(screen.getByText(/Uploaded but not saved/)).toHaveTextContent(first);
  expect(screen.getByText(/Cancelled/)).toHaveTextContent(second);
  expect(fetch).toHaveBeenCalledTimes(3);
  expect(refresh).toHaveBeenCalledOnce();
});

it("discards a pending save review after another client replaces the selected row", async () => {
  const { fetch, publish } = setup(publication(first), storage);
  await screen.findByText("Server files");
  fireEvent.click(button(saveLater));
  let reply!: (response: Response) => void;
  fetch.mockReturnValueOnce(new Promise((resolve) => { reply = resolve; }));
  fireEvent.click(button(submit));
  publish(publication(second));
  await act(() => Promise.resolve(reply(Response.json(available))));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(fetch.mock.calls[0][1]?.signal?.aborted).toBe(true);
  expect(fetch).toHaveBeenCalledOnce();
});

it("does not switch to the next root if the selected folder disappears during review", async () => {
  const catalog = structuredClone(storage);
  const { fetch, publish } = setup(publication(first), catalog);
  await screen.findByText("Server files");
  fireEvent.click(button(saveLater));
  let reply!: (response: Response) => void;
  fetch.mockReturnValueOnce(new Promise((resolve) => { reply = resolve; }));
  fireEvent.click(button(submit));
  catalog.folders.shift();
  publish({ ...publication(first), cursor: "42" });
  await waitFor(() => expect(dialog().getByRole("combobox")).toHaveValue(""));
  expect(button(submit)).toBeDisabled();
  await act(() => Promise.resolve(reply(Response.json(available))));
  expect(fetch).toHaveBeenCalledOnce();
  fireEvent.change(dialog().getByRole("combobox"), { target: { value: "2" } });
  expect(button(submit)).toBeEnabled();
});

it("reports uncertainty even when a poll publishes the successful save first", async () => {
  const { fetch, refresh, publish } = setup(publication(first), storage);
  await screen.findByText("Server files");
  fireEvent.click(button(saveLater));
  let lost!: () => void;
  fetch.mockResolvedValueOnce(Response.json(available)).mockReturnValueOnce(new Promise((_, reject) => {
    lost = () => reject(new Error("lost"));
  }));
  fireEvent.click(button(submit));
  await waitFor(() => expect(fetch).toHaveBeenCalledTimes(2));
  const next = publication(first);
  next.documents[0].revision = "9007199254740994";
  next.documents[0].needsDestination = false;
  publish(next);
  await act(() => Promise.resolve(lost()));
  expect(screen.getByText(/Result unknown/)).toBeVisible();
  expect(fetch).toHaveBeenCalledTimes(2);
  expect(refresh).toHaveBeenCalledOnce();
});

it.each(["en", "ru", "es", "de", "zh"])("offers the same download options without shared access in %s", (language) => {
  const { transfers, publish } = setup(publication(first), storage, true, language);
  const download = vi.spyOn(transfers, "download");
  const texts = createUiTexts(language);
  expect(screen.queryByText(texts.label("web-shared"))).toBeNull();
  expect(screen.queryByText(texts.label("web-server-save"))).toBeNull();
  expect(button(first)).toHaveAccessibleDescription(new RegExp(texts.label("browser-opened")));
  fireEvent.click(button(texts.label("web-download")));
  expect(screen.getByRole("dialog")).toHaveAccessibleDescription(texts.label("browser-download-warning"));
  expect(dialog().getByRole("textbox")).toHaveValue(first);
  expect(dialog().getByRole("checkbox", { name: texts.label("web-mask") })).not.toBeChecked();
  const next = publication(first);
  next.documents[0].revision = "9007199254740994";
  publish(next);
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(download).not.toHaveBeenCalled();
});

it("keeps local file admission independent and offers a local removal only", async () => {
  const { fetch, refresh, publish, transfers } = setup(publication(), storage, true);
  const api = vi.spyOn(transfers, "remove").mockResolvedValue({ workspaceId, sequence: "2" });
  fetch.mockRejectedValueOnce(new Error("fictional private detail"))
    .mockResolvedValueOnce(Response.json({ workspaceId, sequence: "2" }));
  drop(first, second);
  expect(dialog().queryByText(/shared|server/i)).toBeNull();
  fireEvent.click(button("Open"));
  await waitFor(() => expect(refresh).toHaveBeenCalledOnce());
  expect(fetch).toHaveBeenCalledTimes(2);
  expect(screen.queryByText(/fictional private detail|Result unknown/)).toBeNull();
  publish(publication(second));
  fireEvent.click(button("Remove from workspace"));
  expect(dialog().getByRole("heading")).toHaveTextContent(second);
  expect(dialog().queryByText(/everyone|server memory/)).toBeNull();
  fireEvent.click(button("Remove"));
  await waitFor(() => expect(api).toHaveBeenCalledOnce());
});

it("submits a masked copy and keeps its error confirmation bound to that copy", async () => {
  const { transfers } = setup(publication(first), storage, true);
  const review = { documentId: { workspaceId, sequence: "1" }, revision: "9007199254740993", mode: "redacted" as const, errorCount: 1 };
  const submit = vi.spyOn(transfers, "download").mockResolvedValueOnce(review).mockResolvedValueOnce(null);
  fireEvent.click(button("Download"));
  fireEvent.change(dialog().getByRole("textbox"), { target: { value: "private-copy.yaml" } });
  fireEvent.click(dialog().getByRole("checkbox"));
  fireEvent.click(confirm());
  fireEvent.click(await screen.findByRole("button", { name: "Download anyway (errors: 1)" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(submit.mock.calls.map(([args]) => args)).toEqual([
    expect.objectContaining({ mode: "redacted", filename: "private-copy.yaml", acknowledgement: null }),
    expect.objectContaining({ mode: "redacted", filename: "private-copy.yaml", acknowledgement: review }),
  ]);
});
