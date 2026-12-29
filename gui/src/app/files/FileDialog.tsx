import { focusWithoutHelp } from "@/app/focus";
import { useLayoutEffect, useRef, useState } from "react";
import type { DiagnosticCountsDto } from "@bindings/DiagnosticCountsDto";
import type { FileSubjectDto } from "@bindings/FileSubjectDto";
import type { WorkspaceSnapshotDto } from "@bindings/WorkspaceSnapshotDto";
import { guardEscape, isComposing } from "@/app/workspace-commands";
import { scopedKey } from "@/app/workspace-selection";
import { WorkspaceHelp } from "@/app/WorkspaceHelp";
import { Dialog, DialogContent } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { useUiTexts } from "@/i18n/ui-text-context";
import type { UiTextKey } from "@/i18n/ui-texts";
import type { Decision, FileClient, Prompt } from "./file-client";
import { FileButton, Footer, Header } from "./FileDialogParts";
import { FileReview } from "./FileReview";

function MemoryInput({ paste, client, stale }: { paste: boolean; client: FileClient; stale: boolean }) {
  const texts = useUiTexts();
  const [name, setName] = useState("config");
  const [bytes, setBytes] = useState(0);
  const draft = useRef("");
  const title = paste ? "file-action-paste-yaml" : "file-action-new-kubeconfig";
  useLayoutEffect(() => () => { draft.current = ""; }, []);

  function submit() {
    client.submit(paste ? { kind: "paste", name, text: draft.current } : { kind: "new", name });
    draft.current = "";
  }

  return (
    <>
      <Header client={client} title={texts.label(title)} description={texts.help(title)} icon={paste ? "paste" : "filePlus"} />
      <div className="file-dialog-body">
        <label>
          {texts.label("file-name")}
          <WorkspaceHelp content={texts.help("file-name")}>
            <Input data-first={!paste || undefined} value={name} onChange={(event) => setName(event.target.value)} />
          </WorkspaceHelp>
        </label>
        {paste && (
          <>
            <label>
              {texts.label("file-review-yaml")}
              <WorkspaceHelp content={texts.help("file-review-yaml")}>
                <Input type="password" autoComplete="off" spellCheck={false} data-first
                  value={bytes ? "••••••••" : ""}
                  onChange={() => { draft.current = ""; setBytes(0); }}
                  onPaste={(event) => {
                    event.preventDefault();
                    draft.current = event.clipboardData.getData("text/plain");
                    setBytes(new TextEncoder().encode(draft.current).length);
                  }} />
              </WorkspaceHelp>
            </label>
            <p role="status">{texts.label("file-review-bytes", { count: bytes })}</p>
          </>
        )}
      </div>
      <Footer client={client}>
        <FileButton primary label={paste ? "file-action-open" : "file-action-create"}
          disabled={stale || name.length === 0 || (paste && !bytes)} onClick={submit} />
      </Footer>
    </>
  );
}

function decisionKey(prompt: Decision): UiTextKey {
  switch (prompt.kind) {
    case "exit-review": return "file-confirm-exit";
    case "discard": return prompt.reload ? "file-confirm-reload" : "file-confirm-close";
    case "comparison": return prompt.status === "missing" ? "file-confirm-recreate" : "file-confirm-replace";
    default: return "file-confirm-validation";
  }
}

function Confirm({ prompt, snapshot, client, readOnly, stale }: {
  prompt: Decision;
  client: FileClient;
  snapshot: WorkspaceSnapshotDto;
  readOnly: boolean;
  stale: boolean;
}) {
  const texts = useUiTexts();
  const { busy, notice } = client.getSnapshot();
  const key = decisionKey(prompt);
  const find = (ref: FileSubjectDto) => snapshot.documents.find((doc) => scopedKey(doc.id) === scopedKey(ref.id));
  const subjects = prompt.kind === "exit-review" ? prompt.protected : "subject" in prompt ? [prompt.subject] : [];
  const exitSetChanged = prompt.kind === "exit-review" &&
    (snapshot.documents.filter((doc) => doc.dirty || doc.needsDestination).length !== subjects.length ||
      subjects.some((ref) => !(find(ref)?.dirty || find(ref)?.needsDestination)));
  const invalid = stale || exitSetChanged || subjects.some((ref) => find(ref)?.revision !== ref.revision);
  const disabled = busy || invalid;
  const diskWrite = "errors" in prompt || prompt.kind === "comparison";
  const missing = prompt.kind === "comparison" && prompt.status === "missing";
  const answer = prompt.kind === "exit-review" ? "discard-exit" : prompt.kind === "discard" ? "discard" :
    prompt.kind === "comparison" ? missing ? "recreate" : "replace" : "acknowledge";
  const count = (diagnostics: DiagnosticCountsDto) =>
    [texts.label("count-errors", { count: diagnostics.errors }), texts.label("count-warnings", { count: diagnostics.warnings })].join(" · ");

  return (
    <>
      <Header client={client} title={texts.label(key)} description={texts.help(key)} icon="warning" />
      <div className="file-dialog-body">
        {invalid && <p role="alert">{texts.help("file-error-stale")}</p>}
        {readOnly && diskWrite && <p>{texts.help("file-storage-read-only")}</p>}
        {prompt.kind === "exit-review" && <>
          {notice?.error && <p role="alert">{notice.error}</p>}
          <strong>{texts.label("file-confirm-count", { count: subjects.length })}</strong>
        </>}
        {subjects.map((ref) => {
          const doc = find(ref);
          return doc && (!("path" in prompt) || doc.target !== prompt.path) && <p key={scopedKey(ref.id)}><bdi>{doc.target ?? doc.displayName}</bdi></p>;
        })}
        {"path" in prompt && <p>{texts.label("file-storage-destination")} · <bdi>{prompt.path}</bdi></p>}
        {"errors" in prompt && <strong>{texts.label("count-errors", { count: prompt.errors })}</strong>}
        {prompt.kind === "validation" && <p>{texts.help(prompt.export ? "file-action-export" : "file-action-save")}</p>}
        {prompt.kind === "comparison" && <>
          <strong>{texts.label(`file-review-${prompt.status}`)}</strong>
          <p>{texts.label("file-review-document")} · {count(prompt.current)}</p>
          <p>{texts.label("file-review-disk")} · {prompt.inspected ? count(prompt.inspected)
            : texts.label(prompt.syntax ? "file-invalid-yaml" : missing ? "file-review-missing" : "unavailable")}</p>
        </>}
      </div>
      <Footer client={client} focusCancel>
        {prompt.kind === "comparison" && <>
          {find(prompt.subject)?.target && (
            <FileButton label="file-action-reload" disabled={disabled}
              onClick={() => client.submit({ kind: "reload", subject: prompt.subject })} />
          )}
          <FileButton label="file-action-save-as" disabled={disabled || readOnly}
            onClick={() => client.submit({ kind: "save-as", subject: prompt.subject })} />
        </>}
        <FileButton primary label={answer === "acknowledge" ? "file-action-continue" : `file-action-${answer}`}
          disabled={disabled || (diskWrite && readOnly)}
          onClick={() => client.submit({ kind: "resolve", decision: prompt.decision, answer })} />
      </Footer>
    </>
  );
}

export function FileDialog({ client, prompt, snapshot, readOnly, stale, onOpen, onClose }: {
  client: FileClient;
  prompt: Prompt;
  snapshot: WorkspaceSnapshotDto;
  readOnly: boolean;
  stale: boolean;
  onOpen: () => void;
  onClose: (event: Event) => void;
}) {
  const texts = useUiTexts();
  const panel = useRef<HTMLDivElement>(null);
  const previous = useRef(prompt);
  useLayoutEffect(() => {
    // Radix handles the initial focus. Move it again only for a new prompt.
    if (previous.current !== prompt && ("decision" in prompt || prompt.kind !== previous.current.kind)) {
      focusWithoutHelp(panel.current?.querySelector<HTMLElement>("[data-first]"));
    }
    previous.current = prompt;
  }, [prompt]);
  useLayoutEffect(() => {
    // Cancel the dialog even when the field tooltip is above it.
    function escape(event: KeyboardEvent) {
      if (event.key !== "Escape" || isComposing(event) || event.repeat) return;
      event.stopPropagation();
      event.preventDefault();
      client.cancel();
    }
    window.addEventListener("keydown", escape, true);
    return () => window.removeEventListener("keydown", escape, true);
  }, [client]);
  return (
    <Dialog open onOpenChange={(open) => { if (!open) client.cancel(); }}>
      <DialogContent className="workspace-overlay file-dialog" lang={texts.language}
        ref={panel} overlayClassName="workspace-dialog-scrim" onEscapeKeyDown={guardEscape}
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          onOpen();
          focusWithoutHelp(panel.current?.querySelector<HTMLElement>("[data-first]"));
        }} onCloseAutoFocus={onClose}>
        {prompt.kind === "preview" ? (
          <FileReview key={prompt.review} review={prompt} client={client} readOnly={readOnly} stale={stale} />
        ) : "decision" in prompt ? (
          <Confirm client={client} prompt={prompt} snapshot={snapshot} readOnly={readOnly} stale={stale} />
        ) : <MemoryInput client={client} paste={prompt.kind === "paste"} stale={stale} />}
      </DialogContent>
    </Dialog>
  );
}
