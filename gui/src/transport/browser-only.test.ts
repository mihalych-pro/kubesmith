import { beforeAll, expect, it, vi } from "vitest";
import { loadBrowserCore, token, upload } from "./browser-core-fixture.test-helper";
import { createBrowserOnlyTransport } from "./browser-only";

beforeAll(loadBrowserCore);

it("uses the browser workspace without sending any requests to a server", async () => {
  const fetch = vi.spyOn(globalThis, "fetch").mockRejectedValue(new Error("offline"));
  try {
    const transport = createBrowserOnlyTransport();
    const snapshot = await transport.workspaceSnapshot();
    expect(snapshot.startup).toEqual({ kind: "browser-empty" });
    expect(snapshot.rows).toEqual([]);
    const catalog = await transport.transfers.catalog(snapshot.workspaceId, new AbortController().signal);
    expect(catalog).toMatchObject({ folders: [], files: [], writable: false });
    const { id, revision, entries } = await upload(transport);
    const subject = { id, revision };
    const { clusters, users, contexts } = entries;
    if (clusters.kind !== "available" || users.kind !== "available" || contexts.kind !== "available") {
      throw new Error("Missing kubeconfig entries");
    }
    const server = clusters.rows[0].id;
    const user = users.rows[0].id;
    const context = contexts.rows[0].id;
    expect(await transport.clusters.detail({ subject, entry: server })).toMatchObject({
      server: { kind: "present", value: "https://west.invalid" },
    });
    const detail = await transport.users.detail({ subject, entry: user });
    expect(detail.tokenJwt).toBe(true);
    expect(JSON.stringify(detail)).not.toContain(token);
    expect(await transport.users.inspect({
      subject, entry: user, inspection: { kind: "jwt-summary", field: { kind: "token" } },
    })).toMatchObject({ summary: { status: "expired" } });
    expect(await transport.users.reveal({ subject, entry: user, field: { kind: "token" } })).toEqual({ value: token });
    expect((await transport.users.presets()).map(({ id }) => id)).toContain("aws-eks");
    expect(await transport.contexts.links({ subject })).toMatchObject({ current: { state: { kind: "resolved", entry: context } } });
    expect(await transport.contexts.detail({ subject, entry: context })).toMatchObject({
      relation: { user: { state: { entry: user } }, server: { state: { entry: server } } },
    });
    expect((await transport.contexts.suggestName({ subject, server, user })).name).toBeTruthy();
    expect(fetch).not.toHaveBeenCalled();
  } finally {
    fetch.mockRestore();
  }
});

it("keeps cursor reads independent and scopes document identities to one workspace", async () => {
  const transport = createBrowserOnlyTransport();
  const { workspaceId, cursor } = await transport.workspaceSnapshot();
  const { id, revision } = await upload(transport);
  const changes = await transport.workspaceChanges(workspaceId, cursor);
  expect(changes.cursor).not.toBe(cursor);
  expect(await transport.workspaceChanges(workspaceId, cursor)).toEqual(changes);
  const other = createBrowserOnlyTransport();
  await upload(other);
  await expect(other.yaml.view({ subject: { id, revision } })).rejects.toThrow();
});
