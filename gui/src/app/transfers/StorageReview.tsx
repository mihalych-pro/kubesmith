import { useLayoutEffect, useRef, useState } from "react";
import type { BrowserStorage } from "@bindings/BrowserStorage";
import type { BrowserStorageReview } from "@bindings/BrowserStorageReview";
import type { DocumentSummaryDto } from "@bindings/DocumentSummaryDto";
import { TransportError, type BrowserTransfers } from "@/transport/transport";
import { FileButton, Footer, Header } from "@/app/files/FileDialogParts";
import { focusWithoutHelp } from "@/app/focus";
import { WorkspaceIcon } from "@/app/WorkspaceIcon";
import { WorkspaceHelp } from "@/app/WorkspaceHelp";
import { Input } from "@/components/ui/input";
import { useUiTexts } from "@/i18n/ui-text-context";
import { TransferFrame } from "./TransferFrame";
import { SharedWarning } from "./ServerCatalog";
import type { StoragePrompt, Outcome } from "./use-browser-transfers";

type Progress = { completed: Outcome[]; document: DocumentSummaryDto; review?: BrowserStorageReview; acknowledged?: boolean };

export function StorageReview({ browserOnly, transfers, prompt, catalog, ready, refresh, close, onOpen, onClose }: {
  browserOnly?: boolean;
  transfers: BrowserTransfers;
  prompt: StoragePrompt;
  catalog?: BrowserStorage;
  ready: boolean;
  refresh: () => void;
  close: (results?: Outcome[]) => void;
  onOpen: () => void;
  onClose: (event: Event) => void;
}) {
  const texts = useUiTexts();
  const body = useRef<HTMLDivElement>(null);
  const request = useRef<AbortController | null>(null);
  const originals = prompt.kind === "upload" ? prompt.selection.names : [prompt.document.displayName];
  const [names, setNames] = useState(originals);
  const [copy, setCopy] = useState(prompt.kind === "save");
  const [folderId, setFolderId] = useState(prompt.kind === "save" ? catalog?.folders[0]?.id : undefined);
  const [folderFocus, setFolderFocus] = useState(false);
  const [stage, setStage] = useState<"commit" | "review" | null>(null);
  const [progress, setProgress] = useState<Progress>();
  const current = progress?.completed.length ?? 0;
  const document = progress?.document ?? (prompt.kind === "save" ? prompt.document : undefined);
  const review = progress?.review;
  const confirmErrors = !!review?.errorCount && !progress?.acknowledged;
  const collision = review?.suggestion;
  const writable = catalog?.writable && catalog.folders.length;
  const folder = catalog?.folders.find(({ id }) => id === folderId);
  const disabled = !ready || !!stage || (copy && (!writable || !folder || names.some((name) => !name.trim())));
  const title = prompt.kind === "save" ? "web-server-save-title" : browserOnly ? "browser-open-title" : "web-upload-title";
  const client = {
    getSnapshot: () => ({ busy: stage === "commit" }),
    cancel: () => {
      if (stage === "commit") return;
      request.current?.abort();
      if (progress && prompt.kind === "upload") {
        finish([...progress.completed, { name: originals[current], message: texts.label("web-storage-failed") }]);
      } else close();
    },
  };

  useLayoutEffect(() => () => request.current?.abort(), []);
  useLayoutEffect(() => {
    if (stage === "review" && (!folder || !writable)) request.current?.abort();
  }, [folder, writable, stage]);
  useLayoutEffect(() => {
    if (copy && prompt.kind === "upload") {
      body.current?.querySelector(".file-choice[data-selected=true]")?.scrollIntoView({ block: "nearest" });
    }
  }, [copy, prompt.kind]);
  useLayoutEffect(() => {
    if (!review) return;
    body.current?.querySelector("[role=alert]")?.scrollIntoView({ block: "nearest" });
    focusWithoutHelp(body.current?.parentElement?.querySelector<HTMLElement>("[data-first]"));
  }, [review, confirmErrors]);

  function finish(results: Outcome[]) {
    for (const name of originals.slice(results.length)) results.push({ name, message: texts.label("work-cancelled") });
    close(results);
    refresh();
  }

  function edit() {
    request.current?.abort();
    request.current = null;
    setStage(null);
    if (progress) setProgress({ completed: progress.completed, document: progress.document });
  }

  async function submit(suggestion?: string) {
    if (request.current || disabled) return;
    if (progress && confirmErrors && collision && !suggestion) {
      setProgress({ ...progress, acknowledged: true });
      return;
    }
    const controller = new AbortController();
    request.current = controller;
    const { signal } = controller;
    const completed = [...(progress?.completed ?? [])];
    if (suggestion) setNames(names.map((name, i) => i === current ? suggestion : name));

    for (let index = current; index < originals.length; index++) {
      const name = originals[index];
      const destination = index === current && suggestion ? suggestion : names[index];
      let admitted = index === current ? document : undefined;
      let uploaded = !!admitted;
      let writing = false;
      try {
        if (!admitted && prompt.kind === "upload") {
          setStage("commit");
          const id = await prompt.selection.upload(index, prompt.workspaceId, signal);
          if (signal.aborted) return;
          uploaded = true;
          if (!copy) {
            completed.push({ name, message: texts.label(browserOnly ? "browser-opened" : "origin-uploaded") });
            continue;
          }
          admitted = await transfers.admitted(id, signal);
          if (signal.aborted) return;
        }
        if (!admitted || !folder) throw new Error();
        const subject = { documentId: admitted.id, revision: admitted.revision };
        const position = { completed: [...completed], document: admitted };
        let decision = index === current && !suggestion ? review : undefined;
        if (!decision) {
          setStage("review");
          setProgress(position);
          decision = await transfers.review({ ...subject, folderId: folder.id, name: destination }, signal);
          if (signal.aborted) return;
          if (decision.suggestion || decision.errorCount) {
            request.current = null;
            setStage(null);
            setProgress({ ...position, review: decision });
            return;
          }
        }
        if (prompt.kind === "save") prompt.onCommit();
        writing = true;
        setStage("commit");
        await transfers.save({ ...subject, reviewId: decision.reviewId, replace: !!decision.suggestion,
          acknowledgedErrors: decision.errorCount || null }, signal);
        if (signal.aborted) return;
        completed.push({ name, message: texts.label("web-saved", { folder: folder.label, name: destination }) });
      } catch (error) {
        if (signal.aborted) return;
        const uncertain = !browserOnly && !(error instanceof TransportError) && (!uploaded || writing);
        const reason = error instanceof TransportError ? error.error.message : texts.label("file-error-action");
        const message = uncertain ? [texts.label("web-uncertain"), texts.help("web-uncertain")].join(" · ")
          : uploaded ? [texts.label("web-storage-failed"), reason].join(" · ") : reason;
        completed.push({ name, message });
        if (!browserOnly && !(error instanceof TransportError)) break;
      }
    }
    finish(completed);
  }

  const fields = <div className="file-destinations">
    <WorkspaceHelp content={texts.help("file-storage-folder")} forced={folderFocus}>
      <select aria-label={texts.label("file-storage-folder")} value={folder?.id ?? ""} disabled={stage === "commit" || !!progress?.completed.length}
        onFocus={(event) => setFolderFocus(event.target.matches(":focus-visible"))}
        onBlur={() => setFolderFocus(false)}
        onChange={(event) => { edit(); setFolderId(event.target.value); }}>
        {!folder && <option value="" disabled>{texts.label("file-error-folder")}</option>}
        {catalog?.folders.map((item) => <option key={item.id} value={item.id}>{item.label}</option>)}
      </select>
    </WorkspaceHelp>
    {names.map((name, index) => (!progress || index === current) && <div key={index} className="file-copy-name">
      {names.length > 1 && <bdi>{originals[index]}</bdi>}
      <WorkspaceHelp content={texts.help("file-storage-name")}>
        <Input aria-label={[texts.label("file-storage-name"), names.length > 1 && originals[index]].filter(Boolean).join(" ")}
          value={name} disabled={stage === "commit"} autoComplete="off" spellCheck={false}
          onChange={(event) => {
            edit();
            setNames(names.map((value, i) => i === index ? event.target.value : value));
          }} />
      </WorkspaceHelp>
    </div>)}
  </div>;

  return <TransferFrame prompt={prompt} cancel={client.cancel} onOpen={onOpen} onClose={onClose}>
    <Header client={client} icon={prompt.kind} title={texts.label(title)} description={texts.help(title)} />
    <div className="file-dialog-body" ref={body}>
      <ul className="file-summaries">
        {originals.map((name, index) => (!progress || index === current) && (
          <li className="file-summary" key={index}>
            <span className="file-dialog-icon"><WorkspaceIcon name="file" /></span>
            <div><strong><bdi>{name}</bdi></strong></div>
            {document && <div className="file-summary-badges">
              <span>{texts.label("count-errors", { count: document.diagnostics.errors })}</span>
              <span>{texts.label("count-warnings", { count: document.diagnostics.warnings })}</span>
            </div>}
          </li>
        ))}
      </ul>
      {!browserOnly && <div className="web-warning"><WorkspaceIcon name="warning" /><span><SharedWarning catalog={catalog} /></span></div>}
      {!!writable && prompt.kind === "upload" && !progress ? (
        <fieldset disabled={stage === "commit"}>
          <legend>{texts.label("file-storage-question")}</legend>
          {(["web-memory", "file-storage-copy"] as const).map((key) => {
            const disk = key === "file-storage-copy";
            return <div key={key} className="file-choice" data-selected={copy === disk}>
              <WorkspaceHelp content={texts.help(key)}>
                <label>
                  <input type="radio" name="storage" checked={copy === disk} aria-label={texts.label(key)}
                    onChange={() => {
                      if (disk) setFolderId(catalog?.folders[0]?.id);
                      setCopy(disk);
                    }} />
                  <span>
                    <strong><WorkspaceIcon name={disk ? "folder" : "servers"} />{texts.label(key)}</strong>
                    <small>{texts.help(key)}</small>
                  </span>
                </label>
              </WorkspaceHelp>
              {copy && disk && fields}
            </div>;
          })}
        </fieldset>
      ) : copy && fields}
      {confirmErrors && <div role="alert" className="web-errors">
        <WorkspaceIcon name="error" />{texts.label("count-errors", { count: review.errorCount })} · {texts.help("web-confirm-save-errors")}
      </div>}
      {collision && !confirmErrors && <div role="alert" className="web-warning">
        <WorkspaceIcon name="warning" />
        <div>
          <strong>{texts.label("file-storage-collision")}</strong> · <bdi>{folder?.label} · {names[current]}</bdi>
          <p>{texts.help("web-replace")}</p>
        </div>
      </div>}
      {!ready && <p role="alert">{texts.label("workspace-stale")}</p>}
      {copy && !folder && <p role="alert">{texts.help("file-error-folder")}</p>}
    </div>
    <Footer client={client} focusCancel note={stage === "review" ? texts.label("file-result-pending") :
      copy && !review && <><WorkspaceIcon name="key" />{texts.label("file-storage-sensitive")}</>}>
      {collision && !confirmErrors && <FileButton label="web-suggestion" name={collision} disabled={disabled}
        onClick={() => void submit(collision)} />}
      <FileButton primary icon={copy ? "save" : browserOnly ? "file" : "upload"}
        label={browserOnly ? "file-action-open" : confirmErrors ? "web-confirm-save-errors" : collision ? "web-replace" : progress || prompt.kind === "save"
          ? "web-server-save-title" : copy ? "web-upload-save" : "web-upload"}
        count={review?.errorCount} disabled={disabled} onClick={() => void submit()} />
    </Footer>
  </TransferFrame>;
}
