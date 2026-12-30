import type { AppInfo } from "@bindings/AppInfo";
import type { WorkspaceChangesDto } from "@bindings/WorkspaceChangesDto";
import type { WorkspaceSnapshotDto } from "@bindings/WorkspaceSnapshotDto";
import type { BrowserLocalFiles, Transport } from "@/transport/transport";
import { BrowserLocalFiles as BrowserLocalFilesImpl } from "./browser-local-files";
import { createBrowserSettingsEditor } from "./browser-settings";
import { createBrowserYamlCommands } from "./browser-yaml";
import type { DocumentSummaryDto } from "@bindings/DocumentSummaryDto";

const emptySnapshot: WorkspaceSnapshotDto = {
  workspaceId: "browser-only",
  cursor: "0",
  mode: "browser",
  startup: { kind: "browser-empty" },
  progress: { attempted: 0, remaining: 0, reconciliationPending: false },
  monitor: { kind: "off" },
  settings: null,
  sources: [],
  documents: [],
  rows: [],
  totals: { openDocumentCount: 0, fileRowCount: 0, backupRowCount: 0, changedDocumentCount: 0, knownErrorCount: 0, knownWarningCount: 0, pendingSourceCount: 0, unavailableSourceCount: 0, unavailableDocumentCount: 0 },
};

/** Creates the local browser transport. It never uses fetch or host filesystem APIs. */
export function createBrowserOnlyTransport(): Transport {
  const localFilesImpl = new BrowserLocalFilesImpl();
  const localFiles: BrowserLocalFiles = localFilesImpl;
  const settings = createBrowserSettingsEditor(localFilesImpl.vault);
  const yaml = createBrowserYamlCommands(localFilesImpl);
  let snapshot = structuredClone(emptySnapshot);
  const publish = () => {
    const current = localFiles.current;
    if (!current) {
      snapshot = structuredClone(emptySnapshot);
      return;
    }
    const id = { workspaceId: "browser-only", sequence: "1" };
    const revision = String(current.revision);
    const document: DocumentSummaryDto = {
      id, revision, displayName: current.name, origin: { kind: "uploaded" }, target: null,
      dirty: current.revision > 1, needsDestination: false, canUndo: current.revision > 1, canRedo: false,
      loadedClass: { kind: "kubeconfig" }, syntaxError: null, externalState: { kind: "unchanged" },
      diagnostics: { errors: 0, warnings: 0 },
      counts: { clusters: current.summary.clusters, users: current.summary.users, contexts: current.summary.contexts },
      entries: { clusters: { kind: "available", rows: [] }, users: { kind: "available", rows: [] }, contexts: { kind: "available", rows: [] } },
      currentContext: current.summary.current_context ? { kind: "set", name: current.summary.current_context } : { kind: "unset" },
    };
    const row = { id: { kind: "document" as const, id }, sourceIds: [], primarySource: null, displayName: current.name, displayPath: null, isBackup: false };
    snapshot = { ...structuredClone(emptySnapshot), cursor: revision, startup: { kind: "ready" }, rows: [row], documents: [document], totals: { ...emptySnapshot.totals, openDocumentCount: 1, fileRowCount: 1, changedDocumentCount: current.revision > 1 ? 1 : 0 } };
  };
  localFiles.onChange(publish);
  return {
    host: "browser-only",
    localFiles,
    settings,
    yaml,
    appInfo: (): Promise<AppInfo> => Promise.resolve({ name: "Kubesmith", version: import.meta.env.VITE_KUBESMITH_VERSION ?? "0.0.0" }),
    workspaceSnapshot: (): Promise<WorkspaceSnapshotDto> => Promise.resolve(structuredClone(snapshot)),
    workspaceChanges: (workspaceId, cursor): Promise<WorkspaceChangesDto> => Promise.resolve({ workspaceId, cursor, resyncRequired: false, batches: [] }),
  };
}
