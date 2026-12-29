import type { AppError } from "@bindings/AppError";
import { createHttpTransport } from "@/transport/http";
import { TransportError } from "@/transport/transport";

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}

/** Calls `appInfo()` and returns the error that the promise rejects with. */
async function appInfoError(fetchFn: typeof fetch): Promise<TransportError> {
  const error: unknown = await createHttpTransport(fetchFn)
    .appInfo()
    .then(
      () => undefined,
      (reason: unknown) => reason,
    );
  expect(error).toBeInstanceOf(TransportError);
  return error as TransportError;
}

describe("createHttpTransport", () => {
  it("puts the base URL in front of the route", async () => {
    const fetchFn = vi
      .fn<typeof fetch>()
      .mockResolvedValue(jsonResponse({ name: "kubesmith", version: "1.2.3" }));

    await createHttpTransport(fetchFn, "http://127.0.0.1:8080").appInfo();

    expect(fetchFn.mock.calls[0]?.[0]).toBe("http://127.0.0.1:8080/api/app-info");
  });

  it.each<[number, AppError]>([
    [404, { kind: "not-found", message: "no such file" }],
    [400, { kind: "invalid-input", message: "bad name" }],
    [500, { kind: "io", message: "disk is full" }],
    [500, { kind: "internal", message: "unexpected state" }],
  ])("keeps the AppError of a response with status %i", async (status, body) => {
    const fetchFn = vi.fn<typeof fetch>().mockResolvedValue(jsonResponse(body, status));

    const error = await appInfoError(fetchFn);

    expect(error.error).toEqual(body);
    expect(error.message).toBe(body.message);
  });

  it("turns a rejected fetch into kind internal", async () => {
    const fetchFn = vi.fn<typeof fetch>().mockRejectedValue(new TypeError("Failed to fetch"));

    const error = await appInfoError(fetchFn);

    expect(error.error).toEqual({ kind: "internal", message: "Failed to fetch" });
  });

  it("turns an error status with a body that is not JSON into kind internal", async () => {
    const fetchFn = vi
      .fn<typeof fetch>()
      .mockResolvedValue(new Response("<html>Bad Gateway</html>", { status: 502 }));

    const error = await appInfoError(fetchFn);

    expect(error.error.kind).toBe("internal");
    expect(error.message).toContain("502");
  });

  it("turns an error status with JSON that is not an AppError into kind internal", async () => {
    const fetchFn = vi
      .fn<typeof fetch>()
      .mockResolvedValue(jsonResponse({ kind: "timeout", message: "late" }, 504));

    const error = await appInfoError(fetchFn);

    expect(error.error.kind).toBe("internal");
  });

  it("turns status 200 with a body that is not JSON into kind internal", async () => {
    const fetchFn = vi
      .fn<typeof fetch>()
      .mockResolvedValue(new Response("<!doctype html>", { status: 200 }));

    const error = await appInfoError(fetchFn);

    expect(error.error.kind).toBe("internal");
  });

  it("keeps the safe workspace changes AppError", async () => {
    const body: AppError = {
      kind: "invalid-input",
      message: "The workspace ID or changes cursor is invalid.",
    };
    const fetchFn = vi.fn<typeof fetch>().mockResolvedValue(jsonResponse(body, 400));
    const result = createHttpTransport(fetchFn).workspaceChanges("fictional-workspace", "01");

    await expect(result).rejects.toBeInstanceOf(TransportError);
    await expect(result).rejects.toMatchObject({ error: body, message: body.message });
  });

  it("reports malformed changes JSON without including the query in the message", async () => {
    const fetchFn = vi.fn<typeof fetch>().mockResolvedValue(new Response("{", { status: 200 }));
    const result = createHttpTransport(fetchFn).workspaceChanges("fictional-workspace", "0");

    await expect(result).rejects.toBeInstanceOf(TransportError);
    await expect(result).rejects.toMatchObject({
      error: {
        kind: "internal",
        message: "GET /api/workspace/changes returned a body that is not JSON",
      },
    });
  });

  it("turns a workspace snapshot network failure into kind internal", async () => {
    const fetchFn = vi.fn<typeof fetch>().mockRejectedValue(new TypeError("Failed to fetch"));
    const result = createHttpTransport(fetchFn).workspaceSnapshot();

    await expect(result).rejects.toBeInstanceOf(TransportError);
    await expect(result).rejects.toMatchObject({
      error: { kind: "internal", message: "Failed to fetch" },
    });
  });
});
