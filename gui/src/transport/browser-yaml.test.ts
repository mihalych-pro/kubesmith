import { describe, expect, it } from "vitest";
import { BrowserLocalFiles } from "./browser-local-files";
import { createBrowserYamlCommands } from "./browser-yaml";

describe("browser-only YAML editor", () => {
  it("reviews and applies a local edit without a server", async () => {
    const files = new BrowserLocalFiles();
    const opened = await files.open(new File(["apiVersion: v1\nclusters: []\n"], "config.yaml"));
    const yaml = createBrowserYamlCommands(files);
    const subject = { id: { workspaceId: "browser-only", sequence: "1" }, revision: String(opened.revision) };
    const review = await yaml.review({ subject, text: "apiVersion: v1\nclusters: []\nusers: []\n", reviewDigest: null });
    expect(review.errorCount).toBe(0);
    const applied = await yaml.apply({ subject, text: "apiVersion: v1\nclusters: []\nusers: []\n", reviewDigest: review.digest });
    expect(applied.changed).toBe(true);
    expect((await yaml.view({ subject: { ...subject, revision: applied.revision } })).text).toContain("users");
  });

  it("leaves the document unchanged after invalid review and rejects stale subjects", async () => {
    const files = new BrowserLocalFiles();
    const opened = await files.open(new File(["apiVersion: v1\nclusters: []\n"], "config.yaml"));
    const yaml = createBrowserYamlCommands(files);
    const subject = { id: { workspaceId: "browser-only", sequence: "1" }, revision: String(opened.revision) };
    const review = await yaml.review({ subject, text: "clusters: [", reviewDigest: null });
    expect(review.errorCount).toBe(1);
    await expect(yaml.view({ subject: { ...subject, revision: "99" } })).rejects.toThrow("stale");
    expect(files.current?.revision).toBe(1);
  });
});
