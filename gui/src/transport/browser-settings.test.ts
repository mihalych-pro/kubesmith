import { webcrypto } from "node:crypto";
import { afterEach, beforeAll, expect, it, vi } from "vitest";
import { config, loadBrowserCore, token, upload } from "./browser-core-fixture.test-helper";
import { createBrowserOnlyTransport } from "./browser-only";
import { BrowserVault, type BrowserVaultRecord } from "./browser-vault";

beforeAll(loadBrowserCore);
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  document.documentElement.removeAttribute("style");
});

function storage() {
  let saved: BrowserVaultRecord | undefined;
  function success(result: unknown) {
    const request = { result, onsuccess: () => {} };
    queueMicrotask(() => request.onsuccess());
    return request;
  }
  const database = {
    close() {},
    transaction() {
      const transaction = {
        oncomplete: () => {},
        objectStore: () => ({
          put(record: BrowserVaultRecord) { saved = record; },
          get: () => success(saved),
          count: () => success(saved ? 1 : 0),
          delete() { saved = undefined; },
        }),
      };
      queueMicrotask(() => transaction.oncomplete());
      return transaction;
    },
  };
  vi.stubGlobal("crypto", webcrypto);
  vi.stubGlobal("indexedDB", { open: () => success(database) });
  return () => saved;
}

it("previews language changes and reverts a pending language when cancelled", async () => {
  const { settings } = createBrowserOnlyTransport();
  const prior = await settings.detail();
  const language = settings.browserLanguage!;
  const original = language.getSnapshot();
  const next = original === "ru" ? "de" : "ru";
  const changed = await settings.set({
    revision: prior.revision, key: "language", value: { kind: "language", value: next },
  });
  expect(language.getSnapshot()).toBe(next);
  await settings.cancel({ revision: changed.revision });
  expect(language.getSnapshot()).toBe(original);
});

it.each(["yaml", "toml"] as const)("round-trips applied settings and fonts through %s without exporting documents", async (format) => {
  const transport = createBrowserOnlyTransport();
  await upload(transport);
  const { settings } = transport;
  await settings.importSettings("language: de\ntheme: light\n", "yaml");
  settings.setFontSettings("Fictional #2", 16);
  const exported = settings.exportSettings(format);
  expect(exported).not.toContain(token);
  const target = createBrowserOnlyTransport();
  await target.settings.importSettings(exported, format);
  const detail = await target.settings.detail();
  expect(detail.settings.language.value).toBe("de");
  expect(detail.settings.theme.value).toBe("light");
  expect(target.settings.fontSettings()).toEqual({ family: "Fictional #2", size: 16 });
  expect((await target.workspaceSnapshot()).documents).toHaveLength(0);
});

it("restores each document and the applied settings from an encrypted snapshot", async () => {
  const saved = storage();
  const transport = createBrowserOnlyTransport();
  const { settings } = transport;
  const { id } = await upload(transport);
  const other = config.replaceAll("west", "east");
  await upload(transport, other, "east.yaml");
  settings.setFontSettings("Fictional", 17);
  const { revision } = await settings.detail();
  const change = await settings.set({ revision, key: "language", value: { kind: "language", value: "de" } });
  await settings.apply({ revision: change.revision });
  expect(await settings.hasSavedVault()).toBe(false);
  await settings.persist("fictional");
  expect(await settings.hasSavedVault()).toBe(true);
  expect(saved()?.ciphertext).toBeTruthy();
  expect(JSON.stringify(saved())).not.toContain(token);
  expect(JSON.stringify(saved())).not.toContain("east.yaml");
  settings.lock();
  await expect(settings.unlock("fictional")).rejects.toMatchObject({ code: "occupied" });
  expect((await transport.workspaceSnapshot()).documents[0].id).toEqual(id);
  const fresh = createBrowserOnlyTransport();
  const empty = await fresh.workspaceSnapshot();
  await expect(fresh.settings.unlock("wrong")).rejects.toMatchObject({ code: "locked" });
  expect((await fresh.workspaceSnapshot()).documents).toHaveLength(0);
  await fresh.settings.unlock("fictional");
  const restored = await fresh.workspaceSnapshot();
  expect(restored.workspaceId).not.toBe(empty.workspaceId);
  expect(restored.documents.map((item) => item.displayName)).toEqual(["west.yaml", "east.yaml"]);
  const texts = await Promise.all(restored.documents.map(async ({ id, revision }) =>
    (await fresh.yaml.view({ subject: { id, revision } })).text));
  expect(texts[0]).toContain("west.invalid");
  expect(texts[1]).toContain("east.invalid");
  expect(texts.join("")).not.toContain(token);
  for (const { id, revision, entries } of restored.documents) {
    if (entries.users.kind !== "available") throw new Error("Missing users");
    const revealed = await fresh.users.reveal({ subject: { id, revision }, entry: entries.users.rows[0].id, field: { kind: "token" } });
    expect(revealed.value).toEqual(token);
  }
  expect(fresh.settings.browserLanguage!.getSnapshot()).toBe("de");
  expect(fresh.settings.fontSettings()).toEqual({ family: "Fictional", size: 17 });
  await fresh.settings.deleteVault();
  expect(saved()).toBeUndefined();
  expect(await fresh.settings.hasSavedVault()).toBe(false);
  expect((await fresh.workspaceSnapshot()).documents).toHaveLength(2);
});

it("reads legacy settings-only vaults without replacing an open file", async () => {
  storage();
  await new BrowserVault().save({ settings: { language: "es", theme: "dark", fontSize: 15 } }, "fictional");
  const transport = createBrowserOnlyTransport();
  const { id } = await upload(transport);
  await transport.settings.unlock("fictional");
  expect((await transport.settings.detail()).settings.language.value).toBe("es");
  expect(transport.settings.fontSettings().size).toBe(15);
  expect((await transport.workspaceSnapshot()).documents[0].id).toEqual(id);
});

it("does not partially restore a vault when document admission fails", async () => {
  const transport = createBrowserOnlyTransport();
  const initial = await transport.workspaceSnapshot();
  const documents = Array.from({ length: 33 }, () => ({ name: "same.yaml", text: config }));
  vi.spyOn(BrowserVault.prototype, "unlock").mockResolvedValue({
    settings: { language: "zh", fontSize: 24 }, documents,
  });
  await expect(transport.settings.unlock("fictional")).rejects.toMatchObject({ code: "invalid" });
  expect(await transport.workspaceSnapshot()).toEqual(initial);
  expect(transport.settings.fontSettings().size).toBe(14);
});

it("uses the current browser language for WASM diagnostics until the user selects a language", async () => {
  storage();
  const locale = vi.spyOn(navigator, "language", "get").mockReturnValue("ru-RU");
  const transport = createBrowserOnlyTransport();
  const malformed = "kind: Config\napiVersion: v1\nclusters: [\n";
  const { id, revision } = await upload(transport, malformed);
  const subject = { id, revision };
  const expected = createBrowserOnlyTransport();
  const reference = await upload(expected, malformed);
  const selected = { id: reference.id, revision: reference.revision };
  const messages = new Map<string, string | null>();
  for (const tag of ["ru-RU", "de-DE", "zh-CN", "es-MX", "en-US"]) {
    const language = tag.split("-")[0];
    locale.mockReturnValue(tag);
    window.dispatchEvent(new Event("languagechange"));
    expect(transport.settings.browserLanguage!.getSnapshot()).toBe(language);
    await expected.settings.importSettings("language: " + language, "yaml");
    const { syntaxMessage } = await expected.yaml.view({ subject: selected });
    expect(syntaxMessage).toBeTruthy();
    messages.set(language, syntaxMessage);
    expect((await transport.yaml.view({ subject })).syntaxMessage).toBe(syntaxMessage);
    expect((await transport.yaml.problems({ subject })).problems[0].message).toBe(syntaxMessage);
  }
  expect(new Set(messages.values()).size).toBe(5);

  await transport.settings.persist("fictional");
  locale.mockReturnValue("de-DE");
  const fresh = createBrowserOnlyTransport();
  await fresh.settings.unlock("fictional");
  const [restored] = (await fresh.workspaceSnapshot()).documents;
  const args = { subject: { id: restored.id, revision: restored.revision } };
  expect((await fresh.yaml.view(args)).syntaxMessage).toBe(messages.get("de"));
  await fresh.settings.importSettings("language: es", "yaml");
  locale.mockReturnValue("ru-RU");
  window.dispatchEvent(new Event("languagechange"));
  expect(fresh.settings.browserLanguage!.getSnapshot()).toBe("es");
  expect((await fresh.yaml.view(args)).syntaxMessage).toBe(messages.get("es"));
});
