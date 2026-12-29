import { createHttpTransport } from "@/transport/http";
import { createTauriTransport, type InvokeFn } from "@/transport/tauri";
import type { Transport } from "@/transport/transport";

type CommandName = keyof Omit<Transport, "host" | "files" | "localFiles" | "transfers" | "clusters" | "users" | "contexts" | "yaml" | "settings">;

interface CommandCase<M extends CommandName> {
  /** The arguments of the `Transport` method. */
  args: Parameters<Transport[M]>;
  /** The Tauri command and its optional named arguments. */
  invoke: Parameters<InvokeFn>;
  /** The HTTP route and its query, if present. */
  route: string;
  /** The value that both mocks return and the method must give back. */
  result: Awaited<ReturnType<Transport[M]>>;
}

const WORKSPACE_ID = "workspace +&=%ö";
const AFTER_CURSOR = "9007199254740993";
const CURRENT_CURSOR = "18446744073709551615";

/**
 * One case for each `Transport` method. The type check fails when a method has no case,
 * so a new method must name its Tauri command and its HTTP route here.
 */
const COMMANDS: { [M in CommandName]: CommandCase<M> } = {
  appInfo: {
    args: [],
    invoke: ["app_info"],
    route: "/api/app-info",
    result: { name: "kubesmith", version: "1.2.3" },
  },
  workspaceSnapshot: {
    args: [],
    invoke: ["workspace_snapshot"],
    route: "/api/workspace/snapshot",
    result: {
      workspaceId: WORKSPACE_ID,
      cursor: "0",
      mode: "local",
      startup: { kind: "initializing" },
      progress: { attempted: null, remaining: null, reconciliationPending: false },
      monitor: { kind: "off" },
      settings: null,
      sources: [],
      documents: [],
      rows: [],
      totals: {
        openDocumentCount: 0,
        fileRowCount: 0,
        backupRowCount: 0,
        changedDocumentCount: 0,
        knownErrorCount: 0,
        knownWarningCount: 0,
        pendingSourceCount: 0,
        unavailableSourceCount: 0,
        unavailableDocumentCount: 0,
      },
    },
  },
  workspaceChanges: {
    args: [WORKSPACE_ID, AFTER_CURSOR],
    invoke: ["workspace_changes", { workspaceId: WORKSPACE_ID, cursor: AFTER_CURSOR }],
    route: "/api/workspace/changes?workspaceId=workspace+%2B%26%3D%25%C3%B6&cursor=9007199254740993",
    result: {
      workspaceId: WORKSPACE_ID,
      cursor: CURRENT_CURSOR,
      resyncRequired: false,
      batches: [{ cursor: CURRENT_CURSOR, events: [{ kind: "status" }] }],
    },
  },
};

/** Calls a `Transport` method by name with the arguments of its case. */
function callMethod(transport: Transport, method: CommandName): Promise<unknown> {
  const methodFn = transport[method].bind(transport) as (...args: unknown[]) => Promise<unknown>;
  return methodFn(...COMMANDS[method].args);
}

const METHODS = Object.keys(COMMANDS) as CommandName[];

describe.each(METHODS)("Transport method %s", (method) => {
  const { invoke, route, result } = COMMANDS[method];

  it("invokes only its Tauri command and returns the value", async () => {
    const invokeFn = vi.fn<InvokeFn>().mockResolvedValue(result);

    await expect(callMethod(createTauriTransport(invokeFn), method)).resolves.toEqual(result);
    expect(invokeFn).toHaveBeenCalledExactlyOnceWith(...invoke);
  });

  it("sends GET to its HTTP route, accepts JSON and returns the body", async () => {
    const fetchFn = vi
      .fn<typeof fetch>()
      .mockResolvedValue(new Response(JSON.stringify(result), { status: 200 }));

    await expect(callMethod(createHttpTransport(fetchFn), method)).resolves.toEqual(result);
    expect(fetchFn).toHaveBeenCalledExactlyOnceWith(route, {
      method: "GET",
      headers: { Accept: "application/json" },
    });
  });
});

it("creates both transports without making a request or scheduling a timer", async () => {
  const fetchFn = vi.fn<typeof fetch>();
  const invokeFn = vi.fn<InvokeFn>();
  vi.useFakeTimers();
  try {
    createHttpTransport(fetchFn);
    createTauriTransport(invokeFn);
    await Promise.resolve();

    expect(fetchFn).not.toHaveBeenCalled();
    expect(invokeFn).not.toHaveBeenCalled();
    expect(vi.getTimerCount()).toBe(0);
  } finally {
    vi.useRealTimers();
  }
});

it("maps native file requests and preserves opaque handles and exact counters", async () => {
  const subject = { id: { workspaceId: WORKSPACE_ID, sequence: AFTER_CURSOR }, revision: CURRENT_CURSOR };
  const purpose = { kind: "save-as", subject } as const;
  const selection = { handle: "opaque", paths: ["some  folder/file.yaml"] };
  const args = { workspaceId: WORKSPACE_ID, action: { ...purpose, selection: selection.handle } };
  const ticket = { workspaceId: WORKSPACE_ID, ticket: "ticket" };
  const event = { unix: true, event: { kind: "drop", selection } };
  const invoke = vi.fn<InvokeFn>()
    .mockResolvedValueOnce(null).mockResolvedValueOnce(selection).mockResolvedValueOnce(ticket)
    .mockResolvedValueOnce({ kind: "pending" }).mockResolvedValueOnce(ticket).mockResolvedValueOnce(event);
  const files = createTauriTransport(invoke).files!;
  expect(await files.pick(purpose)).toBeNull();
  expect(await files.pick(purpose)).toEqual(selection);
  expect(await files.submit(args)).toEqual(ticket);
  expect(await files.poll(ticket)).toEqual({ kind: "pending" });
  expect(await files.reset()).toEqual(ticket);
  expect(await files.event()).toEqual(event);
  expect(invoke.mock.calls).toEqual([
    ["file_pick", purpose], ["file_pick", purpose], ["file_submit", args],
    ["file_poll", ticket], ["file_reset", {}], ["file_event", {}],
  ]);
  expect(createHttpTransport().files).toBeUndefined();
});

it("does not relay unknown IPC errors from private file requests", async () => {
  const unknown = new Error("fictional private detail");
  const invoke = vi.fn<InvokeFn>().mockRejectedValue(unknown);
  const files = createTauriTransport(invoke).files!;
  await expect(files.submit({
    workspaceId: WORKSPACE_ID, action: { kind: "paste", name: "test", text: unknown.message },
  })).rejects.toMatchObject({ error: { kind: "internal", message: "No file reply" }, cause: null });
});
