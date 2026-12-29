import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ClusterDetailDto } from "@bindings/ClusterDetailDto";
import { UiTextProvider } from "@/i18n/UiTextProvider";
import { detail } from "@/test/cluster-fixtures";
import { diskFile, entry, records, revise, snapshot } from "@/test/workspace-fixtures";
import { createHttpTransport } from "@/transport/http";
import type { ClusterEditor, DesktopDraft } from "@/transport/transport";
import { WorkspaceShell } from "../WorkspaceShell";
import { createClusterClient } from "./cluster-client";

const file = diskFile("1", "config", { dirty: true });
const second = diskFile("2", "other");
const original = entry(file.document, "cluster", 0, "server-1").id;
const updated = revise(file.document, "9007199254740994");
const fresh = entry(updated, "cluster", 0, "renamed").id;
const subject = { id: file.document.id, revision: file.document.revision };
const button = (name: string | RegExp) => screen.getByRole("button", { name });
const open = async () => {
  fireEvent.click(button(/server-1/));
  return screen.findByLabelText("Cluster name");
};
function change(name: string, value: string) {
  fireEvent.change(screen.getByLabelText(name), { target: { value } });
}

function setup(values: Partial<ClusterDetailDto> = {}, desktop?: DesktopDraft) {
  const commands = {
    detail: vi.fn<ClusterEditor["detail"]>().mockImplementation(({ entry }) =>
      Promise.resolve({ ...detail(entry, entry.revision === fresh.revision ? "renamed" : "dev"), ...values })),
    apply: vi.fn<ClusterEditor["apply"]>().mockResolvedValue({ kind: "applied", changed: true, entry: fresh }),
    undo: vi.fn<ClusterEditor["undo"]>().mockResolvedValue({ subject: { ...subject, revision: fresh.revision },
      changed: true, canUndo: false, canRedo: true }),
    redo: vi.fn<ClusterEditor["redo"]>(),
    pickCa: vi.fn<ClusterEditor["pickCa"]>().mockResolvedValue(null),
    guardUnload: desktop ? undefined : createHttpTransport().clusters?.guardUnload,
    desktop,
  };
  const retry = vi.fn();
  const client = createClusterClient(commands, retry);
  function shell(publication = snapshot(records(file, second))) {
    if (!desktop) publication = { ...publication, mode: "browser", documents: publication.documents.map((item) =>
      ({ ...item, origin: { kind: "uploaded" } })) };
    return <UiTextProvider language="en">
      <WorkspaceShell key={publication.workspaceId} clusters={client} desktop={!!desktop} product="Kubesmith"
        retry={retry} state={{ snapshot: publication, status: "ready", selectionGeneration: 1 }} />
    </UiTextProvider>;
  }
  const view = render(shell());
  return { ...commands, retry, client, publish: (publication = snapshot(records({ ...file, document: updated }))) =>
    view.rerender(shell(publication)) };
}

it("keeps draft values private until Apply and selects only a published result", async () => {
  const api = setup({ ambiguous: true });
  expect(screen.getByText("Shared edits and history")).toBeVisible();
  const input = await open();
  for (const text of ["dev-oidc", "Ambiguous references", "custom", "project"]) {
    expect(screen.getByText(text)).toBeVisible();
  }
  fireEvent.focus(input);
  expect(await screen.findByRole("tooltip")).toHaveTextContent("Unique name");
  change("Cluster name", "renamed");
  expect(api.apply).not.toHaveBeenCalled();
  expect(window.dispatchEvent(new Event("beforeunload", { cancelable: true }))).toBe(false);
  fireEvent.click(button("Apply"));
  await waitFor(() => expect(api.retry).toHaveBeenCalledTimes(1));
  expect(api.apply.mock.calls[0][0]).toMatchObject({
    subject, target: { kind: "existing", entry: original }, confirmation: null,
    draft: { name: { kind: "set", value: "renamed" }, disableCompression: { kind: "keep" } },
  });
  expect(button("Apply")).toBeDisabled();
  fireEvent.click(screen.getByRole("tab", { name: "Users" }));
  expect(screen.getByRole("tab", { name: "Servers" })).toHaveAttribute("aria-selected", "true");
  api.publish();
  expect(await screen.findByDisplayValue("renamed")).toBeVisible();
  expect(api.detail.mock.calls[1][0].entry).toEqual(fresh);
  expect(window.dispatchEvent(new Event("beforeunload", { cancelable: true }))).toBe(true);
});

it("adds a server, keeps absent flags distinct from false and focuses refused fields", async () => {
  const api = setup();
  api.apply.mockResolvedValueOnce({ kind: "refused", field: "server", reason: "invalid", message: "Invalid URL" });
  fireEvent.click(button("Add server"));
  expect(screen.getByLabelText("Cluster name")).toHaveFocus();
  change("Cluster name", "new");
  change("Server", "localhost");
  fireEvent.click(screen.getAllByRole("button", { name: "Off" })[1]);
  fireEvent.click(button("Apply"));
  expect(await screen.findByText("Invalid URL")).toBeVisible();
  expect(screen.getByLabelText("Server")).toHaveFocus();
  expect(api.apply.mock.calls[0][0]).toMatchObject({ target: { kind: "new" }, draft: {
    disableCompression: { kind: "set", value: false }, insecureSkipTlsVerify: { kind: "keep" },
  } });
  fireEvent.click(button("Cancel"));
  expect(screen.queryByLabelText("Cluster name")).toBeNull();
  expect(api.apply).toHaveBeenCalledTimes(1);
});

it("keeps protected URLs opaque and invalidates a review on the next change", async () => {
  const api = setup({ server: { kind: "protected" }, serverQueryOrFragment: true });
  api.apply.mockResolvedValueOnce({ kind: "review", confirmation: { ticket: "ticket", effects: ["server"] } });
  await open();
  expect(screen.getByText(/Query or fragment/)).toBeVisible();
  fireEvent.click(button("Replace"));
  change("Server", "https://example.invalid/?fixture");
  expect(screen.getByLabelText("Server")).toHaveAttribute("type", "password");
  fireEvent.click(button("Apply"));
  const dialog = await screen.findByRole("dialog");
  expect(dialog).toHaveTextContent("Replace hidden value");
  expect(within(dialog).getByRole("button", { name: "Cancel" })).toHaveFocus();
  fireEvent.keyDown(dialog, { key: "Escape" });
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  fireEvent.click(button("Keep"));
  change("TLS server name", "new.example");
  fireEvent.click(button("Apply"));
  await waitFor(() => expect(api.apply).toHaveBeenCalledTimes(2));
  expect(api.apply.mock.calls[1][0]).toMatchObject({ confirmation: null, draft: { server: { kind: "keep" } } });
});

it.each(["Remove CA", "Enable TLS verification"])("reviews the imported conflict before %s", async (repair) => {
  const api = setup({ insecureSkipTlsVerify: { kind: "present", value: true },
    certificateAuthority: { kind: "present", value: "ca.pem" } });
  await open();
  const toggle = screen.getByRole("switch", { name: "Skip TLS verification" });
  const action = button(repair);
  action.focus();
  fireEvent.click(action);
  expect(toggle).toBeChecked();
  expect(screen.getByLabelText("CA file")).toHaveValue("ca.pem");
  fireEvent.keyDown(screen.getByRole("dialog"), { key: "Escape" });
  await waitFor(() => expect(action).toHaveFocus());
  fireEvent.click(action);
  fireEvent.click(button("Confirm"));
  expect(api.apply).not.toHaveBeenCalled();
  if (repair === "Remove CA") {
    expect(toggle).toBeChecked();
    expect(screen.getByText("TLS verification skipped")).toBeVisible();
    expect(screen.getByLabelText("CA file")).toHaveValue("");
  } else {
    expect(toggle).not.toBeChecked();
    expect(screen.getByLabelText("CA file")).toHaveValue("ca.pem");
  }
});

it("stages an explicit PEM import and hides its bytes until the applied summary", async () => {
  const api = setup();
  await open();
  fireEvent.click(button("Import PEM"));
  await waitFor(() => expect(button("Import PEM")).toBeEnabled());
  expect(button("Apply")).toBeDisabled();
  api.pickCa.mockResolvedValueOnce("fictional-pem");
  fireEvent.click(button("Import PEM"));
  expect(await screen.findByText(/Apply sends the certificates/)).toBeVisible();
  expect(document.body.innerHTML).not.toContain("fictional-pem");
  expect(api.apply).not.toHaveBeenCalled();
  api.detail.mockResolvedValueOnce({ ...detail(fresh), certificateAuthorityData: {
    kind: "present", value: { count: 2, commonName: "dev-ca", notBefore: "0", notAfter: "86400", expired: true },
  } });
  fireEvent.click(button("Apply"));
  await waitFor(() => expect(api.retry).toHaveBeenCalled());
  api.publish();
  expect(await screen.findByText("dev-ca")).toBeVisible();
  expect(screen.getByText("Expired certificate")).toBeVisible();
  expect(api.apply.mock.calls[0][0].draft.certificateAuthorityData).toEqual({
    kind: "set", value: { kind: "pem", value: "fictional-pem" },
  });
});

it("guards file and tab navigation, retains stale edits and clears them after removal", async () => {
  const api = setup();
  await open();
  change("Cluster name", "private");
  fireEvent.click(button("other"));
  expect(button("Stay")).toHaveFocus();
  fireEvent.click(button("Stay"));
  fireEvent.click(screen.getByRole("tab", { name: "Users" }));
  expect(button("Stay")).toHaveFocus();
  fireEvent.click(button("Stay"));
  api.publish(snapshot(records(file, second), { cursor: "8" }));
  expect(screen.getByDisplayValue("private")).toBeEnabled();
  api.publish();
  expect(screen.getByDisplayValue("private")).toBeDisabled();
  expect(button("Apply")).toBeDisabled();
  fireEvent.click(button("Reload settings"));
  expect(button("Stay")).toHaveFocus();
  api.publish(snapshot(records(second)));
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.getByText("Draft cleared")).toBeVisible();
  expect(screen.queryByDisplayValue("private")).toBeNull();
  expect(api.apply).not.toHaveBeenCalled();
});

it("refreshes after lost Undo without replay and preserves text editing shortcuts", async () => {
  const api = setup();
  api.undo.mockRejectedValueOnce(new Error("fictional secret"));
  const input = await open();
  fireEvent.keyDown(input, { key: "z", ctrlKey: true });
  expect(api.undo).not.toHaveBeenCalled();
  fireEvent.keyDown(button("Undo"), { key: "z", ctrlKey: true });
  expect(await screen.findByText("Action outcome unknown")).toBeVisible();
  expect(api.retry).toHaveBeenCalledTimes(1);
  api.publish();
  expect(await screen.findByDisplayValue("renamed")).toBeVisible();
  expect(document.body.innerHTML).not.toContain("fictional secret");
  expect(api.undo).toHaveBeenCalledExactlyOnceWith({ subject });
});

it("ignores a late result after selecting a new target", async () => {
  const api = setup();
  let resolve!: (value: ClusterDetailDto) => void;
  api.detail.mockImplementationOnce(() => new Promise((done) => { resolve = done; }));
  fireEvent.click(button(/server-1/));
  fireEvent.click(button("Add server"));
  await act(async () => { resolve(detail(original)); await Promise.resolve(); });
  expect(screen.getByLabelText("Cluster name")).toHaveValue("");
  expect(screen.getByLabelText("Cluster name")).toHaveFocus();
});

it("answers a native quit before delegating file review", async () => {
  const desktop = { draft: vi.fn().mockResolvedValueOnce(true).mockResolvedValue(false), close: vi.fn().mockResolvedValue(null) };
  setup({}, desktop);
  await open();
  change("Cluster name", "private");
  await screen.findByRole("dialog");
  fireEvent.click(button("Discard draft"));
  expect(desktop.draft).toHaveBeenCalledWith(true);
  await waitFor(() => expect(desktop.close).toHaveBeenCalledExactlyOnceWith(true));
  expect(screen.queryByDisplayValue("private")).toBeNull();
});

it("waits for the native draft release before continuing to a file action", async () => {
  let release!: (pending: boolean) => void;
  const desktop = {
    draft: vi.fn((active: boolean) => active ? Promise.resolve(false) : new Promise<boolean>((done) => { release = done; })),
    close: vi.fn(),
  };
  const api = setup({}, desktop);
  await open();
  change("Cluster name", "private");
  const save = vi.fn();
  act(() => api.client.file(save));
  fireEvent.click(button("Discard draft"));
  await waitFor(() => expect(desktop.draft).toHaveBeenLastCalledWith(false));
  expect(save).not.toHaveBeenCalled();
  await act(async () => { release(false); await Promise.resolve(); });
  expect(save).toHaveBeenCalledTimes(1);
});

it("keeps a native draft after choosing Stay and processes a pending quit after Apply", async () => {
  const desktop = {
    draft: vi.fn((active: boolean) => Promise.resolve(!active)).mockResolvedValueOnce(true),
    close: vi.fn().mockResolvedValue(null),
  };
  const api = setup({}, desktop);
  await open();
  change("Cluster name", "renamed");
  await screen.findByRole("dialog");
  fireEvent.click(button("Stay"));
  await waitFor(() => expect(desktop.close).toHaveBeenCalledWith(false));
  expect(screen.getByDisplayValue("renamed")).toBeVisible();
  fireEvent.click(button("Apply"));
  await waitFor(() => expect(api.retry).toHaveBeenCalled());
  expect(desktop.close).toHaveBeenCalledTimes(1);
  api.publish();
  await waitFor(() => expect(desktop.close).toHaveBeenLastCalledWith(true));
});

it("clears the draft and outstanding confirmation on workspace replacement", async () => {
  const api = setup({ certificateAuthority: { kind: "present", value: "ca.pem" } });
  await open();
  change("Cluster name", "unpublished");
  fireEvent.click(screen.getByRole("switch", { name: "Skip TLS verification" }));
  expect(screen.getByRole("dialog")).toHaveTextContent("Remove CA path");
  const workspaceId = "new-workspace";
  api.publish(snapshot(records(diskFile("1", "config", { workspaceId })), { workspaceId }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(screen.getByText("Draft cleared")).toBeVisible();
  expect(screen.queryByDisplayValue("unpublished")).toBeNull();
  expect(api.apply).not.toHaveBeenCalled();
});

it("reviews an authority change locally and submits the host ticket only with that draft", async () => {
  const api = setup({ insecureSkipTlsVerify: { kind: "present", value: true } });
  const confirmation = { ticket: "review", effects: ["insecure-skip-tls-verify" as const] };
  api.apply.mockResolvedValueOnce({ kind: "review", confirmation });
  await open();
  change("CA file", "fictional.crt");
  expect(screen.getByRole("dialog")).toHaveTextContent("Enable TLS verification");
  expect(screen.getByLabelText("CA file")).toHaveValue("");
  fireEvent.click(button("Confirm"));
  expect(screen.getByLabelText("CA file")).toHaveValue("fictional.crt");
  expect(screen.getByRole("switch", { name: "Skip TLS verification" })).not.toBeChecked();
  fireEvent.click(button("Apply"));
  await screen.findByRole("dialog");
  fireEvent.click(button("Confirm"));
  await waitFor(() => expect(api.retry).toHaveBeenCalled());
  expect(api.apply.mock.calls[0][0].confirmation).toBeNull();
  expect(api.apply.mock.calls[1][0]).toEqual({ ...api.apply.mock.calls[0][0], confirmation });
});

it("keeps an existing certificate after picker rejection", async () => {
  const api = setup({ certificateAuthorityData: {
    kind: "present", value: { count: 1, commonName: "dev-ca", notBefore: "0", notAfter: "86400", expired: false },
  } });
  api.pickCa.mockRejectedValueOnce(new Error("fictional payload"));
  await open();
  fireEvent.click(button("Import PEM"));
  expect(await screen.findByText(/Cannot import certificates/)).toBeVisible();
  expect(screen.getByText("dev-ca")).toBeVisible();
  expect(button("Apply")).toBeDisabled();
  expect(document.body.innerHTML).not.toContain("fictional payload");
});

it("hides background hover help on native quit while keeping dialog help available", async () => {
  let requestExit!: (pending: boolean) => void;
  const draft = vi.fn<DesktopDraft["draft"]>().mockImplementationOnce(() => new Promise((done) => {
    requestExit = done;
  })).mockResolvedValue(false);
  setup({}, { draft, close: vi.fn().mockResolvedValue(null) });
  await open();
  change("Cluster name", "private");
  const proxy = screen.getByLabelText("Proxy URL");
  fireEvent.pointerMove(proxy, { pointerType: "mouse" });
  expect(await screen.findByRole("tooltip")).toHaveTextContent("Proxy for all requests");
  await act(async () => { requestExit(true); await Promise.resolve(); });
  expect(button("Stay")).toHaveFocus();
  expect(screen.queryByText(/Proxy for all requests/)).toBeNull();
  fireEvent.focus(button("Discard draft"));
  expect(await screen.findByRole("tooltip")).toHaveTextContent("Drop only the unapplied edits");
});
