import { titles } from "../users/draft";
import { useRef } from "react";
import { Dialog, DialogContent } from "@/components/ui/dialog";
import { useUiTexts } from "@/i18n/ui-text-context";
import type { UiTextKey } from "@/i18n/ui-texts";
import { FileButton, Header } from "../files/FileDialogParts";
import { focusWithoutHelp } from "../focus";
import { guardEscape } from "../workspace-commands";
import type { ClusterClient, Prompt } from "./cluster-client";
import { fields, title } from "./draft";

export function ClusterNotice({ label, failure, dismiss }: {
  label: UiTextKey; failure?: string; dismiss: () => void;
}) {
  const texts = useUiTexts();
  return <div role="alert" className="file-notice">
    <div><strong>{texts.label(label)}</strong>{failure ?? texts.help(label)}</div>
    <FileButton label="action-close" onClick={dismiss} />
  </div>;
}

export function ClusterDialog({ client, prompt, onOpen, onClose }: {
  client: ClusterClient; prompt: Prompt; onOpen: () => void; onClose: (event: Event) => void;
}) {
  const texts = useUiTexts();
  const panel = useRef<HTMLDivElement>(null);
  const review = prompt.kind !== "leave";
  const label = prompt.kind === "user" && prompt.preset ? "user-exec-preset-review" : review ? "cluster-review" : "cluster-leave";
  const cancel = () => client.decide(false);

  return <Dialog open onOpenChange={(open) => { if (!open) cancel(); }}>
    <DialogContent ref={panel} className="workspace-overlay file-dialog web-dialog cluster-dialog"
      overlayClassName="workspace-dialog-scrim web-scrim" lang={texts.language}
      onEscapeKeyDown={guardEscape} onCloseAutoFocus={onClose}
      onOpenAutoFocus={(event) => {
        event.preventDefault();
        onOpen();
        focusWithoutHelp(panel.current?.querySelector<HTMLElement>("[data-first]"));
      }}>
      <Header title={texts.label(label)} description={texts.help(label)} icon="warning"
        client={{ cancel, getSnapshot: () => ({ busy: false }) }} />
      <div className="file-dialog-body">
        {prompt.kind === "user" && <>
          {prompt.preset && <pre className="user-preview">{prompt.preset.maskedYaml}</pre>}
          {prompt.effects?.map(({ field, row }, index) => <p key={index}>
            {texts.label(titles[field])}{row !== null && " · " + (row + 1)}
          </p>)}
        </>}
        {prompt.kind === "review" && prompt.effects.map((field) => {
          const key = (Object.keys(fields) as (keyof typeof fields)[]).find((key) => fields[key] === field);
          const replace = key && prompt.draft[key].kind === "set";
          const message = field === "insecure-skip-tls-verify" ? "cluster-disable-skip"
            : replace ? "cluster-replace-protected"
            : field === "certificate-authority" ? "cluster-clear-path"
            : field === "certificate-authority-data" ? "cluster-clear-data" : "cluster-clear-protected";
          return <p key={field}>{texts.label(message, { field: texts.label(title(field)) })}</p>;
        })}
      </div>
      <footer className="file-footer">
        <span />
        <FileButton label={review ? "cluster-cancel" : "cluster-stay"} onClick={cancel} focus />
        <FileButton label={review ? "cluster-confirm" : "cluster-discard"} onClick={() => client.decide(true)} primary />
      </footer>
    </DialogContent>
  </Dialog>;
}
