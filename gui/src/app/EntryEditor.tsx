import { useEffect, type ReactNode } from "react";
import type { DocumentSummaryDto } from "@bindings/DocumentSummaryDto";
import { useUiTexts } from "@/i18n/ui-text-context";
import { WorkspaceHelp } from "./WorkspaceHelp";
import { WorkspaceIcon } from "./WorkspaceIcon";
import { FileButton } from "./files/FileDialogParts";
import { entryKey } from "./workspace-selection";
import { entryNames } from "./workspace-text";
import { isComposing } from "./workspace-commands";
import type { EditorProps } from "./clusters/cluster-client";
import type { UserClient } from "./users/user-client";
import type { UserSession } from "./users/draft";
import type { Session } from "./clusters/draft";
import { availableMethods } from "./users/draft";


export function EntryEditor({ client, session, shared, blocked, document, summary, busy, loading, modal, dirty,
  collection, render, applyingBlocked }: Pick<EditorProps, "shared" | "blocked"> & {
  document: DocumentSummaryDto; summary: ReactNode; collection: "clusters" | "users";
  client: UserClient | EditorProps["client"]; session?: Session | UserSession;
  busy?: boolean; loading?: boolean; modal: boolean; dirty: boolean; applyingBlocked?: boolean;
  render: (disabled: boolean) => ReactNode;
}) {
  const texts = useUiTexts();
  const users = collection === "users";
  const list = document.entries[collection];
  const available = !document.syntaxError && list.kind === "available";
  const rows = list.kind === "available" ? list.rows : [];
  const entity = users ? "user" : "cluster";
  const icon = users ? "key" : "servers";
  const disabled = !!busy || blocked;
  const selected = session?.target.kind === "existing" ? entryKey(session.target.entry) : null;
  const form = session && (session.target.kind === "new" || session.detail);

  useEffect(() => {
    function keydown(event: KeyboardEvent) {
      if (disabled || modal || event.defaultPrevented || isComposing(event) || event.altKey ||
          !(event.ctrlKey || event.metaKey) || !(event.target instanceof HTMLElement) ||
          event.target.closest("input,textarea,select,[contenteditable=true],[role=dialog],[role=menu]")) return;
      const key = event.key.toLowerCase();
      if (key !== "z" && !(key === "y" && event.ctrlKey)) return;
      event.preventDefault();
      if (!event.repeat) client.history(key === "y" || event.shiftKey ? "redo" : "undo");
    }
    window.addEventListener("keydown", keydown);
    return () => window.removeEventListener("keydown", keydown);
  }, [client, disabled, modal]);

  return <div className="workspace-entries cluster-panel">
    <div className="workspace-entry-list">
      <div className="workspace-list-heading">
        <h3>{texts.label(users ? "tab-users" : "tab-servers")} <span>({rows.length})</span></h3>
        {available && <FileButton label={users ? "user-add" : "cluster-add"} primary icon="plus" disabled={disabled}
          onClick={() => client.choose({ kind: "new" })} />}
      </div>
      {rows.length ? <ol>
        {rows.map((entry) => {
          const key = entryKey(entry.id);
          const active = selected === key;
          const detail = active && session?.detail;
          const label = entry.nameState === "present" ? entry.name : texts.label(entryNames[entry.nameState]);
          const error = entry.nameState !== "present" || (detail && detail.diagnostics.some((item) => item.severity === "error"));
          return <li key={key} value={entry.index}>
            <WorkspaceHelp content={texts.help(users ? "user-edit" : "cluster-edit")} side="right">
              <button type="button" className="workspace-entry" aria-pressed={active} disabled={disabled}
                onClick={() => { if (!active || (!loading && !detail)) client.choose({ kind: "existing", entry: entry.id }); }}>
                <span className="workspace-entry-icon"><WorkspaceIcon name={icon} /></span>
                <span className="workspace-name">
                  <bdi>{label}</bdi>
                  {detail && "text" in detail && <small aria-hidden="true">
                    {texts.label(`user-auth-${availableMethods(detail)[0] ?? "none"}`)}
                  </small>}
                  {detail && "server" in detail && detail.server.kind === "present" &&
                    <small aria-hidden="true">{detail.server.value.replace(/^https?:\/\//i, "")}</small>}
                </span>
                <span className="sr-only">{entry.index}</span>
                {error && <WorkspaceIcon name="error" className="cluster-error" />}
              </button>
            </WorkspaceHelp>
          </li>;
        })}
      </ol> : <p>{texts.label(available ? "entries-empty" : "entries-unavailable")}</p>}
    </div>
    <section className="cluster-detail" aria-busy={loading || busy}>
      {shared && <div className="cluster-shared">
        <WorkspaceIcon name="users" />
        <p><strong>{texts.label("cluster-shared")}</strong> · {texts.help("cluster-shared")} {texts.help("cluster-memory")}
          {users && <> <strong>{texts.label("user-credential-share")}</strong> · {texts.help("user-credential-share")}</>}
        </p>
      </div>}
      {session?.stale && <div role="alert" className="cluster-stale">
        <p><strong>{texts.label("cluster-stale")}</strong> · {texts.help("cluster-stale")}</p>
        <FileButton label="cluster-reload" disabled={disabled} onClick={() => client.leave()} />
      </div>}
      <div className="workspace-entry-details" key={session?.target.kind === "new" ? "new" : selected}>
        {form && session ? <>
          {render(disabled || !!session.stale)}
          {summary}
        </> : <>
          {summary}
          <div className="workspace-placeholder">
            <h3>{texts.label(loading ? `${entity}-loading` : session ? `${entity}-unavailable` : `${entity}-select`)}</h3>
            <p>{texts.help(loading ? `${entity}-loading` : session ? `${entity}-unavailable` : `${entity}-select`)}</p>
          </div>
        </>}
      </div>
      <footer className="cluster-actions">
        <FileButton label="cluster-undo" disabled={disabled || !document.canUndo} onClick={() => client.history("undo")} />
        <FileButton label="cluster-redo" disabled={disabled || !document.canRedo} onClick={() => client.history("redo")} />
        <span role="status">{busy ? texts.label("file-result-pending") : dirty && texts.label("cluster-draft")}</span>
        {form && <>
          <FileButton label="cluster-cancel" disabled={!!busy} onClick={client.cancel} />
          <FileButton label="cluster-apply" disabled={disabled || !!session?.stale || applyingBlocked || !dirty} primary onClick={client.apply} />
        </>}
      </footer>
    </section>
  </div>;
}
