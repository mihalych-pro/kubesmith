import type { UserDetailDto } from "@bindings/UserDetailDto";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { UiTextProvider } from "@/i18n/UiTextProvider";
import { diskFile, entry, records, revise, snapshot } from "@/test/workspace-fixtures";
import { createHttpTransport } from "@/transport/http";
import { ClusterInterrupted, type DesktopDraft, type UserEditor } from "@/transport/transport";
import { WorkspaceShell } from "../WorkspaceShell";
import { createClusterClient } from "../clusters/cluster-client";
import { mask } from "./draft";

const file = diskFile("1", "config", { dirty: true });
const second = diskFile("2", "other");
const original = entry(file.document, "user", 0, "user-1").id;
const updated = revise(file.document, "9007199254740994");
const fresh = entry(updated, "user", 0, "renamed").id;
const absent = { kind: "absent" } as const;
const hidden = { kind: "protected" } as const;
const shown = (value: string) => ({ kind: "present", value } as const);
const button = (name: string | RegExp) => screen.getByRole("button", { name });
const input = (name: string) => screen.getByLabelText<HTMLInputElement>(name, { exact: true });
const fill = (name: string, value: string) => fireEvent.change(input(name), { target: { value } });
const open = async () => {
  fireEvent.click(button(/^user-1/));
  await screen.findByLabelText("User name");
};

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => { resolve = done; });
  return { promise, resolve };
}

function setup(values: Partial<UserDetailDto> = {}, desktop?: DesktopDraft) {
  const api = {
    detail: vi.fn<UserEditor["detail"]>().mockImplementation(({ entry }) => Promise.resolve({
      entry, text: [{ field: "name", value: shown(entry.revision === fresh.revision ? "renamed" : "user-1") },
        { field: "token", value: hidden }], provideClusterInfo: absent, tokenJwt: false, hasExec: false, hasProvider: false,
      arguments: absent, environment: absent, groups: absent, providerConfig: absent, userExtra: absent, contexts: ["dev"],
      diagnostics: [], extensions: ["project"], ambiguous: false, extraKeys: ["extra"], modesNeedReview: false,
      environmentPatternsInvalid: false, maskedExecYaml: null, ...values,
    })),
    inspect: vi.fn<UserEditor["inspect"]>(), reveal: vi.fn<UserEditor["reveal"]>(), pick: vi.fn<UserEditor["pick"]>(),
    copy: vi.fn<UserEditor["copy"]>(), presets: vi.fn<UserEditor["presets"]>().mockResolvedValue([]),
    preset: vi.fn<UserEditor["preset"]>(),
    apply: vi.fn<UserEditor["apply"]>().mockResolvedValue({ kind: "applied", changed: true, entry: fresh }),
  };
  const retry = vi.fn();
  const commands = createHttpTransport().clusters!;
  const client = createClusterClient({ ...commands, desktop }, retry, api);
  function shell(publication = snapshot(records(file, second))) {
    if (!desktop) publication = { ...publication, mode: "browser", documents: publication.documents.map((item) =>
      ({ ...item, origin: { kind: "uploaded" } })) };
    return <UiTextProvider language="en">
      <WorkspaceShell key={publication.workspaceId} clusters={client} desktop={!!desktop} product="Kubesmith"
        retry={retry} state={{ snapshot: publication, status: "ready", selectionGeneration: 1 }} />
    </UiTextProvider>;
  }
  const view = render(shell());
  fireEvent.click(screen.getByRole("tab", { name: "Users" }));
  return { ...api, retry, client, publish: (publication = snapshot(records({ ...file, document: updated }))) =>
    view.rerender(shell(publication)) };
}

it("keeps credential changes private through navigation, rejection and confirmation", async () => {
  const api = setup({ ambiguous: true });
  await open();
  expect(screen.getByText("Shared edits and history")).toBeVisible();
  expect(screen.getByText("Ambiguous references")).toBeVisible();
  expect(screen.getByText("dev")).toBeVisible();
  expect(screen.queryByText("Decode JWT")).toBeNull();
  fill("User name", "renamed");
  fill("Bearer token", "fictional-token");
  fill("Token file", "/literal path");
  expect(input("Bearer token")).toHaveAttribute("type", "password");
  expect(screen.getByText(mask)).toBeVisible();
  expect(window.dispatchEvent(new Event("beforeunload", { cancelable: true }))).toBe(false);
  fireEvent.click(screen.getByRole("tab", { name: "Servers" }));
  fireEvent.click(button("Stay"));
  expect(input("User name")).toHaveValue("renamed");
  expect(api.apply).not.toHaveBeenCalled();
  api.apply.mockResolvedValueOnce({ kind: "refused", field: "name", reason: "duplicate", message: "Duplicate" });
  fireEvent.click(button("Apply"));
  await waitFor(() => expect(input("User name")).toHaveFocus());
  const confirmation = { ticket: "review", effects: [{ field: "token" as const, row: null }] };
  api.apply.mockResolvedValueOnce({ kind: "review", confirmation });
  fireEvent.click(button("Apply"));
  await screen.findByRole("dialog");
  fireEvent.click(button("Confirm"));
  await waitFor(() => expect(api.retry).toHaveBeenCalledOnce());
  expect(api.apply.mock.calls[2][0]).toMatchObject({
    target: { kind: "existing", entry: original }, confirmation, draft: { text: [
      { field: "name", change: { kind: "set", value: "renamed" } },
      { field: "token", change: { kind: "set", value: "fictional-token" } },
      { field: "token-file", change: { kind: "set", value: "/literal path" } },
    ] },
  });
  expect(button("Apply")).toBeDisabled();
  api.publish();
  expect(await screen.findByDisplayValue("renamed")).toBeVisible();
  expect(api.detail.mock.calls.at(-1)?.[0].entry).toEqual(fresh);
});

it("recovers from a lost reply using only a new publication", async () => {
  const api = setup();
  await open();
  fill("User name", "renamed");
  api.apply.mockRejectedValueOnce(new ClusterInterrupted());
  fireEvent.click(button("Apply"));
  await screen.findByText("Action outcome unknown");
  expect(api.retry).toHaveBeenCalledOnce();
  expect(button("Add user")).toBeDisabled();
  api.publish();
  expect(await screen.findByDisplayValue("renamed")).toBeVisible();
  expect(api.apply).toHaveBeenCalledOnce();
});

it("ignores an old detail and reveal after changing scope or revision", async () => {
  const api = setup();
  const pending = deferred<UserDetailDto>();
  api.detail.mockReturnValueOnce(pending.promise);
  fireEvent.click(button(/^user-1/));
  fireEvent.click(button("Add user"));
  await act(async () => pending.resolve(await api.detail({ subject: file.document, entry: original })));
  expect(input("User name")).toHaveValue("");
  fireEvent.click(button("Cancel"));
  await open();
  const secret = deferred<{ value: string }>();
  api.reveal.mockReturnValueOnce(secret.promise);
  fireEvent.click(button("Show value Bearer token"));
  fill("User name", "private");
  api.publish();
  await act(async () => { secret.resolve({ value: "private-token" }); await secret.promise; });
  expect(await screen.findByText("Outdated draft")).toBeVisible();
  expect(screen.queryByDisplayValue("private-token")).toBeNull();
  expect(input("User name")).toHaveValue("private");
  expect(button("Apply")).toBeDisabled();
  fireEvent.click(button("Reload settings"));
  fireEvent.click(button("Discard draft"));
  expect(await screen.findByDisplayValue("renamed")).toBeVisible();
});

it("keeps literal row identity, masked values and mode changes separate", async () => {
  const api = setup({
    hasExec: true, modesNeedReview: true, environmentPatternsInvalid: true,
    arguments: { kind: "present", value: [
      { mode: "secret", prefix: shown("--client-secret="), value: hidden },
      { mode: "automatic", prefix: absent, value: shown("literal") },
    ] },
    environment: { kind: "present", value: [{ mode: "text", name: shown("AWS_REGION"), value: shown("only-in-input") }] },
  });
  await open();
  fireEvent.click(button("Exec plugin"));
  expect(input("Arguments 1")).toHaveValue("");
  expect(screen.getByText("--client-secret=" + mask)).toBeVisible();
  expect(screen.getByLabelText("Masked preview")).toHaveTextContent("--client-secret=" + mask);
  expect(input("Variable value 1")).toHaveValue("only-in-input");
  expect(screen.getByLabelText("Masked preview")).not.toHaveTextContent("only-in-input");
  fireEvent.click(button("Review value types"));
  fireEvent.click(button("Add argument"));
  const args = within(screen.getByRole("group", { name: "Arguments" }));
  fireEvent.click(args.getAllByRole("button", { name: "Secret" })[2]);
  fill("Arguments 3", "literal  * $HOME");
  fireEvent.keyDown(input("Arguments 3"), { key: "ArrowUp", altKey: true });
  expect(input("Arguments 2")).toHaveFocus();
  expect(input("Arguments 2")).toHaveAttribute("type", "password");
  fireEvent.click(button("Add variable"));
  fill("Variable name 2", "FOO");
  fill("Variable value 2", "unknown-policy");
  expect(input("Variable value 2")).toHaveAttribute("type", "password");
  expect(screen.getByLabelText("Masked preview")).not.toHaveTextContent(/HOME|only-in-input|unknown-policy/);
  fireEvent.click(button("Apply"));
  await waitFor(() => expect(api.apply).toHaveBeenCalledOnce());
  expect(api.apply.mock.calls[0][0].draft).toMatchObject({
    reviewModes: true, arguments: { kind: "set", value: [
      { original: 0, value: { kind: "keep" } },
      { original: null, value: { kind: "set", value: "literal  * $HOME" }, mode: { kind: "set", value: "secret" } },
      { original: 1, value: { kind: "keep" } },
    ] },
  });
});

it("keeps the original picker value on dismissal and blocks native quit during the pick", async () => {
  let closing = false;
  const draft = vi.fn().mockImplementation(() => Promise.resolve(closing));
  const close = vi.fn().mockImplementation(() => { closing = false; return Promise.resolve(); });
  const api = setup({ text: [{ field: "name", value: shown("user-1") },
    { field: "client-certificate-data", value: hidden }, { field: "client-key-data", value: hidden }] }, { draft, close });
  await open();
  fill("User name", "private");
  api.inspect.mockResolvedValueOnce({ kind: "credentials", summary: { pair: "match", certificate: {
    count: 1, commonName: "fictional-client", notBefore: "0", notAfter: "1893456000", status: "valid", anyExpired: false,
  } } });
  fireEvent.click(button("Inspect certificate and key"));
  expect(await screen.findByText("fictional-client")).toBeVisible();
  expect(screen.getByText("Certificate and key match")).toBeVisible();
  const pick = deferred<string | null>();
  api.pick.mockReturnValueOnce(pick.promise);
  fireEvent.click(button("Import private key"));
  expect(button("Apply")).toBeDisabled();
  expect(draft).toHaveBeenCalledWith(true);
  closing = true;
  await waitFor(() => expect(draft.mock.calls.length).toBeGreaterThan(1));
  expect(screen.queryByRole("dialog")).toBeNull();
  await act(async () => { pick.resolve(null); await pick.promise; });
  await screen.findByRole("dialog");
  fireEvent.click(button("Stay"));
  await waitFor(() => expect(close).toHaveBeenCalledWith(false));
  expect(input("User name")).toHaveValue("private");
  expect(screen.queryByText("Import pending")).toBeNull();
  expect(api.apply).not.toHaveBeenCalled();
  fireEvent.click(button("Cancel"));
  await waitFor(() => expect(draft).toHaveBeenLastCalledWith(false));
});

it("keeps provider values hidden and stages named impersonation rows for a new user", async () => {
  const api = setup();
  fireEvent.click(button("Add user"));
  fill("User name", "new-user");
  fireEvent.click(button("Auth provider"));
  fill("Provider name", "oidc");
  fireEvent.click(button("Add setting"));
  fill("Setting name 1", "client-id");
  fill("Setting value 1", "fictional");
  expect(input("Setting value 1")).toHaveAttribute("type", "password");
  fireEvent.click(button("Impersonation"));
  fill("Impersonate user", "member");
  fill("Impersonate UID", "example-id");
  fireEvent.click(button("Add group"));
  fill("Impersonate groups 1", "example-team");
  fireEvent.click(button("Add attribute"));
  fill("Attribute name 1", "scope");
  fill("Attribute value 1", "read");
  fireEvent.click(button("Apply"));
  await waitFor(() => expect(api.apply).toHaveBeenCalledOnce());
  expect(api.apply.mock.calls[0][0]).toMatchObject({
    target: { kind: "new" }, draft: {
      providerConfig: { value: [{ original: null, name: { value: "client-id" }, value: { value: "fictional" } }] },
      groups: { value: [{ original: null, value: { value: "example-team" } }] },
      userExtra: { value: [{ original: null, name: { value: "scope" }, values: { value: [{ value: { value: "read" } }] } }] },
    },
  });
});

it("reveals only the requested current row and masks it on tab changes", async () => {
  const api = setup();
  await open();
  api.reveal.mockResolvedValueOnce({ value: "selected" });
  fireEvent.click(button("Show value Bearer token"));
  expect(await screen.findByDisplayValue("selected")).toHaveAttribute("readonly");
  expect(api.reveal).toHaveBeenCalledExactlyOnceWith({
    subject: { id: file.document.id, revision: file.document.revision }, entry: original, field: { kind: "token" },
  });
  fireEvent.click(screen.getByRole("tab", { name: "Contexts" }));
  fireEvent.click(screen.getByRole("tab", { name: "Users" }));
  expect(input("Bearer token")).toHaveValue("");
  expect(api.reveal).toHaveBeenCalledOnce();
});

it("drops a pending JWT payload on a new revision", async () => {
  const api = setup({ tokenJwt: true });
  const result = deferred<Awaited<ReturnType<UserEditor["inspect"]>>>();
  api.inspect.mockResolvedValueOnce({ kind: "jwt-summary", summary: {
    alg: "RS256", typ: null, kid: null, expires: absent, issuedAt: absent, notBefore: absent,
    signature: "unverified", status: "no-expiry",
  } }).mockReturnValueOnce(result.promise);
  await open();
  fireEvent.click(button("Decode JWT"));
  fireEvent.click(await screen.findByRole("button", { name: "Show payload" }));
  expect(button("Show payload")).toBeDisabled();
  api.publish();
  await act(async () => { result.resolve({ kind: "jwt-payload", payload: {
    claims: [{ name: "sub", value: "private-name", title: null, help: null }],
    formattedJson: '{"sub":"private-name"}',
  } }); await result.promise; });
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(screen.queryByText("private-name")).toBeNull();
  expect(api.inspect).toHaveBeenCalledTimes(2);
  expect(api.copy).not.toHaveBeenCalled();
});
