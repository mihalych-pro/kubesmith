import type { WorkspaceChangesDto } from "@bindings/WorkspaceChangesDto";
import type { WorkspaceSnapshotDto } from "@bindings/WorkspaceSnapshotDto";
import { browserCommands } from "./browser-commands";
import { BrowserCore } from "./browser-core";
import { createBrowserSettingsEditor } from "./browser-settings";
import { admitted, browserSelection, deliverFile, documentId, downloadReview } from "./browser-transfers";
import { TransferInterrupted, type BrowserTransfers, type Transport } from "./transport";

function unavailable(): Promise<never> {
  return Promise.reject(new TransferInterrupted());
}

function localTransfers(core: BrowserCore): BrowserTransfers {
  return {
    ...browserSelection(async (file, metadata, signal) => {
      if (file.size > 5 * 1024 * 1024) throw new TransferInterrupted();
      let text: string;
      try {
        text = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(await file.arrayBuffer());
      } catch {
        throw new TransferInterrupted();
      }
      return core.call("upload", { ...metadata, text }, signal);
    }),
    catalog(workspaceId, signal) {
      if (signal.aborted) return unavailable();
      return Promise.resolve({ workspaceId, folders: [], files: [], bindings: [], writable: false });
    },
    open: unavailable,
    review: unavailable,
    save: unavailable,
    async admitted(id, signal) {
      return admitted(await core.call<WorkspaceSnapshotDto>("snapshot", {}, signal), id);
    },
    async remove(args, signal) {
      const id = documentId(await core.call("remove", args, signal), args.documentId.workspaceId);
      if (id.sequence !== args.documentId.sequence) throw new TransferInterrupted();
      return id;
    },
    async download(args, signal) {
      const result = await core.call<{ filename?: string; text?: string }>("download", args, signal);
      if (typeof result?.filename !== "string" || typeof result.text !== "string") {
        return downloadReview(result, args);
      }
      try {
        deliverFile(result.filename, new Blob([result.text], { type: "application/octet-stream" }), signal);
      } catch {
        throw new TransferInterrupted();
      }
      return null;
    },
  };
}

/** Use the same command DTOs as the web host. Only the static assets use HTTP. */
export function createBrowserOnlyTransport() {
  const core = new BrowserCore();
  const commands = browserCommands((command, args) => core.call(command, args));
  return {
    host: "browser-only",
    ...commands,
    settings: createBrowserSettingsEditor(core, commands.settings),
    transfers: localTransfers(core),
    appInfo: () => Promise.resolve({ name: "Kubesmith", version: import.meta.env.VITE_KUBESMITH_VERSION ?? "0.0.0" }),
    workspaceSnapshot: () => core.call<WorkspaceSnapshotDto>("snapshot"),
    workspaceChanges: (workspaceId, cursor) => core.call<WorkspaceChangesDto>("changes", { workspaceId, cursor }),
  } satisfies Transport;
}
