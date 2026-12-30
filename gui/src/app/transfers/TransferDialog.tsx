import type { DocumentIdDto } from "@bindings/DocumentIdDto";
import type { BrowserStorage } from "@bindings/BrowserStorage";
import { SharedWarning } from "./ServerCatalog";
import { StorageReview } from "./StorageReview";
import { useId, useLayoutEffect, useRef, useState } from "react";
import { Checkbox } from "radix-ui";
import type { BrowserDownloadReview } from "@bindings/BrowserDownloadReview";
import { TransportError, type BrowserTransfers } from "@/transport/transport";
import { FileButton, Footer, Header } from "@/app/files/FileDialogParts";
import { focusWithoutHelp } from "@/app/focus";
import { TransferFrame } from "./TransferFrame";
import { WorkspaceIcon } from "@/app/WorkspaceIcon";
import { WorkspaceHelp } from "@/app/WorkspaceHelp";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { useUiTexts } from "@/i18n/ui-text-context";
import type { Prompt, Outcome } from "./use-browser-transfers";

export function TransferNotice({ results, dismiss, catalog, browserOnly }: { browserOnly?: boolean; catalog?: BrowserStorage; results: Outcome[]; dismiss: () => void }) {
  const texts = useUiTexts();
  return (
    <>
      <div className="web-banner">
        <WorkspaceIcon name="problems" />
        {browserOnly ? <p><strong>{texts.label("browser-offline")}</strong> · {texts.help("browser-offline")}</p>
          : <p><strong>{texts.label("web-shared")}</strong> · <SharedWarning catalog={catalog} /> {texts.help("web-upload-title")}</p>}
      </div>
      {results.length > 0 && (
        <div role="status" className="file-notice">
          <div>{results.map(({ name, message }, index) => (
            <p key={index}>{name && <><bdi>{name}</bdi> · </>}{message}</p>
          ))}</div>
          <WorkspaceHelp content={texts.help("action-close")}>
            <Button size="icon-sm" variant="outline" className="workspace-action" onClick={dismiss} aria-label={texts.label("action-close")}>
              <WorkspaceIcon name="close" />
            </Button>
          </WorkspaceHelp>
        </div>
      )}
    </>
  );
}

type TransferProps = {
  browserOnly?: boolean;
  transfers: BrowserTransfers;
  prompt: Prompt;
  catalog?: BrowserStorage;
  location?: string;
  ready: boolean;
  refresh: () => void;
  close: (results?: Outcome[]) => void;
  onOpened: (id: DocumentIdDto) => void;
  onOpen: () => void;
  onClose: (event: Event) => void;
};

export function TransferDialog(props: TransferProps) {
  const { prompt } = props;
  if (prompt.kind === "upload" || prompt.kind === "save") {
    return <StorageReview {...props} prompt={prompt} />;
  }
  return <ExistingFile {...props} prompt={prompt} />;
}

function ExistingFile({ browserOnly, transfers, prompt, catalog, location, ready, refresh, close, onOpened, onOpen, onClose }: TransferProps & {
  prompt: Exclude<Prompt, { kind: "upload" | "save" }>;
}) {
  const texts = useUiTexts();
  const panel = useRef<HTMLDivElement>(null);
  const request = useRef<AbortController | null>(null);
  const [fileId, setFileId] = useState(prompt.kind === "open" ? prompt.fileId : undefined);
  const file = catalog?.files.find((item) => item.id === fileId);
  const name = prompt.kind === "open" ? file?.name ?? "" : prompt.document.displayName;
  const [filename, setFilename] = useState(name);
  const [redacted, setRedacted] = useState(false);
  const [review, setReview] = useState<BrowserDownloadReview | null>(null);
  const [busy, setBusy] = useState(false);
  const caption = useId();
  const title = prompt.kind === "open" ? "web-server-open-title" : prompt.kind === "download"
    ? "web-download-title" : browserOnly ? "browser-remove-title" : "web-remove-title";
  const remove = browserOnly ? "browser-remove-confirm" : "web-remove-confirm";
  const description = browserOnly && prompt.kind === "download" ? texts.label("browser-download-warning")
    : texts.help(!browserOnly && prompt.kind === "remove" && (location || !prompt.document.needsDestination)
      ? "web-remove-saved" : title);
  const client = {
    getSnapshot: () => ({ busy }),
    cancel: () => { if (!request.current) close(); },
  };

  useLayoutEffect(() => () => request.current?.abort(), []);
  useLayoutEffect(() => {
    if (review) {
      panel.current?.querySelector(".web-errors")?.scrollIntoView({ block: "nearest" });
      focusWithoutHelp(panel.current?.parentElement?.querySelector<HTMLElement>("[data-first]"));
    }
  }, [review]);

  function failure(error: unknown) {
    if (error instanceof TransportError) return error.error.message;
    if (browserOnly || prompt.kind === "download") return texts.label("file-error-action");
    return [texts.label("web-uncertain"), texts.help("web-uncertain")].join(" · ");
  }

  async function submit() {
    if (request.current || !ready) return;
    request.current = new AbortController();
    const { signal } = request.current;
    setBusy(true);
    const results: Outcome[] = [];
    try {
      if (prompt.kind === "open") {
        if (file) {
          const id = await transfers.open({ workspaceId: prompt.workspaceId, fileId: file.id, acknowledgeShared: true }, signal);
          if (!signal.aborted) onOpened(id);
        }
      } else {
        const { id: documentId, revision } = prompt.document;
        if (prompt.kind === "remove") {
          await transfers.remove({ documentId, revision, confirmForEveryone: true }, signal);
        } else {
          const next = await transfers.download({
            documentId, revision, filename, mode: redacted ? "redacted" : "full", acknowledgement: review,
          }, signal);
          if (signal.aborted) return;
          if (next) {
            request.current = null;
            setBusy(false);
            setReview(next);
            return;
          }
        }
      }
    } catch (error) {
      results.push({ name, message: failure(error) });
    }
    if (!signal.aborted) {
      close(results);
      if (prompt.kind !== "download" || results.length) refresh();
    }
  }

  return (
    <TransferFrame prompt={prompt} cancel={client.cancel} onOpen={onOpen} onClose={onClose}>
      <Header client={client} icon={prompt.kind === "open" ? "folder" : prompt.kind} title={texts.label(title, { name })}
        description={description} />
      <div className="file-dialog-body" ref={panel}>
        {prompt.kind === "open" && <>
          <div className="web-warning"><WorkspaceIcon name="warning" /><span><SharedWarning catalog={catalog} /> {texts.help("web-upload-title")}</span></div>
          {catalog?.files.length ? (
            <WorkspaceHelp content={texts.help("web-server-open")}>
              <select aria-label={texts.label("web-server-open")} disabled={busy} value={file?.id ?? ""}
                onChange={(event) => setFileId(event.target.value)}>
                <option value="" disabled>{texts.label("web-server-open")}</option>
                {catalog.folders.map((folder) => <optgroup key={folder.id} label={folder.label}>
                  {catalog.files.filter((item) => item.folderId === folder.id).map((item) =>
                    <option key={item.id} value={item.id}>{folder.label} · {item.name}</option>)}
                </optgroup>)}
              </select>
            </WorkspaceHelp>
          ) : <p>{texts.label(catalog ? "web-server-empty" : "web-catalog-failed")}</p>}
        </>}
        {prompt.kind === "remove" && <>
          {location && <bdi>{location}</bdi>}
          <div className="web-warning"><WorkspaceIcon name="warning" />{texts.help(remove)}</div>
        </>}
        {prompt.kind === "download" && <>
          <label>
            {texts.label("web-filename")}
            <span className="web-filename">
              <WorkspaceHelp content={texts.help("web-filename")}>
                <Input data-first={!review || undefined} aria-label={texts.label("web-filename")}
                  autoComplete="off" spellCheck={false} value={filename} disabled={busy}
                  onChange={(event) => { setFilename(event.target.value); setReview(null); }} />
              </WorkspaceHelp>
              <span>{texts.label("web-format")}</span>
            </span>
          </label>
          <div className="web-validation">
            <strong>
              <WorkspaceIcon name={prompt.document.diagnostics.errors ? "error" : prompt.document.diagnostics.warnings ? "warning" : "check"} />
              {texts.label("web-validation")}
            </strong>
            <p>{texts.help(browserOnly ? "browser-validation" : "web-validation")}</p>
            <p>
              <span>{texts.label("count-errors", { count: prompt.document.diagnostics.errors })}</span>
              <span>{texts.label("count-warnings", { count: prompt.document.diagnostics.warnings })}</span>
            </p>
          </div>
          {review && <div role="alert" className="web-errors">
            <WorkspaceIcon name="error" />
            <span>{texts.label("count-errors", { count: review.errorCount })} · {texts.help("web-confirm-errors")}</span>
          </div>}
          <label className="web-mask">
            <WorkspaceHelp content={texts.help("web-mask")}>
              <Checkbox.Root checked={redacted} disabled={busy} aria-labelledby={caption}
                onCheckedChange={(checked) => { setReview(null); setRedacted(checked === true); }}>
                <Checkbox.Indicator>✓</Checkbox.Indicator>
              </Checkbox.Root>
            </WorkspaceHelp>
            <span><span id={caption}>{texts.label("web-mask")}</span><small>{texts.help("web-mask")}</small></span>
          </label>
        </>}
        {!ready && <p role="alert">{texts.label("workspace-stale")}</p>}
      </div>
      {prompt.kind === "download" && (
        <div className="web-warning"><WorkspaceIcon name="key" />{texts.label("web-plaintext")}</div>
      )}
      <Footer client={client} focusCancel={prompt.kind !== "download" || !!review}
        note={prompt.kind === "download" && texts.help(browserOnly ? "browser-download-warning" : "web-plaintext")}>
        <FileButton primary icon={prompt.kind === "open" ? "folder" : prompt.kind}
          label={prompt.kind === "open" ? "web-server-open" : prompt.kind === "remove" ? remove : review ? "web-confirm-errors" : `web-${prompt.kind}`}
          count={review?.errorCount} disabled={busy || !ready || (prompt.kind === "download" && !filename.trim()) || (prompt.kind === "open" && !file)} onClick={() => void submit()} />
      </Footer>
    </TransferFrame>
  );
}
