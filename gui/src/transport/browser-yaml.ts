import type { YamlAppliedDto } from "@bindings/YamlAppliedDto";
import type { YamlHistoryDto } from "@bindings/YamlHistoryDto";
import type { YamlProblemsDto } from "@bindings/YamlProblemsDto";
import type { YamlReplacementArgs } from "@bindings/YamlReplacementArgs";
import type { YamlReviewDto } from "@bindings/YamlReviewDto";
import type { YamlSubjectArgs } from "@bindings/YamlSubjectArgs";
import type { YamlViewDto } from "@bindings/YamlViewDto";
import type { YamlCommands } from "./transport";
import type { BrowserLocalFiles } from "./transport";

const digest = (text: string) => `browser:${text.length}:${text.split("\n").length}`;

/** Adapts the shared YAML editor to the in-memory browser document. */
export function createBrowserYamlCommands(files: BrowserLocalFiles): YamlCommands {
  const current = (subject: YamlSubjectArgs["subject"]) => {
    const document = files.current;
    if (!document || document.revision !== Number(subject.revision)) throw new Error("Document revision is stale");
    return document;
  };
  const history = (subject: YamlSubjectArgs["subject"], operation: "undo" | "redo"): YamlHistoryDto => {
    const document = current(subject);
    const next = files[operation](document.revision);
    return { subject: { id: subject.id, revision: String(next.revision) }, revision: String(next.revision), changed: next.revision !== document.revision };
  };
  return {
    view: ({ subject }): Promise<YamlViewDto> => {
      return Promise.resolve().then(() => {
        const document = current(subject);
        return { subject, text: document.text, syntaxLine: null, syntaxColumn: null, syntaxMessage: null };
      });
    },
    problems: ({ subject }): Promise<YamlProblemsDto> => {
      return Promise.resolve().then(() => {
        current(subject);
        return { subject, problems: [] };
      });
    },
    review: ({ subject, text }): Promise<YamlReviewDto> => {
      return Promise.resolve().then(() => {
        current(subject);
        try {
          files.validate(text);
          return { subject, digest: digest(text), errorCount: 0, problems: [] };
        } catch {
          return {
            subject,
            digest: digest(text),
            errorCount: 1,
            problems: [{ revision: subject.revision, severity: "error", code: "invalid-yaml", message: "The document is not valid YAML.", field: "document" }],
          };
        }
      });
    },
    apply: ({ subject, text, reviewDigest }: YamlReplacementArgs): Promise<YamlAppliedDto> => {
      return Promise.resolve().then(() => {
        current(subject);
        if (reviewDigest !== digest(text)) throw new Error("Review is stale");
        const next = files.update(text, Number(subject.revision));
        return { revision: String(next.revision), changed: true };
      });
    },
    quickFix: ({ subject }): Promise<YamlAppliedDto> => {
      return Promise.resolve().then(() => {
        current(subject);
        return { revision: subject.revision, changed: false };
      });
    },
    undo: ({ subject }) => Promise.resolve().then(() => history(subject, "undo")),
    redo: ({ subject }) => Promise.resolve().then(() => history(subject, "redo")),
  };
}
