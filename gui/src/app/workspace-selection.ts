import type { DocumentIdDto } from "@bindings/DocumentIdDto";
import type { EntryIdDto } from "@bindings/EntryIdDto";
import type { FileRowDto } from "@bindings/FileRowDto";
import type { RowIdDto } from "@bindings/RowIdDto";
import type { SourceIdDto } from "@bindings/SourceIdDto";
import type { WorkspaceSnapshotDto } from "@bindings/WorkspaceSnapshotDto";

export function scopedKey(id: DocumentIdDto | SourceIdDto): string {
  return JSON.stringify([id.workspaceId, id.sequence]);
}

export function rowKey(row: RowIdDto): string {
  return row.kind + scopedKey(row.id);
}

export function entryKey(id: EntryIdDto): string {
  return JSON.stringify([id.workspaceId, scopedKey(id.documentId), id.revision, id.kind, id.index]);
}

export function indexRecords(snapshot: WorkspaceSnapshotDto | null) {
  return {
    documents: new Map(snapshot?.documents.map((document) => [scopedKey(document.id), document])),
    sources: new Map(snapshot?.sources.map((source) => [scopedKey(source.id), source])),
  };
}

export function groupFiles(rows: readonly FileRowDto[], documents: ReturnType<typeof indexRecords>["documents"]) {
  const groups = { memory: [] as FileRowDto[], disk: [] as FileRowDto[], backups: [] as FileRowDto[] };
  for (const row of rows) {
    const document = row.id.kind === "document" ? documents.get(scopedKey(row.id.id)) : undefined;
    if (row.isBackup) {
      groups.backups.push(row);
    } else if (document?.origin.kind === "uploaded" || (document?.needsDestination && row.sourceIds.length === 0)) {
      groups.memory.push(row);
    } else {
      groups.disk.push(row);
    }
  }
  return groups;
}

export function initialFile(rows: readonly FileRowDto[]): RowIdDto | null {
  return (rows.find((row) => !row.isBackup) ?? rows[0])?.id ?? null;
}

export function updatedFile(
  selection: RowIdDto | null,
  rows: readonly FileRowDto[],
  visibleRows: readonly FileRowDto[],
  sources: ReturnType<typeof indexRecords>["sources"],
): RowIdDto | null {
  if (selection === null) {
    return visibleRows[0]?.id ?? null;
  }
  const key = rowKey(selection);
  if (rows.some((row) => rowKey(row.id) === key)) {
    return selection;
  }
  if (selection.kind === "source") {
    const documentId = sources.get(scopedKey(selection.id))?.documentId;
    if (documentId) {
      const documentKey = rowKey({ kind: "document", id: documentId });
      const promoted = rows.find((row) => rowKey(row.id) === documentKey);
      if (promoted) {
        return promoted.id;
      }
    }
  }
  return visibleRows[0]?.id ?? null;
}
