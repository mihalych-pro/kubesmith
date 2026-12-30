import type { YamlSubjectArgs } from "@bindings/YamlSubjectArgs";
import type { YamlViewDto } from "@bindings/YamlViewDto";
import type { YamlProblemsDto } from "@bindings/YamlProblemsDto";
import type { YamlReviewDto } from "@bindings/YamlReviewDto";
import type { YamlAppliedDto } from "@bindings/YamlAppliedDto";
import type { YamlHistoryDto } from "@bindings/YamlHistoryDto";
import { check, checkSubject, clusterReply, isText } from "./cluster-commands";
import type { YamlCommands } from "./transport";

type Operation = "view" | "problems" | "review" | "apply" | "quick_fix" | "undo" | "redo";
function problem(value: unknown) { const item = value as Record<string, unknown>; check(isText(item.revision) && isText(item.severity) && isText(item.code) && isText(item.message) && isText(item.field)); }
export function yamlCommands(send: (command: Operation, args: Record<string, unknown>) => Promise<unknown>): YamlCommands {
  const history = (command: "undo" | "redo", args: YamlSubjectArgs) =>
    clusterReply<YamlHistoryDto>(() => send(command, args), (reply) => {
      // The subject identifies the request. The separate revision identifies the result.
      checkSubject(reply.subject, args.subject, false);
      check(typeof reply.changed === "boolean");
      checkSubject({ id: reply.subject.id, revision: reply.revision }, args.subject, reply.changed);
    });
  return {
    view: (args) => clusterReply<YamlViewDto>(() => send("view",args), reply => { checkSubject(reply.subject,args.subject,false); check(isText(reply.text)); check(reply.syntaxLine === null || Number.isInteger(reply.syntaxLine)); check(reply.syntaxColumn === null || Number.isInteger(reply.syntaxColumn)); check(reply.syntaxMessage === null || isText(reply.syntaxMessage)); }),
    problems: (args) => clusterReply<YamlProblemsDto>(() => send("problems",args), reply => { checkSubject(reply.subject,args.subject,false); check(Array.isArray(reply.problems)); reply.problems.forEach(problem); }),
    review: (args) => clusterReply<YamlReviewDto>(() => send("review",args), reply => { checkSubject(reply.subject,args.subject,false); check(isText(reply.digest) && Number.isInteger(reply.errorCount)); reply.problems.forEach(problem); }),
    apply: (args) => clusterReply<YamlAppliedDto>(() => send("apply",args), reply => { check(isText(reply.revision) && typeof reply.changed === "boolean"); }),
    quickFix: (args) => clusterReply<YamlAppliedDto>(() => send("quick_fix",args), reply => { check(isText(reply.revision) && typeof reply.changed === "boolean"); }),
    undo: (args) => history("undo",args), redo: (args) => history("redo",args),
  };
}
