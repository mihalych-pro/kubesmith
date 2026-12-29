import { describe, expect, it } from "vitest";
import { createBrowserOnlyTransport } from "./browser-only";

describe("browser-only transport", () => {
  it("returns a local empty workspace without HTTP", async () => {
    const transport = createBrowserOnlyTransport();
    const snapshot = await transport.workspaceSnapshot();
    expect(transport.host).toBe("browser-only");
    expect(snapshot.startup).toEqual({ kind: "browser-empty" });
    expect(snapshot.rows).toEqual([]);
  });

  it("does not expose server transfers", () => {
    expect(createBrowserOnlyTransport().transfers).toBeUndefined();
  });
});
