import type { ContextApplyDto } from "@bindings/ContextApplyDto";
import type { ContextDetailDto } from "@bindings/ContextDetailDto";
import type { ContextFieldDto } from "@bindings/ContextFieldDto";
import type { ContextHistoryDto } from "@bindings/ContextHistoryDto";
import type { ContextLinksDto } from "@bindings/ContextLinksDto";
import type { ContextReferenceDto } from "@bindings/ContextReferenceDto";
import type { ContextRelationDto } from "@bindings/ContextRelationDto";
import type { ContextSubjectArgs } from "@bindings/ContextSubjectArgs";
import type { ContextSuggestionDto } from "@bindings/ContextSuggestionDto";
import type { EntryCollectionDto } from "@bindings/EntryCollectionDto";
import type { EntryIdDto } from "@bindings/EntryIdDto";
import type { EntrySummaryDto } from "@bindings/EntrySummaryDto";
import type { FileSubjectDto } from "@bindings/FileSubjectDto";
import { check, checkEntry, checkSubject, clusterReply, isText, nullableString } from "./cluster-commands";
import type { ContextCommands } from "./transport";

type Operation = "detail" | "links" | "apply" | "set_current" | "undo" | "redo" | "suggest_name";

const fields: ContextFieldDto[] = ["context", "name", "server", "user", "namespace", "current"];

function entrySummary(row: EntrySummaryDto, subject: FileSubjectDto, kind: EntryIdDto["kind"], original?: EntryIdDto) {
  checkEntry(row.id, subject, false, original, kind);
  check(row.index === row.id.index && (row.nameState === "present" ? isText(row.name) :
    row.name === null && ["missing", "invalid-type", "invalid-entry"].includes(row.nameState)));
}

function collection(value: EntryCollectionDto, subject: FileSubjectDto, kind: "cluster" | "user") {
  if (value.kind === "available") {
    check(Array.isArray(value.rows));
    value.rows.forEach((row) => entrySummary(row, subject, kind));
  } else {
    check(value.kind === "unavailable" &&
      ["invalid-syntax", "non-mapping-root", "wrong-collection-type"].includes(value.reason));
  }
}

function reference(value: ContextReferenceDto, subject: FileSubjectDto, kind: EntryIdDto["kind"]) {
  check(nullableString(value.name));
  if (value.state.kind === "resolved") {
    check(isText(value.name) && value.name.length > 0);
    checkEntry(value.state.entry, subject, false, undefined, kind);
  } else {
    check(["missing", "ambiguous", "unavailable"].includes(value.state.kind) && !("entry" in value.state));
  }
}

function relation(value: ContextRelationDto, subject: FileSubjectDto, original?: EntryIdDto) {
  entrySummary(value.entry, subject, "context", original);
  reference(value.server, subject, "cluster");
  reference(value.user, subject, "user");
  check(nullableString(value.namespace) && Array.isArray(value.findings) &&
    value.findings.every((item) => fields.includes(item.field) && isText(item.code)));
}

function editResult(value: ContextApplyDto, subject: FileSubjectDto, original?: EntryIdDto) {
  if (value.kind === "applied") {
    checkEntry(value.entry, subject, value.changed, original, "context");
  } else {
    check(value.kind === "refused" && fields.includes(value.field) && isText(value.message) &&
      ["unavailable", "required", "duplicate", "invalid"].includes(value.reason));
  }
}

export function contextCommands(send: (command: Operation, args: Record<string, unknown>) => Promise<unknown>): ContextCommands {
  function history(command: "undo" | "redo", args: ContextSubjectArgs) {
    return clusterReply<ContextHistoryDto>(() => send(command, args), (reply) => {
      checkSubject(reply.subject, args.subject, reply.changed);
      check(typeof reply.canUndo === "boolean" && typeof reply.canRedo === "boolean");
    });
  }

  return {
    detail: (args) => clusterReply<ContextDetailDto>(() => send("detail", args), (reply) => {
      checkSubject(reply.subject, args.subject, false);
      relation(reply.relation, args.subject, args.entry);
      check([reply.editable, reply.canSetCurrent, reply.namespaceAvailable].every((value) => typeof value === "boolean"));
    }),
    links: (args) => clusterReply<ContextLinksDto>(() => send("links", args), (reply) => {
      checkSubject(reply.subject, args.subject, false);
      collection(reply.servers, args.subject, "cluster");
      collection(reply.users, args.subject, "user");
      if (reply.contexts !== null) {
        check(Array.isArray(reply.contexts));
        reply.contexts.forEach((row) => relation(row, args.subject));
      }
      reference(reply.current, args.subject, "context");
    }),
    apply: (args) => clusterReply<ContextApplyDto>(() => send("apply", args), (reply) => {
      editResult(reply, args.subject, args.target.kind === "existing" ? args.target.entry : undefined);
    }),
    setCurrent: (args) => clusterReply<ContextApplyDto>(() => send("set_current", args), (reply) => {
      editResult(reply, args.subject, args.entry);
    }),
    undo: (args) => history("undo", args),
    redo: (args) => history("redo", args),
    suggestName: (args) => clusterReply<ContextSuggestionDto>(() => send("suggest_name", args), (reply) => {
      checkSubject(reply.subject, args.subject, false);
      check(isText(reply.name) && reply.name.length > 0);
    }),
  };
}
