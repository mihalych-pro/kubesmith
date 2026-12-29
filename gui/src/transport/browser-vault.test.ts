import { describe, expect, it } from "vitest";
import { BrowserVault, formatBrowserSettings, parseBrowserSettings } from "./browser-vault";
import { vi } from "vitest";

describe("browser settings exchange", () => {
  it("round-trips the documented YAML shape", () => {
    const text = formatBrowserSettings({ language: "ru", theme: "dark", fontSize: 15 }, "yaml");
    expect(parseBrowserSettings(text, "yaml")).toEqual({ language: "ru", theme: "dark", fontSize: 15 });
  });

  it("round-trips the documented TOML shape", () => {
    const text = formatBrowserSettings({ language: "en", fontFamily: "Iosevka", enabled: true }, "toml");
    expect(parseBrowserSettings(text, "toml")).toEqual({ language: "en", fontFamily: "Iosevka", enabled: true });
  });
});

describe("BrowserVault", () => {
  it("starts locked and drops its key on lock", () => {
    const vault = new BrowserVault();
    expect(vault.unlocked).toBe(false);
    vault.lock();
    expect(vault.unlocked).toBe(false);
  });

  it("fails closed when browser persistence APIs are unavailable", async () => {
    const indexed = globalThis.indexedDB;
    vi.stubGlobal("indexedDB", undefined);
    try {
      await expect(new BrowserVault().save({ fictional: true }, "passphrase")).rejects.toMatchObject({ code: "unavailable" });
    } finally {
      vi.stubGlobal("indexedDB", indexed);
    }
  });

  it("fails closed when Web Crypto is unavailable", async () => {
    const cryptoValue = globalThis.crypto;
    vi.stubGlobal("crypto", undefined);
    try {
      await expect(new BrowserVault().save({ fictional: true }, "passphrase")).rejects.toMatchObject({ code: "unavailable" });
    } finally {
      vi.stubGlobal("crypto", cryptoValue);
    }
  });

  it("keeps the active vault locked after a quota failure", async () => {
    const indexed = globalThis.indexedDB;
    const request = {} as IDBOpenDBRequest;
    vi.stubGlobal("indexedDB", { open: () => {
      queueMicrotask(() => {
        Object.defineProperty(request, "error", { value: { name: "QuotaExceededError" } });
        request.onerror?.(new Event("error"));
      });
      return request;
    }});
    try {
      const vault = new BrowserVault();
      await expect(vault.save({ fictional: true }, "passphrase")).rejects.toMatchObject({ code: "quota" });
      expect(vault.unlocked).toBe(false);
    } finally {
      vi.stubGlobal("indexedDB", indexed);
    }
  });

  it("does not expose plaintext when unlocking an empty vault", async () => {
    const vault = new BrowserVault();
    await expect(vault.unlock("wrong-passphrase")).rejects.toThrow();
    expect(vault.unlocked).toBe(false);
  });
});
