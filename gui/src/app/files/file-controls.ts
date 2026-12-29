import type { DocumentSummaryDto } from "@bindings/DocumentSummaryDto";
import type { SourceSummaryDto } from "@bindings/SourceSummaryDto";
import type { FileClient } from "@/app/files/file-client";
import { addActions, documentCommands, transferCommands } from "@/app/workspace-commands";
import type { UiTextKey } from "@/i18n/ui-texts";

export type Control = {
  label: UiTextKey;
  icon: (typeof transferCommands | typeof documentCommands | typeof addActions)[number]["icon"];
  blocked?: UiTextKey;
  run: () => void;
};

export function fileControls(client: FileClient, document: DocumentSummaryDto | undefined,
  source: SourceSummaryDto | undefined, readOnly: boolean, busy: boolean) {
  const wait = busy ? "file-error-busy" : undefined;
  const add = addActions.map(({ label, icon }): Control => ({
    icon, label: `file-${label}`, blocked: wait,
    run() {
      switch (label) {
        case "action-open-file": client.submit({ kind: "open-files" }); break;
        case "action-open-folder": client.submit({ kind: "add-folder" }); break;
        case "action-paste-yaml": client.input("paste"); break;
        case "action-new-kubeconfig": client.input("new"); break;
      }
    },
  }));
  const actions: Control[] = [];
  if (document) {
    const subject = { id: document.id, revision: document.revision };
    const refusal = readOnly ? "file-storage-read-only" : document.syntaxError ? "file-invalid-yaml" : undefined;
    for (const command of documentCommands) {
      const { label } = command;
      if (label === "file-action-reopen") continue;
      const reading = label === "file-action-reload" || label === "file-action-compare";
      if (reading && document.needsDestination) continue;
      actions.push({
        ...command,
        blocked: wait ?? (reading || label === "file-action-close" ? undefined : refusal),
        run() {
          switch (label) {
            case "file-action-save":
              client.submit(document.needsDestination ? { kind: "save-as", subject } : { kind: "save", subject });
              break;
            case "file-action-save-as": client.submit({ kind: "save-as", subject }); break;
            case "file-action-export": client.submit({ kind: "export", subject }); break;
            case "file-action-close": client.submit({ kind: "close", subject }); break;
            case "file-action-compare": client.submit({ kind: "compare", subject }); break;
            case "file-action-reload": client.submit({ kind: "reload", subject }); break;
          }
        },
      });
    }
  } else if (source) {
    actions.push({
      label: "file-action-reopen", icon: "file",
      blocked: wait ?? (source.loadState.kind === "pending" ? "load-pending" : undefined),
      run() { client.submit({ kind: "reopen", source: source.id }); },
    });
  }
  return { add, actions };
}
