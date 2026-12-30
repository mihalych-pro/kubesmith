import { beforeAll, expect, it } from "vitest";
import { loadBrowserCore, token, upload } from "./browser-core-fixture.test-helper";
import { createBrowserOnlyTransport } from "./browser-only";

beforeAll(loadBrowserCore);

it("shares edits and revision-bound undo and redo with the other editors", async () => {
  const transport = createBrowserOnlyTransport();
  const { id, revision } = await upload(transport);
  const subject = { id, revision };
  const view = await transport.yaml.view({ subject });
  expect(view.text).not.toContain(token);
  const text = view.text.replaceAll("west", "east");
  const review = await transport.yaml.review({ subject, text, reviewDigest: null });
  expect(review.errorCount).toBe(0);
  const applied = await transport.yaml.apply({ subject, text, reviewDigest: review.digest });
  expect(applied.changed).toBe(true);
  await expect(transport.yaml.view({ subject })).rejects.toThrow();
  const edited = { subject: { id, revision: applied.revision } };
  expect((await transport.yaml.view(edited)).text).toContain("east.invalid");
  const undo = await transport.contexts.undo(edited);
  expect((await transport.yaml.view({ subject: undo.subject })).text).toContain("west.invalid");
  await expect(transport.yaml.redo(edited)).rejects.toThrow();
  const redo = await transport.yaml.redo({ subject: undo.subject });
  const updated = { id, revision: redo.revision };
  expect((await transport.yaml.view({ subject: updated })).text).toContain("east.invalid");
  const { entries } = (await transport.workspaceSnapshot()).documents[0];
  if (entries.users.kind !== "available") throw new Error("Missing users");
  expect(await transport.users.reveal({
    subject: updated, entry: entries.users.rows[0].id, field: { kind: "token" },
  })).toEqual({ value: token });
});

it("keeps the previous revision when a YAML preview fails", async () => {
  const transport = createBrowserOnlyTransport();
  const { id, revision } = await upload(transport);
  const subject = { id, revision };
  const before = await transport.yaml.view({ subject });
  await expect(transport.yaml.review({ subject, text: "apiVersion: v1\nclusters: [\n", reviewDigest: null })).rejects.toThrow();
  expect(await transport.yaml.view({ subject })).toEqual(before);
});
