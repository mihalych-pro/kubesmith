import type { ClassDto } from "@bindings/ClassDto";
import type { CollectionUnavailableDto } from "@bindings/CollectionUnavailableDto";
import type { DocumentSummaryDto } from "@bindings/DocumentSummaryDto";
import type { MonitorFailureDto } from "@bindings/MonitorFailureDto";
import type { NameStateDto } from "@bindings/NameStateDto";
import type { ReadProblemDto } from "@bindings/ReadProblemDto";
import type { SourceOriginDto } from "@bindings/SourceOriginDto";
import type { SourceSummaryDto } from "@bindings/SourceSummaryDto";
import type { StartupFailureDto } from "@bindings/StartupFailureDto";
import type { VerificationFailureDto } from "@bindings/VerificationFailureDto";
import type { UiTextKey } from "@/i18n/ui-texts";

export const collectionNames = {
  clusters: "count-servers",
  users: "count-users",
  contexts: "count-contexts",
} as const;

export const sourceOrigins: Record<SourceOriginDto, UiTextKey> = {
  file: "origin-file",
  folder: "origin-folder",
  "kubeconfig-env": "origin-kubeconfig-env",
  "default-file": "origin-default-file",
  "default-folder": "origin-default-folder",
};

export const entryNames: Record<Exclude<NameStateDto, "present">, UiTextKey> = {
  missing: "entry-name-missing",
  "invalid-type": "entry-name-invalid",
  "invalid-entry": "entry-invalid",
};

export const unavailableCollections: Record<CollectionUnavailableDto, UiTextKey> = {
  "invalid-syntax": "file-invalid-yaml",
  "non-mapping-root": "file-not-kubeconfig",
  "wrong-collection-type": "reason-wrong-collection-type",
};

export const startupFailures: Record<StartupFailureDto, UiTextKey> = {
  cancelled: "work-cancelled",
  stopped: "work-stopped",
  preparation: "startup-preparation-failed",
  "identity-limit": "startup-identity-limit",
};

const readProblems: Record<ReadProblemDto, UiTextKey> = {
  "not-found": "reason-not-found",
  "permission-denied": "reason-permission-denied",
  "not-a-file": "reason-not-file",
  io: "reason-io",
};

export const verificationFailures: Record<VerificationFailureDto, UiTextKey> = {
  "permission-denied": "reason-permission-denied",
  "too-large": "reason-too-large",
  "is-directory": "reason-directory",
  "not-regular-file": "reason-not-file",
  "not-utf8": "reason-not-utf8",
  io: "reason-io",
};

export function monitorFailure(failure: MonitorFailureDto): UiTextKey {
  switch (failure.kind) {
    case "watch":
      return failure.reason === "too-many-watches" ? "monitor-watch-limit" : "monitor-watch-failed";
    case "verification":
      return "monitor-verification-failed";
    case "disconnected":
      return "monitor-disconnected";
    case "cancelled":
      return "work-cancelled";
    case "stopped":
      return "work-stopped";
  }
}

export function classNotices(classification: ClassDto): UiTextKey[] {
  switch (classification.kind) {
    case "kubeconfig":
      return [];
    case "empty":
      return ["file-empty"];
    case "not-kubeconfig":
      return classification.reason === "not-utf8"
        ? ["file-not-kubeconfig", "reason-not-utf8"]
        : ["file-not-kubeconfig"];
    case "yaml-error":
      return ["file-invalid-yaml"];
    case "too-large":
      return ["reason-too-large"];
    case "unreadable":
      return ["file-unreadable", readProblems[classification.reason]];
  }
}

export function sourceNotices(source: SourceSummaryDto): UiTextKey[] {
  switch (source.loadState.kind) {
    case "pending":
      return ["load-pending"];
    case "loaded":
      return classNotices(source.observedClass);
    case "unavailable":
      return source.loadState.reason.kind === "closed"
        ? ["load-closed"]
        : ["load-unavailable", ...classNotices(source.loadState.reason.class)];
  }
}

export function validationText(document: DocumentSummaryDto | undefined): UiTextKey {
  if (document && document.diagnostics.errors > 0) {
    return "validation-errors";
  }
  if (document && document.diagnostics.warnings > 0) {
    return "validation-warnings";
  }
  return document &&
    document.syntaxError === null &&
    document.currentContext.kind !== "unavailable" &&
    Object.values(document.counts).every((count) => count !== null)
    ? "validation-clear"
    : "validation-unavailable";
}
