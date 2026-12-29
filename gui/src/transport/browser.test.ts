import { createTransport } from "@/transport";
import { installContextMenuGuard } from "@/app/context-menu";

vi.mock("@tauri-apps/api/core", () => {
  throw new Error("Desktop SDK unavailable");
});

afterEach(() => { vi.unstubAllGlobals(); });

it("starts the HTTP shell and keeps the browser menu without a desktop SDK", async () => {
  const info = { name: "Kubesmith", version: "0" };
  const fetch = vi.fn().mockResolvedValue(Response.json(info));
  vi.stubGlobal("fetch", fetch);
  const transport = await createTransport();
  const remove = installContextMenuGuard(transport.host);
  try {
    expect(document.dispatchEvent(new MouseEvent("contextmenu", { cancelable: true }))).toBe(true);
    await expect(transport.appInfo()).resolves.toEqual(info);
    expect(fetch).toHaveBeenCalledWith("/api/app-info", expect.objectContaining({ method: "GET" }));
    expect(transport.files).toBeUndefined();
  } finally {
    remove();
  }
});
