import type { UserApplyArgs } from "@bindings/UserApplyArgs";
import { empty } from "@/app/users/draft";
import { diskFile, entry } from "@/test/workspace-fixtures";
import { createHttpTransport } from "./http";
import { createTauriTransport } from "./tauri";
import { ClusterInterrupted, ClusterTooLarge } from "./transport";

const { id, revision } = diskFile("9007199254740999", "people").document;
const subject = { id, revision };
const original = entry(subject, "user", 3, "dev").id;
const updated = { ...original, revision: "9007199254740994" };
const apply: UserApplyArgs = {
  subject, target: { kind: "existing", entry: original }, confirmation: null,
  draft: { ...empty, text: [{ field: "token", change: { kind: "set", value: "private-fixture" } }] },
};
const scoped = { subject, entry: original };
const preset = { subject, target: apply.target, preset: { id: "gke" as const, parameters: [] } };
const committed = { kind: "applied", changed: true, entry: updated };
const items = [{ id: "gke", textKey: "exec-preset-gke", parameters: [] }];

it("sends exact scoped user commands to IPC and HTTP once", async () => {
  for (const [command, args, reply] of [
    ["reveal", { ...scoped, field: { kind: "token" } }, { value: "fictional" }],
    ["inspect", { ...scoped, inspection: { kind: "credentials" } },
      { kind: "credentials", summary: { certificate: null, pair: "incomplete" } }],
    ["apply", apply, committed],
    ["apply", apply, { kind: "review", confirmation: { ticket: "review", effects: [{ field: "exec", row: null }] } }],
    ["preset", preset, { text: [], provideClusterInfo: { kind: "absent" }, arguments: [], environment: [],
      replacesExec: false, maskedYaml: null }],
  ] as const) {
    const invoke = vi.fn().mockResolvedValue(reply);
    const fetch = vi.fn().mockResolvedValue(Response.json(reply));
    for (const { users } of [createHttpTransport(fetch), createTauriTransport(invoke)]) {
      const send = users![command].bind(users) as (args: object) => Promise<unknown>;
      await expect(send(args)).resolves.toEqual(reply);
    }
    expect(invoke).toHaveBeenCalledExactlyOnceWith("user_" + command, args);
    expect(fetch).toHaveBeenCalledExactlyOnceWith("/api/workspace/user/" + command, expect.objectContaining({
      method: "POST", cache: "no-store", redirect: "error", body: JSON.stringify(args),
    }));
  }
});

it("reads the catalog without a document and keeps the file picker local", async () => {
  const invoke = vi.fn().mockResolvedValueOnce(items).mockResolvedValueOnce(null).mockResolvedValueOnce("x".repeat(65537));
  const fetch = vi.fn().mockResolvedValue(Response.json(items));
  const desktop = createTauriTransport(invoke).users!;
  const web = createHttpTransport(fetch).users!;
  const { signal } = new AbortController();
  await expect(web.presets()).resolves.toEqual(items);
  await expect(desktop.presets()).resolves.toEqual(items);
  expect(invoke).toHaveBeenCalledWith("user_preset_catalog", {});
  expect(fetch).toHaveBeenCalledWith("/api/workspace/user/presets", expect.objectContaining({ method: "GET" }));
  await expect(desktop.pick("key", signal)).resolves.toBeNull();
  expect(invoke).toHaveBeenCalledWith("user_pick_material", { kind: "key" });
  await expect(desktop.pick("token", signal)).rejects.toThrow(ClusterTooLarge);
  const click = vi.spyOn(HTMLInputElement.prototype, "click").mockImplementation(function (this: HTMLInputElement) {
    this.dispatchEvent(new Event("cancel"));
  });
  try {
    await expect(web.pick("key", signal)).resolves.toBeNull();
    expect(fetch).toHaveBeenCalledOnce();
  } finally { click.mockRestore(); }
});

it("refuses a mismatched reply or scope and discards private failures without replay", async () => {
  for (const reply of [
    { ...committed, entry: original }, { ...committed, entry: { ...updated, kind: "cluster" } },
    { ...committed, entry: { ...updated, revision: Number(updated.revision) } },
    { ...committed, entry: { ...updated, documentId: { ...id, sequence: "2" } } },
    { kind: "review", confirmation: { ticket: "x", effects: [{ field: "unrelated" }] } }, null,
  ]) {
    const invoke = vi.fn().mockResolvedValue(reply);
    await expect(createTauriTransport(invoke).users!.apply(apply)).rejects.toThrow(ClusterInterrupted);
    expect(invoke).toHaveBeenCalledOnce();
  }
  const api = createTauriTransport(vi.fn().mockResolvedValue({ kind: "jwt-payload", payload: {} })).users!;
  await expect(api.inspect({ ...scoped, inspection: { kind: "jwt-summary", field: { kind: "token" } } }))
    .rejects.toThrow(ClusterInterrupted);
  const fetch = vi.fn().mockRejectedValue(new Error("private-fixture"));
  await expect(createHttpTransport(fetch).users!.apply(apply)).rejects.toEqual(new ClusterInterrupted());
  expect(fetch).toHaveBeenCalledOnce();
});

it("rejects interchanged argument and environment rows", async () => {
  const absent = { kind: "absent" };
  const row = { mode: "automatic", value: { kind: "protected" } };
  for (const [args, environment] of [[[{ ...row, name: absent }], []], [[], [{ ...row, prefix: absent }]]]) {
    const invoke = vi.fn().mockResolvedValue({
      text: [], provideClusterInfo: absent, arguments: args, environment, replacesExec: false, maskedYaml: null,
    });
    await expect(createTauriTransport(invoke).users!.preset(preset)).rejects.toThrow(ClusterInterrupted);
  }
});
