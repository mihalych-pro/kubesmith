import { useEffect, useState } from "react";
import type { FilePreviewDto } from "@bindings/FilePreviewDto";
import type { FileClient, Review } from "./file-client";
import { FileButton, Footer, Header } from "./FileDialogParts";
import { WorkspaceHelp } from "@/app/WorkspaceHelp";
import { WorkspaceIcon } from "@/app/WorkspaceIcon";
import { classNotices, collectionNames } from "@/app/workspace-text";
import { Input } from "@/components/ui/input";
import { useUiTexts } from "@/i18n/ui-text-context";

function Summary({ file }: { file: FilePreviewDto }) {
  const texts = useUiTexts();
  const { counts, diagnostics, syntaxError } = file;
  const valid = file.class.kind === "kubeconfig" && diagnostics?.errors === 0 && !syntaxError;
  const syntax = syntaxError ?? (file.class.kind === "yaml-error" ? file.class.error : null);
  return (
    <li className="file-summary">
      <span className="file-dialog-icon"><WorkspaceIcon name="file" /></span>
      <div>
        <strong><bdi>{file.name}</bdi></strong>
        <bdi>{file.path}</bdi>
      </div>
      <div className="file-summary-badges">
        {valid && <span className="file-ok"><WorkspaceIcon name="check" />{texts.label("file-review-valid")}</span>}
        {classNotices(file.class).map((key) => <span key={key}>{texts.label(key)}</span>)}
        {syntax?.kind === "syntax" && <span>{texts.label("file-review-syntax", { line: syntax.line, column: syntax.column })}</span>}
        {!!diagnostics?.errors && <span>{texts.label("count-errors", { count: diagnostics.errors })}</span>}
        {!!diagnostics?.warnings && <span>{texts.label("count-warnings", { count: diagnostics.warnings })}</span>}
        {counts && <span>{(["clusters", "users", "contexts"] as const).map((key) =>
          texts.label(collectionNames[key], { count: counts[key] ?? texts.label("unavailable") })).join(" · ")}</span>}
      </div>
    </li>
  );
}

const choices = [
  { kind: "original", icon: "file" },
  { kind: "memory", icon: "servers" },
  { kind: "copy", icon: "folder" },
] as const;
type Choice = typeof choices[number]["kind"];

export function FileReview({ review, client, readOnly, stale }: {
  review: Review;
  client: FileClient;
  readOnly: boolean;
  stale: boolean;
}) {
  const texts = useUiTexts();
  const { busy, plan, unix } = client.getSnapshot();
  const [choice, setChoice] = useState<Choice>("original");
  const [names, setNames] = useState<Array<string | null>>(() => review.files.map(() => null));
  const folder = review.folder;
  const copy = choice === "copy";
  const current = plan?.names === names ? plan : null;

  useEffect(() => {
    if (!copy || !folder || busy || stale || readOnly || current) return;
    const timer = setTimeout(() => {
      client.submit({ kind: "plan-copies", review: review.review, folder: folder.handle, names });
    }, 200);
    return () => clearTimeout(timer);
  }, [busy, client, copy, current, folder, names, readOnly, review, stale]);

  function commit() {
    if (!copy) client.submit({ kind: choice, review: review.review });
    else if (current) client.submit({ kind: "copy", review: review.review, plan: current.plan });
  }

  return (
    <>
      <Header client={client} icon="filePlus"
        title={review.files.length === 1 ? texts.label("file-review-title", { name: review.files[0].name }) : texts.label("file-review-batch")}
        description={texts.label(review.dropped ? "file-review-drop" : "file-action-open-file")} />
      <div className="file-dialog-body">
        <ul className="file-summaries">{review.files.map((file, index) => <Summary key={index} file={file} />)}</ul>
        <fieldset>
          <legend data-first tabIndex={-1}>{texts.label("file-storage-question")}</legend>
          {choices.map(({ kind, icon }) => {
            if (readOnly && kind === "copy") return null;
            const key = `file-storage-${kind}` as const;
            return (
              <div key={kind} className="file-choice" data-selected={choice === kind}>
                <WorkspaceHelp content={texts.help(key)}>
                  <label>
                    <input type="radio" name="storage" checked={choice === kind} aria-label={texts.label(key)}
                      onChange={() => setChoice(kind)} />
                    <span>
                      <strong><WorkspaceIcon name={icon} />{texts.label(key)}</strong>
                      <small>{texts.help(key)}</small>
                    </span>
                  </label>
                </WorkspaceHelp>
                {kind === "copy" && copy && (
                  <div className="file-destinations">
                    <FileButton label="file-action-browse" icon="folder" disabled={busy}
                      onClick={() => client.submit({ kind: "copy-folder", review: review.review })}>
                      <bdi>{folder?.paths[0] ?? texts.label("file-storage-folder")}</bdi>
                      <WorkspaceIcon name="down" />
                    </FileButton>
                    {review.files.map((file, index) => {
                      const suggestion = current?.destinations[index];
                      const path = suggestion?.kind === "destination" ? suggestion.path : null;
                      const proposed = path?.split(unix ? "/" : /[/\\]/).at(-1);
                      return (
                        <div key={index} className="file-copy-name">
                          {review.files.length > 1 && <bdi>{file.path}</bdi>}
                          <WorkspaceHelp content={texts.help("file-storage-name")}>
                            <Input aria-label={[texts.label("file-storage-name"), review.files.length > 1 && file.name].filter(Boolean).join(" ")}
                              value={proposed ?? names[index] ?? file.name}
                              onChange={(event) => {
                                const value = event.target.value;
                                setNames(names.map((name, i) => i !== index ? name : value === file.name ? null : value));
                              }} />
                          </WorkspaceHelp>
                          {suggestion?.kind === "destination" && (
                            <>
                              {suggestion.renamed && <p className="file-warning"><WorkspaceIcon name="warning" />{texts.help("file-storage-collision")}</p>}
                              <p className="file-exact-path">{texts.label("file-storage-destination")} · <bdi>{path}</bdi></p>
                            </>
                          )}
                          {suggestion?.kind === "failed" && <p role="alert">{suggestion.message}</p>}
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>
            );
          })}
        </fieldset>
        {readOnly && <p>{texts.help("file-storage-read-only")}</p>}
      </div>
      <Footer client={client} note={unix && copy && <><WorkspaceIcon name="key" />{texts.label("file-storage-permissions")}</>}>
        <FileButton primary icon={copy ? "folder" : "file"} label={copy ? "file-action-copy" : "file-action-open"}
          disabled={busy || stale || (copy && (readOnly || !current?.destinations.some((item) => item.kind === "destination")))}
          onClick={commit} />
      </Footer>
    </>
  );
}
