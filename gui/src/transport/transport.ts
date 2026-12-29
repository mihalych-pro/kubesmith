import type { UserApplyArgs } from "@bindings/UserApplyArgs";
import type { UserApplyDto } from "@bindings/UserApplyDto";
import type { UserDetailArgs } from "@bindings/UserDetailArgs";
import type { UserDetailDto } from "@bindings/UserDetailDto";
import type { UserInspectArgs } from "@bindings/UserInspectArgs";
import type { UserInspectionResultDto } from "@bindings/UserInspectionResultDto";
import type { UserPresetArgs } from "@bindings/UserPresetArgs";
import type { UserPresetDto } from "@bindings/UserPresetDto";
import type { UserPresetPreviewDto } from "@bindings/UserPresetPreviewDto";
import type { UserRevealArgs } from "@bindings/UserRevealArgs";
import type { UserRevealDto } from "@bindings/UserRevealDto";
import type { ClusterApplyArgs } from "@bindings/ClusterApplyArgs";
import type { ClusterApplyDto } from "@bindings/ClusterApplyDto";
import type { ClusterDetailArgs } from "@bindings/ClusterDetailArgs";
import type { ClusterDetailDto } from "@bindings/ClusterDetailDto";
import type { ClusterHistoryArgs } from "@bindings/ClusterHistoryArgs";
import type { ClusterHistoryDto } from "@bindings/ClusterHistoryDto";
import type { ContextApplyArgs } from "@bindings/ContextApplyArgs";
import type { ContextApplyDto } from "@bindings/ContextApplyDto";
import type { ContextDetailDto } from "@bindings/ContextDetailDto";
import type { ContextEntryArgs } from "@bindings/ContextEntryArgs";
import type { ContextHistoryDto } from "@bindings/ContextHistoryDto";
import type { ContextLinksDto } from "@bindings/ContextLinksDto";
import type { ContextSubjectArgs } from "@bindings/ContextSubjectArgs";
import type { ContextSuggestArgs } from "@bindings/ContextSuggestArgs";
import type { ContextSuggestionDto } from "@bindings/ContextSuggestionDto";
import type { YamlSubjectArgs } from "@bindings/YamlSubjectArgs";
import type { YamlReplacementArgs } from "@bindings/YamlReplacementArgs";
import type { YamlQuickFixArgs } from "@bindings/YamlQuickFixArgs";
import type { YamlViewDto } from "@bindings/YamlViewDto";
import type { YamlProblemsDto } from "@bindings/YamlProblemsDto";
import type { YamlReviewDto } from "@bindings/YamlReviewDto";
import type { YamlAppliedDto } from "@bindings/YamlAppliedDto";
import type { YamlHistoryDto } from "@bindings/YamlHistoryDto";
import type { BrowserOpenArgs } from "@bindings/BrowserOpenArgs";
import type { BrowserReviewArgs } from "@bindings/BrowserReviewArgs";
import type { BrowserSaveArgs } from "@bindings/BrowserSaveArgs";
import type { BrowserStorage } from "@bindings/BrowserStorage";
import type { BrowserStorageReview } from "@bindings/BrowserStorageReview";
import type { DocumentSummaryDto } from "@bindings/DocumentSummaryDto";
import type { BrowserDownloadArgs } from "@bindings/BrowserDownloadArgs";
import type { BrowserDownloadReview } from "@bindings/BrowserDownloadReview";
import type { BrowserRemoveArgs } from "@bindings/BrowserRemoveArgs";
import type { DocumentIdDto } from "@bindings/DocumentIdDto";
import type { FileCompletion } from "@bindings/FileCompletion";
import type { FileHostEventsDto } from "@bindings/FileHostEventsDto";
import type { FileSelectionDto } from "@bindings/FileSelectionDto";
import type { FileSelectionPurpose } from "@bindings/FileSelectionPurpose";
import type { FileSubmitArgs } from "@bindings/FileSubmitArgs";
import type { FileTicket } from "@bindings/FileTicket";
import type { AppError } from "@bindings/AppError";
import type { AppErrorKind } from "@bindings/AppErrorKind";
import type { AppInfo } from "@bindings/AppInfo";
import type { WorkspaceChangesArgs } from "@bindings/WorkspaceChangesArgs";
import type { WorkspaceChangesDto } from "@bindings/WorkspaceChangesDto";
import type { WorkspaceSnapshotDto } from "@bindings/WorkspaceSnapshotDto";
import type { SettingsEditor } from "./settings-commands";

export type Material = "token" | "certificate" | "key";

export interface UserEditor {
  detail(args: UserDetailArgs): Promise<UserDetailDto>;
  apply(args: UserApplyArgs): Promise<UserApplyDto>;
  inspect(args: UserInspectArgs): Promise<UserInspectionResultDto>;
  reveal(args: UserRevealArgs): Promise<UserRevealDto>;
  preset(args: UserPresetArgs): Promise<UserPresetPreviewDto>;
  presets(): Promise<UserPresetDto[]>;
  pick(kind: Material, signal: AbortSignal): Promise<string | null>;
  copy(text: string): Promise<void>;
}

export interface DesktopDraft {
  draft(active: boolean): Promise<boolean>;
  close(discard: boolean): Promise<void>;
}

export interface ClusterCommands {
  detail(args: ClusterDetailArgs): Promise<ClusterDetailDto>;
  apply(args: ClusterApplyArgs): Promise<ClusterApplyDto>;
  undo(args: ClusterHistoryArgs): Promise<ClusterHistoryDto>;
  redo(args: ClusterHistoryArgs): Promise<ClusterHistoryDto>;
}

export interface ContextCommands {
  detail(args: ContextEntryArgs): Promise<ContextDetailDto>;
  links(args: ContextSubjectArgs): Promise<ContextLinksDto>;
  apply(args: ContextApplyArgs): Promise<ContextApplyDto>;
  setCurrent(args: ContextEntryArgs): Promise<ContextApplyDto>;
  undo(args: ContextSubjectArgs): Promise<ContextHistoryDto>;
  redo(args: ContextSubjectArgs): Promise<ContextHistoryDto>;
  suggestName(args: ContextSuggestArgs): Promise<ContextSuggestionDto>;
}
export interface YamlCommands {
  view(args: YamlSubjectArgs): Promise<YamlViewDto>;
  problems(args: YamlSubjectArgs): Promise<YamlProblemsDto>;
  review(args: YamlReplacementArgs): Promise<YamlReviewDto>;
  apply(args: YamlReplacementArgs): Promise<YamlAppliedDto>;
  quickFix(args: YamlQuickFixArgs): Promise<YamlAppliedDto>;
  undo(args: YamlSubjectArgs): Promise<YamlHistoryDto>;
  redo(args: YamlSubjectArgs): Promise<YamlHistoryDto>;
}

export interface ClusterEditor extends ClusterCommands {
  pickCa(signal: AbortSignal): Promise<string | null>;
  readonly desktop?: DesktopDraft;
  guardUnload?: () => () => void;
}

export class ClusterInterrupted extends Error {}
export class ClusterTooLarge extends Error {}

export interface BrowserSelection {
  readonly names: readonly string[];
  upload(index: number, workspaceId: string, signal: AbortSignal): Promise<DocumentIdDto>;
  release(): void;
}

export interface BrowserTransfers {
  catalog(workspaceId: string, signal: AbortSignal): Promise<BrowserStorage>;
  open(args: BrowserOpenArgs, signal: AbortSignal): Promise<DocumentIdDto>;
  admitted(id: DocumentIdDto, signal: AbortSignal): Promise<DocumentSummaryDto>;
  review(args: BrowserReviewArgs, signal: AbortSignal): Promise<BrowserStorageReview>;
  save(args: BrowserSaveArgs, signal: AbortSignal): Promise<DocumentIdDto>;
  pick(signal: AbortSignal): Promise<BrowserSelection | null>;
  onDrop(receive: (selection: BrowserSelection) => void): () => void;
  remove(args: BrowserRemoveArgs, signal: AbortSignal): Promise<DocumentIdDto>;
  download(args: BrowserDownloadArgs, signal: AbortSignal): Promise<BrowserDownloadReview | null>;
}

export class TransferInterrupted extends Error {}

export interface BrowserLocalFiles {
  readonly current?: { name: string; revision: number; text: string; redactedText: string; summary: { clusters: number; users: number; contexts: number; current_context?: string } };
  open(file: File): Promise<{ name: string; revision: number; text: string; redactedText: string; summary: { clusters: number; users: number; contexts: number; current_context?: string } }>;
  update(text: string, expectedRevision: number): { name: string; revision: number; text: string; redactedText: string; summary: { clusters: number; users: number; contexts: number; current_context?: string } };
  undo(expectedRevision: number): { name: string; revision: number; text: string; redactedText: string; summary: { clusters: number; users: number; contexts: number; current_context?: string } };
  redo(expectedRevision: number): { name: string; revision: number; text: string; redactedText: string; summary: { clusters: number; users: number; contexts: number; current_context?: string } };
  validate(text: string): void;
  export(redacted?: boolean): Blob;
  close(): void;
  onChange(receive: () => void): () => void;
}

export interface DesktopFiles {
  pick(purpose: FileSelectionPurpose): Promise<FileSelectionDto | null>;
  submit(args: FileSubmitArgs): Promise<FileTicket>;
  poll(ticket: FileTicket): Promise<FileCompletion>;
  reset(): Promise<FileTicket>;
  event(): Promise<FileHostEventsDto>;
}

/**
 * Calls the commands of the command layer. Each method is one command.
 * The desktop app and the web mode give different implementations of this interface.
 */
export interface Transport {
  /** Tells the shell which host features it can present. */
  readonly host?: "browser" | "browser-only" | "desktop";
  readonly files?: DesktopFiles;
  readonly localFiles?: BrowserLocalFiles;
  readonly transfers?: BrowserTransfers;
  readonly users?: UserEditor;
  readonly clusters?: ClusterEditor;
  readonly contexts?: ContextCommands;
  readonly yaml?: YamlCommands;
  readonly settings?: SettingsEditor;
  /** Returns the name and the version of this build (command `app_info`). */
  appInfo(): Promise<AppInfo>;
  workspaceSnapshot(): Promise<WorkspaceSnapshotDto>;
  workspaceChanges(
    workspaceId: WorkspaceChangesArgs["workspaceId"],
    cursor: WorkspaceChangesArgs["cursor"],
  ): Promise<WorkspaceChangesDto>;
}

/** A failed command call. `error` holds the kind and the message of the failure. */
export class TransportError extends Error {
  readonly error: AppError;

  constructor(error: AppError, options?: ErrorOptions) {
    super(error.message, options);
    this.name = "TransportError";
    this.error = error;
  }
}

/**
 * All values of `AppErrorKind`. The type check fails when the generated type gets
 * a kind that this object does not have, or loses a kind that it has.
 */
const APP_ERROR_KINDS: Record<AppErrorKind, true> = {
  "not-found": true,
  "invalid-input": true,
  io: true,
  internal: true,
};

/** Tells if the value has the form of an `AppError`: a known `kind` and a string `message`. */
export function isAppError(value: unknown): value is AppError {
  if (typeof value !== "object" || value === null) {
    return false;
  }
  const { kind, message } = value as Record<string, unknown>;
  return typeof kind === "string" && Object.hasOwn(APP_ERROR_KINDS, kind) && typeof message === "string";
}

/** Makes a `TransportError` of kind `internal` for a failure that has no `AppError`. */
export function internalError(message: string, cause?: unknown): TransportError {
  return new TransportError({ kind: "internal", message }, { cause });
}

/** Returns a message for a rejection value of unknown type. */
export function describeFailure(reason: unknown): string {
  if (reason instanceof Error) {
    return reason.message;
  }
  return typeof reason === "string" ? reason : "unknown failure";
}
