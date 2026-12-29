import { describe, expect, it, vi } from "vitest";
import { BrowserLocalFiles } from "./browser-local-files";

describe("BrowserLocalFiles", () => {
  it("opens, edits and exports a document in memory", async () => {
    const files = new BrowserLocalFiles();
    const opened = await files.open(new File(["apiVersion: v1\nclusters: []\n"], "config.yaml"));
    const edited = files.update("apiVersion: v1\nclusters: []\nusers: []\n", opened.revision);
    expect(edited.revision).toBe(2);
    expect(await files.export().text()).toContain("users");
  });

  it("rejects stale edits and masks secret-looking values", async () => {
    const files = new BrowserLocalFiles();
    const opened = await files.open(new File(["apiVersion: v1\ntoken: fictional\n"], "config.yaml"));
    expect(opened.redactedText).not.toContain("fictional");
    expect(() => files.update("apiVersion: v1\n", opened.revision + 1)).toThrow("stale");
  });

  it("keeps revision-bound undo and redo history", async () => {
    const files = new BrowserLocalFiles();
    const opened = await files.open(new File(["apiVersion: v1\nclusters: []\n"], "config.yaml"));
    const edited = files.update("apiVersion: v1\nclusters: []\nusers: []\n", opened.revision);
    const undone = files.undo(edited.revision);
    expect(undone.text).not.toContain("users");
    expect(() => files.redo(edited.revision)).toThrow("stale");
    const redone = files.redo(undone.revision);
    expect(redone.text).toContain("users");
  });

  it("rejects invalid YAML before changing the active document", async () => {
    const files = new BrowserLocalFiles();
    const opened = await files.open(new File(["apiVersion: v1\nclusters: []\n"], "config.yaml"));
    expect(() => files.update("clusters: [", opened.revision)).toThrow("Invalid kubeconfig");
    expect(files.current?.revision).toBe(opened.revision);
  });

  it("keeps the active document after an interrupted export", async () => {
    const files = new BrowserLocalFiles();
    const opened = await files.open(new File(["apiVersion: v1\nclusters: []\n"], "config.yaml"));
    const blob = globalThis.Blob;
    vi.stubGlobal("Blob", class {
      constructor() { throw new Error("download interrupted"); }
    });
    try {
      expect(() => files.export(true)).toThrow("download interrupted");
    } finally {
      vi.stubGlobal("Blob", blob);
    }
    expect(files.current?.revision).toBe(opened.revision);
    expect(files.current?.text).toContain("clusters");
  });
});
