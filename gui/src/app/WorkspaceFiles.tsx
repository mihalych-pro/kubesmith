import { useId, type ReactNode } from "react";
import type { DocumentSummaryDto } from "@bindings/DocumentSummaryDto";
import type { FileRowDto } from "@bindings/FileRowDto";
import type { RowIdDto } from "@bindings/RowIdDto";
import type { SourceSummaryDto } from "@bindings/SourceSummaryDto";
import { WorkspaceIcon } from "@/app/WorkspaceIcon";
import { WorkspaceHelp } from "@/app/WorkspaceHelp";
import { rowKey, scopedKey, type groupFiles, type indexRecords } from "@/app/workspace-selection";
import { classNotices, collectionNames, sourceNotices, sourceOrigins, validationText } from "@/app/workspace-text";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { useUiTexts } from "@/i18n/ui-text-context";

type Records = ReturnType<typeof indexRecords>;

const collectionKeys = ["clusters", "users", "contexts"] as const;

function FileRow({ row, source, document, selected, select, location, shared }: {
  row: FileRowDto;
  source: SourceSummaryDto | undefined;
  document: DocumentSummaryDto | undefined;
  location?: string;
  shared?: boolean;
  selected: boolean;
  select: (id: RowIdDto) => void;
}) {
  const texts = useUiTexts();
  const description = useId();
  const origin = source ? sourceOrigins[source.origin] : document && `origin-${document.origin.kind}` as const;
  const notices = source ? sourceNotices(source) : document ? classNotices(document.loadedClass) : [];
  const reason = notices.at(-1);
  const validation = validationText(document);
  const clear = validation === "validation-clear" && notices.length === 0;
  const unavailable = source?.loadState.kind === "unavailable" || document?.syntaxError != null;
  const button = (
    <button
      type="button"
      className="workspace-file"
      data-uploaded={origin === "origin-uploaded" || undefined}
      aria-label={row.displayName}
      aria-describedby={[
        location && `${description}-location`, `${description}-summary`,
        !clear && `${description}-status`, `${description}-details`,
      ].filter(Boolean).join(" ")}
      aria-pressed={selected}
      onClick={() => select(row.id)}
    >
      <WorkspaceIcon name={unavailable ? "unavailableFile" : origin === "origin-uploaded" ? "uploaded" : "file"} className="workspace-file-icon" />
      <span className="workspace-file-content">
        <span className="workspace-file-title">
          <bdi className="workspace-name workspace-file-name">{row.displayName}</bdi>
          {document?.dirty && <span className="workspace-dirty-dot" aria-hidden="true" />}
          {clear && <WorkspaceIcon name="check" className="workspace-file-check" />}
        </span>
        {location && <bdi id={`${description}-location`} className="workspace-file-meta web-location">{location}</bdi>}
        {!clear && (
          <span className="workspace-file-meta workspace-file-labels" id={`${description}-status`}>
            {reason && <span className="workspace-file-badge workspace-file-notice">{texts.label(reason)}</span>}
            {validation !== "validation-clear" && (
              <span className={`workspace-file-badge ${validation}`}>
                {validation === "validation-errors" && <WorkspaceIcon name="error" />}
                {validation === "validation-warnings" && <WorkspaceIcon name="warning" />}
                {texts.label(validation)}
              </span>
            )}
          </span>
        )}
        <span className="workspace-file-meta workspace-file-summary" id={`${description}-summary`}>
          {row.displayPath
            ? <bdi className="workspace-path">{row.displayPath}</bdi>
            : origin === "origin-uploaded"
              ? <span className="workspace-file-badge web-badge"><WorkspaceIcon name={shared ? "upload" : "file"} />{texts.label(shared ? origin : "browser-opened")}</span>
              : origin && <span>{texts.label(origin)}</span>}
          <span className="workspace-file-counts">
            {collectionKeys.map((collection) => (
              <span key={collection}>
                {texts.label(collectionNames[collection], {
                  count: document?.counts[collection] ?? texts.label("unavailable"),
                })}
              </span>
            ))}
          </span>
        </span>
        <span className="workspace-file-meta workspace-file-details" id={`${description}-details`}>
          {row.displayPath && origin && <span>{texts.label(origin)}</span>}
          {validation === "validation-clear" && <span>{texts.label(validation)}</span>}
          {document?.dirty && <span className="workspace-dirty-label">{texts.label("document-dirty")}</span>}
          {document?.currentContext.kind === "set" && (
            <span className="workspace-name">
              {texts.label("current-context", { name: document.currentContext.name })}
            </span>
          )}
          {notices.slice(0, -1).map((notice) => <span key={notice}>{texts.label(notice)}</span>)}
        </span>
      </span>
    </button>
  );
  return (
    <li>
      {row.displayPath ? (
        <WorkspaceHelp side="right" content={<bdi className="workspace-path">{row.displayPath}</bdi>}>
          {button}
        </WorkspaceHelp>
      ) : button}
    </li>
  );
}

export function WorkspaceFiles({ groups, records, selection, select, backupCount, backupsOpen, setBackupsOpen, searching, shared, locations, children }: {
  groups: ReturnType<typeof groupFiles>;
  records: Records;
  selection: string | null;
  select: (id: RowIdDto) => void;
  backupCount: number;
  backupsOpen: boolean;
  setBackupsOpen: (open: boolean) => void;
  searching: boolean;
  shared?: boolean;
  locations?: Map<string, string>;
  children?: ReactNode;
}) {
  const texts = useUiTexts();

  function renderRow(row: FileRowDto) {
    const key = rowKey(row.id);
    return (
      <FileRow
        key={key}
        row={row}
        source={row.primarySource ? records.sources.get(scopedKey(row.primarySource)) : undefined}
        document={row.id.kind === "document" ? records.documents.get(scopedKey(row.id.id)) : undefined}
        location={row.id.kind === "document" ? locations?.get(scopedKey(row.id.id)) : undefined}
        selected={selection === key}
        shared={shared}
        select={select}
      />
    );
  }

  return (
    <div className="workspace-files">
      {(["memory", "disk"] as const).map((group) => groups[group].length > 0 && (
        <section key={group}>
          <h3>{texts.label(shared ? "web-shared" : `group-${group}`)}</h3>
          <ul>{groups[group].map(renderRow)}</ul>
        </section>
      ))}
      {backupCount > 0 && (
        <Collapsible open={backupsOpen} onOpenChange={setBackupsOpen} asChild>
          <section className="workspace-backups">
            <CollapsibleTrigger>
              <WorkspaceIcon name="chevron" className="workspace-backup-chevron" />
              <WorkspaceIcon name="archive" />
              {texts.label("group-backups", { count: backupCount })}
            </CollapsibleTrigger>
            <CollapsibleContent asChild>
              <ul>{backupsOpen && groups.backups.map(renderRow)}</ul>
            </CollapsibleContent>
          </section>
        </Collapsible>
      )}
      {searching && groups.memory.length + groups.disk.length + groups.backups.length === 0 && (
        <p>{texts.label("file-search-empty")}</p>
      )}
      {children}
    </div>
  );
}
