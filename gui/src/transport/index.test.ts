import { invoke } from "@tauri-apps/api/core";
import { createTransport } from "@/transport";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));

const APP_INFO = { name: "kubesmith", version: "1.2.3" };

describe("createTransport", () => {
  const fetchMock = vi.fn<typeof fetch>();

  beforeEach(() => {
    vi.mocked(invoke).mockReset().mockResolvedValue(APP_INFO);
    fetchMock.mockReset().mockResolvedValue(new Response(JSON.stringify(APP_INFO), { status: 200 }));
    vi.stubGlobal("fetch", fetchMock);
  });

  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it("uses Tauri invoke in the desktop app", async () => {
    vi.stubGlobal("isTauri", true);

    await expect((await createTransport()).appInfo()).resolves.toEqual(APP_INFO);
    expect(invoke).toHaveBeenCalledWith("app_info");
    expect(fetchMock).not.toHaveBeenCalled();
  });

  it("uses HTTP requests to /api in a browser", async () => {
    vi.stubGlobal("isTauri", false);

    await expect((await createTransport()).appInfo()).resolves.toEqual(APP_INFO);
    expect(fetchMock.mock.calls[0]?.[0]).toBe("/api/app-info");
    expect(invoke).not.toHaveBeenCalled();
  });
});
