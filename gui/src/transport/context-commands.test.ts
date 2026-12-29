import type { ContextApplyArgs } from "@bindings/ContextApplyArgs";
import type { ContextApplyDto } from "@bindings/ContextApplyDto";
import type { ContextDetailDto } from "@bindings/ContextDetailDto";
import type { ContextLinksDto } from "@bindings/ContextLinksDto";
import type { ContextRelationDto } from "@bindings/ContextRelationDto";
import { diskFile, entry } from "@/test/workspace-fixtures";
import { createHttpTransport } from "./http";
import { createTauriTransport } from "./tauri";
import { ClusterInterrupted, TransportError } from "./transport";

const { id, revision } = diskFile("18446744073709551615", "contexts").document;
const subject = { id, revision };
const context = entry(subject, "context", 0, "dev");
const server = entry(subject, "cluster", 0, "dev");
const user = entry(subject, "user", 0, "dev");
const nextRevision = "9007199254740994";
const scoped = { subject, entry: context.id };
const relation: ContextRelationDto = {
  entry: context,
  server: { name: server.name, state: { kind: "resolved", entry: server.id } },
  user: { name: user.name, state: { kind: "resolved", entry: user.id } },
  namespace: null,
  findings: [],
};
const detail: ContextDetailDto = { subject, relation, editable: true, canSetCurrent: true, namespaceAvailable: true };
const links: ContextLinksDto = {
  subject,
  servers: { kind: "available", rows: [server] },
  users: { kind: "available", rows: [user] },
  contexts: [relation],
  current: { name: context.name, state: { kind: "resolved", entry: context.id } },
};
const draft: ContextApplyArgs = {
  subject,
  target: { kind: "existing", entry: context.id },
  draft: { name: "dev  copy", server: server.id, user: user.id, namespace: { kind: "remove" } },
};
const committed: ContextApplyDto = { kind: "applied", changed: true, entry: { ...context.id, revision: nextRevision } };
const history = { subject: { id, revision: nextRevision }, changed: true, canUndo: false, canRedo: true };

it("sends the seven scoped editor commands through the selected adapter with exact decimal identities", async () => {
  for (const [command, ipc, route, args, reply] of [
    ["detail", "context_detail", "detail", scoped, detail],
    ["links", "context_links", "links", { subject }, links],
    ["apply", "context_apply", "apply", draft, committed],
    ["setCurrent", "context_set_current", "set-current", scoped, committed],
    ["undo", "context_undo", "undo", { subject }, history],
    ["redo", "context_redo", "redo", { subject }, history],
    ["suggestName", "context_suggest_name", "suggest-name",
      { subject, server: server.id, user: user.id }, { subject, name: "dev-2" }],
  ] as const) {
    const invoke = vi.fn().mockResolvedValue(reply);
    const fetch = vi.fn<typeof globalThis.fetch>().mockResolvedValue(Response.json(reply));
    for (const { contexts } of [createHttpTransport(fetch, "https://example.invalid"), createTauriTransport(invoke)]) {
      const call = contexts![command].bind(contexts) as (request: object) => Promise<unknown>;
      await expect(call(args)).resolves.toEqual(reply);
    }
    expect(invoke).toHaveBeenCalledExactlyOnceWith(ipc, args);
    const signal = fetch.mock.calls[0]?.[1]?.signal;
    expect(signal).toBeInstanceOf(AbortSignal);
    expect(fetch).toHaveBeenCalledExactlyOnceWith("https://example.invalid/api/workspace/context/" + route, {
      method: "POST", cache: "no-store", redirect: "error", signal,
      headers: { "Content-Type": "application/json" }, body: JSON.stringify(args),
    });
  }
});

it("preserves scoped refusals, unchanged revisions and unresolved relationships", async () => {
  const refusal: ContextApplyDto = {
    kind: "refused", field: "namespace", reason: "invalid", message: "Invalid namespace",
  };
  const unchanged: ContextApplyDto = { kind: "applied", changed: false, entry: context.id };
  const unresolved: ContextLinksDto = {
    ...links,
    servers: { kind: "unavailable", reason: "wrong-collection-type" },
    contexts: [{
      ...relation,
      server: { name: null, state: { kind: "unavailable" } },
      user: { name: "duplicate", state: { kind: "ambiguous" } },
      findings: [{ field: "user", code: "context-user-missing" }],
    }],
    current: { name: "retired", state: { kind: "missing" } },
  };
  const invoke = vi.fn().mockResolvedValueOnce(refusal).mockResolvedValueOnce(unchanged).mockResolvedValueOnce(unresolved);
  const desktop = createTauriTransport(invoke).contexts!;
  await expect(desktop.apply(draft)).resolves.toEqual(refusal);
  await expect(desktop.setCurrent(scoped)).resolves.toEqual(unchanged);
  await expect(desktop.links({ subject })).resolves.toEqual(unresolved);
  const absent = { ...unresolved, contexts: null, current: { name: null, state: { kind: "unavailable" } } };
  await expect(createHttpTransport(() => Promise.resolve(Response.json(absent))).contexts!.links({ subject }))
    .resolves.toEqual(absent);
});

it("discards graph and detail replies outside the requested file or revision", async () => {
  const foreignId = { ...id, sequence: "2" };
  const foreignEntry = { ...user.id, documentId: foreignId };
  const outdatedEntry = { ...context.id, revision: nextRevision };
  for (const reply of [
    { ...links, subject: { id: foreignId, revision } },
    { ...links, subject: { id, revision: Number(revision) } },
    { ...links, contexts: [{ ...relation, user: { name: user.name, state: { kind: "resolved", entry: foreignEntry } } }] },
    { ...links, current: { name: context.name, state: { kind: "resolved", entry: outdatedEntry } } },
    { ...links, servers: { kind: "available", rows: [user] } },
  ]) {
    const fetch = vi.fn().mockResolvedValue(Response.json(reply));
    await expect(createHttpTransport(fetch).contexts!.links({ subject })).rejects.toEqual(new ClusterInterrupted());
    expect(fetch).toHaveBeenCalledOnce();
  }
  const invoke = vi.fn().mockResolvedValue({ ...detail, relation: { ...relation, entry: { ...context, index: 1 } } });
  await expect(createTauriTransport(invoke).contexts!.detail(scoped)).rejects.toEqual(new ClusterInterrupted());
  expect(invoke).toHaveBeenCalledOnce();
});

it("never resubmits a mutation after an uncertain or invalid result", async () => {
  const invoke = vi.fn().mockRejectedValue(new Error("fictional private message"));
  const fetch = vi.fn().mockRejectedValue(new Error("fictional private message"));
  await expect(createTauriTransport(invoke).contexts!.setCurrent(scoped)).rejects.toEqual(new ClusterInterrupted());
  await expect(createHttpTransport(fetch).contexts!.apply(draft)).rejects.toEqual(new ClusterInterrupted());
  expect(invoke).toHaveBeenCalledOnce();
  expect(fetch).toHaveBeenCalledOnce();

  const invalid = vi.fn().mockResolvedValue({ ...committed, entry: context.id });
  await expect(createTauriTransport(invalid).contexts!.apply(draft)).rejects.toEqual(new ClusterInterrupted());
  expect(invalid).toHaveBeenCalledOnce();
  const attachment = vi.fn().mockResolvedValue(Response.json(history, {
    headers: { "Content-Disposition": "attachment" },
  }));
  await expect(createHttpTransport(attachment).contexts!.undo({ subject })).rejects.toEqual(new ClusterInterrupted());
  expect(attachment).toHaveBeenCalledOnce();
});

it("preserves structured command errors without retrying", async () => {
  const error = { kind: "invalid-input", message: "The document changed." } as const;
  const fetch = vi.fn().mockResolvedValue(Response.json(error, { status: 400 }));
  const invoke = vi.fn().mockRejectedValue(error);
  for (const { contexts } of [createHttpTransport(fetch), createTauriTransport(invoke)]) {
    await expect(contexts!.redo({ subject })).rejects.toEqual(new TransportError(error));
  }
  expect(fetch).toHaveBeenCalledOnce();
  expect(invoke).toHaveBeenCalledOnce();
});
