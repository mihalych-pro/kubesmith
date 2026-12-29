import type { ClusterApplyArgs } from "@bindings/ClusterApplyArgs";
import { detail } from "@/test/cluster-fixtures";
import { diskFile, entry } from "@/test/workspace-fixtures";
import { createHttpTransport } from "./http";
import { createTauriTransport } from "./tauri";
import { ClusterInterrupted, TransportError } from "./transport";

const { id, revision } = diskFile("9007199254740999", "config").document;
const subject = { id, revision };
const original = entry(subject, "cluster", 3, "dev").id;
const updated = { ...original, revision: "9007199254740994" };
const apply: ClusterApplyArgs = {
  subject, target: { kind: "existing", entry: original }, confirmation: null,
  draft: {
    name: { kind: "keep" }, server: { kind: "keep" }, tlsServerName: { kind: "set", value: "api.example" },
    insecureSkipTlsVerify: { kind: "keep" }, certificateAuthority: { kind: "keep" },
    certificateAuthorityData: { kind: "keep" }, proxyUrl: { kind: "keep" }, disableCompression: { kind: "keep" },
  },
};

const history = { subject: { id, revision: updated.revision }, changed: true, canUndo: false, canRedo: true };
const committed = { kind: "applied", changed: true, entry: updated };

it("preserves scoped decimal identities and uses only the requested command", async () => {
  for (const [command, args, reply] of [
    ["detail", { subject, entry: original }, detail(original)],
    ["apply", apply, committed],
    ["apply", apply, { kind: "review", confirmation: { ticket: "review", effects: ["certificate-authority"] } }],
    ["apply", apply, { kind: "refused", field: "server", reason: "invalid", message: "Invalid URL" }],
    ["undo", { subject }, history],
    ["redo", { subject }, history],
  ] as const) {
    const invoke = vi.fn().mockResolvedValue(reply);
    const fetch = vi.fn().mockResolvedValue(Response.json(reply));
    for (const { clusters } of [createHttpTransport(fetch), createTauriTransport(invoke)]) {
      const send = clusters![command].bind(clusters) as (args: object) => Promise<unknown>;
      await expect(send(args)).resolves.toEqual(reply);
    }
    expect(invoke).toHaveBeenCalledExactlyOnceWith("cluster_" + command, args);
    expect(fetch).toHaveBeenCalledExactlyOnceWith("/api/workspace/cluster/" + command, expect.objectContaining({
      method: "POST", cache: "no-store", redirect: "error", body: JSON.stringify(args),
    }));
  }
});

it("discards malformed or unrelated results and never retries after a lost reply", async () => {
  for (const reply of [
    { ...committed, entry: original }, { ...committed, entry: { ...updated, index: 4 } },
    { ...committed, entry: { ...updated, revision: 9007199254740994 } },
    { ...committed, entry: { ...updated, documentId: { ...id, sequence: "2" } } },
    { kind: "refused", message: "fictional payload" }, { kind: "review", confirmation: { ticket: "", effects: [] } },
    "fictional payload", null,
  ]) {
    const invoke = vi.fn().mockResolvedValue(reply);
    await expect(createTauriTransport(invoke).clusters!.apply(apply)).rejects.toBeInstanceOf(ClusterInterrupted);
    expect(invoke).toHaveBeenCalledTimes(1);
  }
  const fetch = vi.fn().mockRejectedValue(new Error("fictional payload"));
  await expect(createHttpTransport(fetch).clusters!.undo({ subject })).rejects.toEqual(new ClusterInterrupted());
  expect(fetch).toHaveBeenCalledTimes(1);
  const errors = vi.fn().mockRejectedValue("fictional payload");
  await expect(createTauriTransport(errors).clusters!.redo({ subject })).rejects.toEqual(new ClusterInterrupted());
});

it("validates nested detail, history and structured errors", async () => {
  for (const reply of [detail(updated), { ...detail(original), contexts: [{}] },
    { ...detail(original), server: { kind: "protected", value: "fictional payload" } }]) {
    const api = createHttpTransport(() => Promise.resolve(Response.json(reply))).clusters!;
    await expect(api.detail({ subject, entry: original })).rejects.toBeInstanceOf(ClusterInterrupted);
  }
  const api = createHttpTransport(() => Promise.resolve(Response.json({ ...history, subject }))).clusters!;
  await expect(api.redo({ subject })).rejects.toBeInstanceOf(ClusterInterrupted);
  const refusal = { kind: "invalid-input", message: "Unavailable" } as const;
  const stale = createHttpTransport(() => Promise.resolve(Response.json(refusal, { status: 400 }))).clusters!;
  await expect(stale.apply(apply)).rejects.toEqual(new TransportError(refusal));
});

it("keeps the native guard and picker outside the browser command surface", async () => {
  const invoke = vi.fn().mockResolvedValueOnce(null).mockResolvedValueOnce(true).mockResolvedValueOnce(null);
  const desktop = createTauriTransport(invoke).clusters!;
  await expect(desktop.pickCa(new AbortController().signal)).resolves.toBeNull();
  await expect(desktop.desktop!.draft(true)).resolves.toBe(true);
  await desktop.desktop!.close(false);
  expect(invoke.mock.calls).toEqual([["cluster_pick_ca", {}], ["cluster_draft", { active: true }],
    ["cluster_close", { discard: false }]]);
  expect(createHttpTransport().clusters!.desktop).toBeUndefined();
});
