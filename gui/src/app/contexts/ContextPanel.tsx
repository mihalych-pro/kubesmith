import type { ReactNode } from "react";
import type { DocumentSummaryDto } from "@bindings/DocumentSummaryDto";
import { useUiTexts } from "@/i18n/ui-text-context";
import { WorkspaceIcon } from "../WorkspaceIcon";
import { WorkspaceHelp } from "../WorkspaceHelp";
import { FileButton } from "../files/FileDialogParts";
import { entryKey, scopedKey } from "../workspace-selection";
import { contextChanged, type ContextClient } from "./context-client";
import { ContextForm } from "./ContextForm";

export function ContextPanel({ client, document, summary, shared, blocked }: {
  client: ContextClient;
  document: DocumentSummaryDto;
  summary: ReactNode;
  shared: boolean;
  blocked: boolean;
}) {
  const texts = useUiTexts();
  const state = client.snapshot();
  const session = state.session && scopedKey(state.session.subject.id) === scopedKey(document.id) ? state.session : undefined;
  const selected = session?.target.kind === "existing" ? entryKey(session.target.entry) : undefined;
  const dirty = contextChanged(session);
  const list = document.entries.contexts;
  const available = !document.syntaxError && list.kind === "available";
  const rows = available ? list.rows : [];
  const form = session && (session.target.kind === "new" || session.detail);
  const disabled = !!state.busy || blocked;
  return <div className="workspace-entries cluster-panel">
    <div className="workspace-entry-list">
      <div className="workspace-list-heading">
        <h3>{texts.label("tab-contexts")} <span>({rows.length})</span></h3>
        {available && <FileButton label="context-add" primary icon="plus" disabled={disabled}
          onClick={() => client.choose({ kind: "new" })} />}
      </div>
      {rows.length ? <ol>{rows.map((entry) => {
        const key = entryKey(entry.id);
        return <li key={key}>
          <WorkspaceHelp content={texts.help("context-edit")} side="right">
            <button type="button" className="workspace-entry" aria-pressed={selected === key} disabled={disabled}
              onClick={() => { if (selected !== key || !form) client.choose({ kind: "existing", entry: entry.id }); }}>
              <span className="workspace-entry-icon"><WorkspaceIcon name="contexts" /></span>
              <bdi className="workspace-name">{entry.name ?? texts.label("entry-name-invalid")}</bdi>
            </button>
          </WorkspaceHelp>
        </li>;
      })}</ol> : <p>{texts.label(available ? "entries-empty" : "entries-unavailable")}</p>}
    </div>
    <section className="cluster-detail" aria-busy={state.busy || state.loading}>
      {shared && <div className="cluster-shared">
        <WorkspaceIcon name="users" />
        <p><strong>{texts.label("context-shared")}</strong> · {texts.help("context-shared")}</p>
      </div>}
      {session?.stale && <div role="alert" className="cluster-stale">
        <p><strong>{texts.label("cluster-stale")}</strong> · {texts.help("cluster-stale")}</p>
      </div>}
      <div className="workspace-entry-details">
        {form && session ? <ContextForm session={session} client={client} disabled={disabled || !!session.stale}
          servers={document.entries.clusters.kind === "available" ? document.entries.clusters.rows : []}
          users={document.entries.users.kind === "available" ? document.entries.users.rows : []} />
          : <p className="workspace-placeholder">{texts.label(state.loading ? "context-loading" : "context-select")}</p>}
        {summary}
      </div>
      <footer className="cluster-actions">
        <FileButton label="cluster-undo" disabled={disabled || !document.canUndo} onClick={() => client.history("undo")} />
        <FileButton label="cluster-redo" disabled={disabled || !document.canRedo} onClick={() => client.history("redo")} />
        <span role="status">{state.busy ? texts.label("file-result-pending") : dirty && texts.label("cluster-draft")}</span>
        {form && <>
          <FileButton label="cluster-cancel" disabled={!!state.busy} onClick={client.cancel} />
          <FileButton label="cluster-apply" disabled={disabled || !!session?.stale || !dirty} primary onClick={() => client.apply()} />
        </>}
      </footer>
    </section>
  </div>;
}
