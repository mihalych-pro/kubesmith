import type { ClusterApplyDto } from "@bindings/ClusterApplyDto";
import type { ClusterDetailDto } from "@bindings/ClusterDetailDto";
import type { ClusterFieldDto } from "@bindings/ClusterFieldDto";
import type { ClusterHistoryArgs } from "@bindings/ClusterHistoryArgs";
import type { ClusterHistoryDto } from "@bindings/ClusterHistoryDto";
import type { ClusterValue } from "@bindings/ClusterValue";
import type { EntryIdDto } from "@bindings/EntryIdDto";
import type { FileSubjectDto } from "@bindings/FileSubjectDto";
import { ClusterInterrupted, ClusterTooLarge, TransportError, isAppError, type ClusterCommands } from "./transport";

const fields: ClusterFieldDto[] = [
  "cluster", "name", "server", "tls-server-name", "insecure-skip-tls-verify", "certificate-authority",
  "certificate-authority-data", "proxy-url", "disable-compression",
];

export function check(condition: unknown): asserts condition {
  if (!condition) throw new ClusterInterrupted();
}

export function checkSubject(actual: FileSubjectDto, expected: FileSubjectDto, changed: boolean) {
  check(actual.id.workspaceId === expected.id.workspaceId && actual.id.sequence === expected.id.sequence &&
    typeof changed === "boolean" &&
    actual.revision === (changed ? String(BigInt(expected.revision) + 1n) : expected.revision));
}

export function checkEntry(entry: EntryIdDto, subject: FileSubjectDto, changed: boolean, original?: EntryIdDto, kind: EntryIdDto["kind"] = "cluster") {
  checkSubject({ id: entry.documentId, revision: entry.revision }, subject, changed);
  check(entry.kind === kind && entry.workspaceId === subject.id.workspaceId &&
    Number.isSafeInteger(entry.index) && entry.index >= 0 && (!original || original.index === entry.index));
}

export function isText(value: unknown) {
  return typeof value === "string";
}

export function nullableString(value: unknown) {
  return value === null || isText(value);
}

export function checkValue<T>(item: ClusterValue<T>, valid: (value: T) => boolean) {
  check(item.kind === "present" ? valid(item.value) :
    ["absent", "invalid", "protected"].includes(item.kind) && !("value" in item));
}

function checkDetail(detail: ClusterDetailDto) {
  for (const value of [detail.name, detail.server, detail.tlsServerName, detail.proxyUrl, detail.certificateAuthority]) {
    checkValue(value, isText);
  }
  for (const value of [detail.server, detail.proxyUrl]) {
    check(value.kind !== "present" || !/[?#@]/.test(value.value));
  }
  for (const value of [detail.insecureSkipTlsVerify, detail.disableCompression]) {
    checkValue(value, (flag) => typeof flag === "boolean");
  }
  checkValue(detail.certificateAuthorityData, (cert) => Number.isSafeInteger(cert.count) && cert.count > 0 &&
    nullableString(cert.commonName) && isText(cert.notBefore) && isText(cert.notAfter) && typeof cert.expired === "boolean");
  check(typeof detail.ambiguous === "boolean" && typeof detail.serverQueryOrFragment === "boolean" &&
    typeof detail.proxyQueryOrFragment === "boolean");
  for (const items of [detail.contexts, detail.extensions]) {
    check(items === null || (Array.isArray(items) && items.every(nullableString)));
  }
  check(Array.isArray(detail.extraKeys) && detail.extraKeys.every(isText));
  check(Array.isArray(detail.diagnostics) && detail.diagnostics.every((item) =>
    fields.includes(item.field) && Array.isArray(item.related) && item.related.every((field) => fields.includes(field)) &&
    ["error", "warning", "info"].includes(item.severity) && isText(item.code) && isText(item.message)));
}

// Do not retain response bodies or platform errors on protocol failure.
export async function clusterReply<T>(request: () => Promise<unknown>, validate: (value: T) => void): Promise<T> {
  try {
    const reply = await request() as T;
    validate(reply);
    return reply;
  } catch (error) {
    if (error instanceof TransportError || error instanceof ClusterTooLarge) throw error;
    if (isAppError(error) && Object.keys(error).length === 2) throw new TransportError({ kind: error.kind, message: error.message });
    throw new ClusterInterrupted();
  }
}

export function clusterCommands(send: (command: keyof ClusterCommands, args: Record<string, unknown>) => Promise<unknown>): ClusterCommands {
  function history(command: "undo" | "redo", args: ClusterHistoryArgs) {
    return clusterReply<ClusterHistoryDto>(() => send(command, args), (reply) => {
      checkSubject(reply.subject, args.subject, reply.changed);
      check(typeof reply.canUndo === "boolean" && typeof reply.canRedo === "boolean");
    });
  }

  return {
    detail: (args) => clusterReply<ClusterDetailDto>(() => send("detail", args), (reply) => {
      checkEntry(reply.entry, args.subject, false, args.entry);
      checkDetail(reply);
    }),
    apply: (args) => clusterReply<ClusterApplyDto>(() => send("apply", args), (reply) => {
      if (reply.kind === "applied") {
        checkEntry(reply.entry, args.subject, reply.changed, args.target.kind === "existing" ? args.target.entry : undefined);
      } else if (reply.kind === "review") {
        const { ticket, effects } = reply.confirmation;
        check(isText(ticket) && ticket.length && Array.isArray(effects) && effects.length &&
          effects.every((field) => fields.includes(field)));
      } else {
        check(reply.kind === "refused" && fields.includes(reply.field) && isText(reply.message) &&
          ["unavailable", "required", "duplicate", "invalid", "conflict", "too-large"].includes(reply.reason));
      }
    }),
    undo: (args) => history("undo", args),
    redo: (args) => history("redo", args),
  };
}
