import type { AppErrorKind } from "@bindings/AppErrorKind";
import type { WorkspaceChangesDto } from "@bindings/WorkspaceChangesDto";
import { createTauriTransport, type InvokeFn } from "@/transport/tauri";
import { TransportError } from "@/transport/transport";

/** Calls `appInfo()` and returns the error that the promise rejects with. */
async function appInfoError(invokeFn: InvokeFn): Promise<TransportError> {
  const error: unknown = await createTauriTransport(invokeFn)
    .appInfo()
    .then(
      () => undefined,
      (reason: unknown) => reason,
    );
  expect(error).toBeInstanceOf(TransportError);
  return error as TransportError;
}

describe("createTauriTransport", () => {
  it.each<AppErrorKind>(["not-found", "invalid-input", "io", "internal"])(
    "keeps the kind %s and the message of a command error",
    async (kind) => {
      const invokeFn = vi.fn<InvokeFn>().mockRejectedValue({ kind, message: "command failed" });

      const error = await appInfoError(invokeFn);

      expect(error.error).toEqual({ kind, message: "command failed" });
      expect(error.message).toBe("command failed");
    },
  );

  it("turns a string rejection into kind internal with that message", async () => {
    const invokeFn = vi.fn<InvokeFn>().mockRejectedValue("command app_info not found");

    const error = await appInfoError(invokeFn);

    expect(error.error).toEqual({ kind: "internal", message: "command app_info not found" });
  });

  it("turns an Error rejection into kind internal with its message", async () => {
    const invokeFn = vi.fn<InvokeFn>().mockRejectedValue(new TypeError("IPC is not available"));

    const error = await appInfoError(invokeFn);

    expect(error.error).toEqual({ kind: "internal", message: "IPC is not available" });
  });

  it("turns an object with an unknown kind into kind internal", async () => {
    const invokeFn = vi.fn<InvokeFn>().mockRejectedValue({ kind: "timeout", message: "late" });

    const error = await appInfoError(invokeFn);

    expect(error.error.kind).toBe("internal");
  });

  it.each<{ workspaceId: unknown; cursor?: unknown }>([
    { workspaceId: "fictional-workspace" },
    { workspaceId: "fictional-workspace", cursor: true },
    { workspaceId: "fictional-workspace", cursor: 9 },
    { workspaceId: "fictional-workspace", cursor: null },
    { workspaceId: "fictional-workspace", cursor: { private: "fictional-marker" } },
    { workspaceId: 7, cursor: "0" },
  ])(
    "passes malformed workspace changes arguments through and keeps the AppError (%j)",
    async (body) => {
      const error = {
        kind: "invalid-input",
        message: "The workspace ID or changes cursor is invalid.",
      };
      const invokeFn = vi.fn<InvokeFn>().mockRejectedValue(error);
      const transport = createTauriTransport(invokeFn);
      const workspaceChanges = transport.workspaceChanges.bind(transport) as (
        workspaceId: unknown,
        cursor?: unknown,
      ) => Promise<WorkspaceChangesDto>;
      const result = workspaceChanges(body.workspaceId, body.cursor);

      expect(invokeFn).toHaveBeenCalledExactlyOnceWith("workspace_changes", {
        workspaceId: body.workspaceId,
        cursor: body.cursor,
      });
      expect(JSON.stringify(invokeFn.mock.calls[0]?.[1])).toBe(JSON.stringify(body));
      await expect(result).rejects.toBeInstanceOf(TransportError);
      await expect(result).rejects.toMatchObject({ error, message: error.message });
    },
  );

  it("turns an unstructured workspace snapshot rejection into kind internal", async () => {
    const invokeFn = vi.fn<InvokeFn>().mockRejectedValue("IPC is not available");
    const result = createTauriTransport(invokeFn).workspaceSnapshot();

    await expect(result).rejects.toBeInstanceOf(TransportError);
    await expect(result).rejects.toMatchObject({
      error: { kind: "internal", message: "IPC is not available" },
    });
  });
});
