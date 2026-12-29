import { userCommands } from "./user-commands";
import { clusterCommands, clusterReply } from "./cluster-commands";
import { contextCommands } from "./context-commands";
import { yamlCommands } from "./yaml-commands";
import { settingsCommands } from "./settings-commands";
import { type InvokeArgs, invoke } from "@tauri-apps/api/core";
import type { AppInfo } from "@bindings/AppInfo";
import type { WorkspaceChangesArgs } from "@bindings/WorkspaceChangesArgs";
import type { WorkspaceChangesDto } from "@bindings/WorkspaceChangesDto";
import type { WorkspaceSnapshotDto } from "@bindings/WorkspaceSnapshotDto";
import {
  ClusterInterrupted,
  describeFailure,
  internalError,
  isAppError,
  type Transport,
  TransportError,
} from "@/transport/transport";

/** The part of the Tauri `invoke` that the transport uses. */
export type InvokeFn = (command: string, args?: InvokeArgs) => Promise<unknown>;

/**
 * Makes the transport of the desktop app. Each method calls the Tauri command
 * with the snake_case name of the Rust function.
 * Tests give their own `invokeFn` instead of the Tauri `invoke`.
 */
export function createTauriTransport(invokeFn: InvokeFn = invoke): Transport {
  async function call<T>(...args: Parameters<InvokeFn>): Promise<T> {
    try {
      // The Rust command returns the generated type `T`.
      return (await invokeFn(...args)) as T;
    } catch (reason) {
      // A command that returns `Err` rejects with the serialized `AppError`.
      if (isAppError(reason)) {
        throw new TransportError(reason, { cause: reason });
      }
      // An unknown IPC failure can contain private request data.
      if (args[0].startsWith("file_")) throw internalError("No file reply", null);
      throw internalError(describeFailure(reason), reason);
    }
  }

  return {
    host: "desktop",
    contexts: contextCommands((command, args) => invokeFn("context_" + command, args)),
    yaml: yamlCommands((command, args) => invokeFn("yaml_" + command, args)),
    settings: settingsCommands((command, args) => invokeFn("settings_" + command, args)),
    users: userCommands((command, args) =>
      invokeFn(command === "presets" ? "user_preset_catalog" : "user_" + command, args ?? {}),
      (kind) => invokeFn("user_pick_material", { kind })),
    clusters: {
      ...clusterCommands((command, args) => invokeFn("cluster_" + command, args)),
      pickCa: () => clusterReply<string | null>(() => invokeFn("cluster_pick_ca", {}), (value) => {
        if (value !== null && typeof value !== "string") throw new ClusterInterrupted();
      }),
      desktop: {
        draft: (active) => clusterReply<boolean>(() => invokeFn("cluster_draft", { active }), (value) => {
          if (typeof value !== "boolean") throw new ClusterInterrupted();
        }),
        async close(discard) {
          await clusterReply(() => invokeFn("cluster_close", { discard }), (value) => {
            if (value !== null) throw new ClusterInterrupted();
          });
        },
      },
    },
    files: {
      pick: (purpose) => call("file_pick", purpose),
      submit: (args) => call("file_submit", args),
      poll: (ticket) => call("file_poll", ticket),
      reset: () => call("file_reset", {}),
      event: () => call("file_event", {}),
    },
    appInfo: () => call<AppInfo>("app_info"),
    workspaceSnapshot: () => call<WorkspaceSnapshotDto>("workspace_snapshot"),
    workspaceChanges(workspaceId, cursor) {
      const args: WorkspaceChangesArgs = { workspaceId, cursor };
      return call<WorkspaceChangesDto>("workspace_changes", args);
    },
  };
}
