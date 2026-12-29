import type { DocumentSummaryDto } from "@bindings/DocumentSummaryDto";
import type { EntryKindDto } from "@bindings/EntryKindDto";
import type { EntrySummaryDto } from "@bindings/EntrySummaryDto";
import type { FileRowDto } from "@bindings/FileRowDto";
import type { LanguageDto } from "@bindings/LanguageDto";
import type { SourceSummaryDto } from "@bindings/SourceSummaryDto";
import type { WorkspaceSnapshotDto } from "@bindings/WorkspaceSnapshotDto";

export const fixtureWorkspaceId = "fixture +/ alpha";

export function entry(document: Pick<DocumentSummaryDto, "id" | "revision">, kind: EntryKindDto, index: number, name: string | null): EntrySummaryDto {
  return {
    id: { workspaceId: document.id.workspaceId, documentId: document.id, revision: document.revision, kind, index },
    index,
    name,
    nameState: name === null ? "missing" : "present",
  };
}

export function revise(document: DocumentSummaryDto, revision: string): DocumentSummaryDto {
  const entries = { ...document.entries };
  for (const collection of ["clusters", "users", "contexts"] as const) {
    const list = entries[collection];
    if (list.kind === "available") {
      entries[collection] = {
        kind: "available",
        rows: list.rows.map((row) => ({ ...row, id: { ...row.id, revision } })),
      };
    }
  }
  return { ...document, revision, entries };
}

export function diskFile(sequence: string, displayName: string, {
  workspaceId = fixtureWorkspaceId,
  backup = false,
  dirty = false,
  errors = 0,
  warnings = 0,
  path = `/fictional/${sequence}/${displayName}`,
} = {}) {
  const id = { workspaceId, sequence };
  const revision = "9007199254740993";
  const source: SourceSummaryDto = {
    id,
    documentId: id,
    loadState: { kind: "loaded" },
    displayName,
    displayPath: path,
    origin: "file",
    observedClass: { kind: "kubeconfig" },
    isBackup: backup,
  };
  const document: DocumentSummaryDto = {
    id,
    revision,
    displayName,
    origin: { kind: "disk", sourcePath: path },
    target: path,
    dirty,
    needsDestination: false,
    canUndo: dirty,
    canRedo: false,
    loadedClass: { kind: "kubeconfig" },
    syntaxError: null,
    externalState: { kind: "unchanged" },
    diagnostics: { errors, warnings },
    counts: { clusters: 1, users: 1, contexts: 1 },
    entries: {
      clusters: { kind: "available", rows: [entry({ id, revision }, "cluster", 0, `server-${sequence}`)] },
      users: { kind: "available", rows: [entry({ id, revision }, "user", 0, `user-${sequence}`)] },
      contexts: { kind: "available", rows: [entry({ id, revision }, "context", 0, `context-${sequence}`)] },
    },
    currentContext: { kind: "set", name: `context-${sequence}` },
  };
  const row: FileRowDto = {
    id: { kind: "document", id },
    displayName,
    displayPath: path,
    isBackup: backup,
    primarySource: id,
    sourceIds: [id],
  };
  return { row, source, document };
}

interface FixtureRows {
  rows: FileRowDto[];
  sources: SourceSummaryDto[];
  documents: DocumentSummaryDto[];
}

export function records(...files: ReturnType<typeof diskFile>[]): FixtureRows {
  return {
    rows: files.map((file) => file.row),
    documents: files.map((file) => file.document),
    sources: files.map((file) => file.source),
  };
}

export function snapshot(
  { rows, sources, documents }: FixtureRows = records(),
  options: { cursor?: string; workspaceId?: string; language?: LanguageDto } = {},
): WorkspaceSnapshotDto {
  return {
    workspaceId: options.workspaceId ?? fixtureWorkspaceId,
    cursor: options.cursor ?? "7",
    mode: "local",
    startup: { kind: "ready" },
    progress: { attempted: sources.length, remaining: 0, reconciliationPending: false },
    monitor: { kind: "ready", generation: "1", reconciliation: "1" },
    settings: {
      language: { value: options.language ?? "system", origin: "built-in", overridden: false },
      theme: { value: "system", origin: "built-in", overridden: false },
      readOnly: { value: false, origin: "built-in", overridden: false },
      backup: { value: true, origin: "built-in", overridden: false },
      problems: [],
    },
    rows,
    sources,
    documents,
    totals: {
      openDocumentCount: documents.length,
      fileRowCount: rows.length,
      backupRowCount: rows.filter((row) => row.isBackup).length,
      changedDocumentCount: documents.filter((document) => document.dirty).length,
      knownErrorCount: documents.reduce((total, document) => total + document.diagnostics.errors, 0),
      knownWarningCount: documents.reduce((total, document) => total + document.diagnostics.warnings, 0),
      pendingSourceCount: sources.filter((source) => source.loadState.kind === "pending").length,
      unavailableSourceCount: sources.filter((source) => source.loadState.kind === "unavailable").length,
      unavailableDocumentCount: documents.filter((document) =>
        Object.values(document.counts).includes(null) || document.currentContext.kind === "unavailable",
      ).length,
    },
  };
}
