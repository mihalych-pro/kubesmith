import { useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { EntryEditor } from "./EntryEditor";
import { UserForm } from "./users/UserForm";
import { changed } from "./users/draft";
import "./users/user.css";
import { ClusterPanel } from "./clusters/ClusterPanel";
import type { EditorProps } from "./clusters/cluster-client";
import type { DocumentSummaryDto } from "@bindings/DocumentSummaryDto";
import type { EntrySummaryDto } from "@bindings/EntrySummaryDto";
import type { FileRowDto } from "@bindings/FileRowDto";
import type { SourceSummaryDto } from "@bindings/SourceSummaryDto";
import { UnavailableAction } from "@/app/UnavailableAction";
import { workspaceTabs as tabs, type WorkspaceTab } from "@/app/workspace-commands";
import { WorkspaceIcon } from "@/app/WorkspaceIcon";
import { entryKey, rowKey, scopedKey } from "@/app/workspace-selection";
import { collectionNames, entryNames, sourceNotices, unavailableCollections, verificationFailures } from "@/app/workspace-text";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Button } from "@/components/ui/button";
import { useUiTexts } from "@/i18n/ui-text-context";
import { ContextForm } from "./contexts/ContextForm";
import { Linker } from "./contexts/Linker";
import type { ContextClient } from "./contexts/context-client";
import type { YamlCommands } from "@/transport/transport";
import type { ContextLinksDto } from "@bindings/ContextLinksDto";
import type { YamlReviewDto } from "@bindings/YamlReviewDto";
import { useEffect, useSyncExternalStore } from "react";

const entryIcons = { clusters: "servers", users: "key", contexts: "contexts" } as const;
const emptySubscribe = () => () => {};
const emptyContextSnapshot = () => undefined;

function YamlPanel({ yaml, document, fileSummary }: { yaml: YamlCommands; document: DocumentSummaryDto; fileSummary: ReactNode }) {
  const texts = useUiTexts();
  const [view, setView] = useState<import("@bindings/YamlViewDto").YamlViewDto | undefined>();
  const [problems, setProblems] = useState<import("@bindings/ProblemDto").ProblemDto[]>([]);
  const [text, setText] = useState("");
  const [draft, setDraft] = useState("");
  const [editing, setEditing] = useState(false);
  const [review, setReview] = useState<YamlReviewDto | undefined>();
  const [busy, setBusy] = useState(false);
  const [focusedProblem, setFocusedProblem] = useState<string>();
  const [notice, setNotice] = useState<string>();
  useEffect(() => {
    let active = true;
    const subject = { id: document.id, revision: document.revision };
    Promise.all([yaml.view({ subject }), yaml.problems({ subject })]).then(([next, result]) => {
      if (active) {
        setView(next);
        setProblems(result.problems);
        setText(next.text);
        setDraft(next.text);
        setEditing(false);
        setReview(undefined);
        setFocusedProblem(undefined);
        setNotice(undefined);
      }
    }).catch(() => { if (active) { setView(undefined); setProblems([]); setNotice(texts.label("workspace-read-failed")); } });
    return () => { active = false; };
  }, [yaml, document.id, document.revision, texts]);
  const syntax = view?.syntaxMessage
    ? (view.syntaxLine ? `${view.syntaxLine}:${view.syntaxColumn ?? 1}` : "yaml")
    : undefined;
  const subject = { id: document.id, revision: document.revision };
  const canEdit = !view?.syntaxMessage && !busy;
  async function requestReview() {
    if (!canEdit) return;
    setBusy(true);
    setNotice(undefined);
    try {
      const next = await yaml.review({ subject, text: draft, reviewDigest: null });
      setReview(next);
      setEditing(true);
    } catch { setNotice(texts.label("workspace-read-failed")); }
    finally { setBusy(false); }
  }
  async function applyReview() {
    if (!review || !canEdit) return;
    setBusy(true);
    setNotice(undefined);
    try {
      const result = await yaml.apply({ subject, text: draft, reviewDigest: review.digest });
      if (result.changed) {
        setText(draft);
        setEditing(false);
        setReview(undefined);
        setNotice(texts.label("validation-clear"));
      }
    } catch { setNotice(texts.label("workspace-read-failed")); }
    finally { setBusy(false); }
  }
  async function history(command: "undo" | "redo") {
    if (busy) return;
    setBusy(true);
    setNotice(undefined);
    try { await yaml[command]({ subject }); setReview(undefined); }
    catch { setNotice(texts.label("workspace-read-failed")); }
    finally { setBusy(false); }
  }
  async function quickFix(field: string, code: string) {
    if (busy || syntax) return;
    setBusy(true);
    setNotice(undefined);
    try {
      const match = /^clusters\[(\d+)\]\.cluster\./.exec(field);
      if (!match) return;
      await yaml.quickFix({ subject, cluster: Number(match[1]), fix: code });
      setReview(undefined);
    } catch { setNotice(texts.label("workspace-read-failed")); }
    finally { setBusy(false); }
  }
  return <div className="workspace-yaml-view">
    {fileSummary}
    <div className="workspace-yaml-toolbar">
      <strong>{texts.label("tab-yaml")}</strong>
      <span>{syntax ? `${syntax}: ${view?.syntaxMessage ?? texts.label("file-invalid-yaml")}` : texts.label("validation-clear")}</span>
      <div className="workspace-yaml-actions">
        {!editing && <Button type="button" size="sm" variant="outline" onClick={() => { setDraft(text); setEditing(true); }} disabled={!canEdit}>{texts.label("file-action-replace")}</Button>}
        {editing && <>
          <Button type="button" size="sm" onClick={() => { void (review ? applyReview() : requestReview()); }} disabled={!canEdit || busy}>{texts.label(review ? "cluster-apply" : "file-action-preview")}</Button>
          <Button type="button" size="sm" variant="ghost" onClick={() => { setDraft(text); setEditing(false); setReview(undefined); }} disabled={busy}>{texts.label("cluster-cancel")}</Button>
        </>}
        <Button type="button" size="sm" variant="ghost" onClick={() => { void history("undo"); }} disabled={busy}>{texts.label("cluster-undo")}</Button>
        <Button type="button" size="sm" variant="ghost" onClick={() => { void history("redo"); }} disabled={busy}>{texts.label("cluster-redo")}</Button>
      </div>
    </div>
    {editing ? <textarea className="workspace-yaml-text" aria-label={texts.label("tab-yaml")} value={draft} onChange={(event) => { setDraft(event.target.value); setReview(undefined); }} disabled={busy} /> : <pre className="workspace-yaml-text" tabIndex={0} aria-label={texts.label("tab-yaml")}>{text}</pre>}
    {review && <p className="workspace-yaml-review" role="status">{texts.label("validation-errors")}: {review.errorCount}</p>}
    {notice && <p className="workspace-attention" role="status">{notice}</p>}
    <section className="workspace-problems-list" aria-label={texts.label("tab-problems")}>
      <h3>{texts.label("tab-problems")} ({problems.length})</h3>
      {problems.length ? problems.map((item, index) => <button type="button" className={`workspace-problem-row problem-${item.severity}`} aria-current={focusedProblem === item.field ? "true" : undefined} key={`${item.code}-${index}`} onClick={() => setFocusedProblem(item.field)}><WorkspaceIcon name="error" /><span><bdi>{item.message}</bdi><small>{item.field}</small>{!syntax && ["tls-insecure", "tls-insecure-with-ca", "cluster-ca-file-and-data"].includes(item.code) && <Button type="button" size="xs" variant="outline" onClick={(event) => { event.stopPropagation(); void quickFix(item.field, item.code); }} disabled={busy}>{texts.label("cluster-apply")}</Button>}</span></button>) : <p>{texts.label("validation-clear")}</p>}
    </section>
  </div>;
}

function documentNotice(document: DocumentSummaryDto, texts: ReturnType<typeof useUiTexts>) {
  const external = document.externalState;
  switch (external.kind) {
    case "unknown":
      return texts.label("external-unknown", { reason: texts.label(verificationFailures[external.reason]) });
    case "changed":
    case "missing":
    case "unverified":
      return texts.label(`external-${external.kind}`);
    case "not-tracked":
    case "unchanged":
      return null;
  }
}

function SelectedFile({ row, source, document, hidden }: {
  row: FileRowDto;
  source: SourceSummaryDto | undefined;
  document: DocumentSummaryDto | undefined;
  hidden: boolean;
}) {
  const texts = useUiTexts();
  const context = document?.currentContext;
  const external = document && documentNotice(document, texts);
  return (
    <header className="workspace-selected">
      {hidden && <p className="workspace-attention">{texts.label("file-selection-hidden")}</p>}
      <h2 className="workspace-selected-title">
        <span className="workspace-detail-icon"><WorkspaceIcon name="file" /></span>
        <bdi className="workspace-name">{row.displayName}</bdi>
      </h2>
      {row.displayPath && <p><bdi className="workspace-path">{row.displayPath}</bdi></p>}
      {context?.kind === "set" ? (
        <p className="workspace-name">{texts.label("current-context", { name: context.name })}</p>
      ) : (
        <p>{texts.label(context?.kind === "unset" ? "current-context-unset" : "current-context-unavailable")}</p>
      )}
      {source && sourceNotices(source).map((notice) => (
        <p className="workspace-attention" key={notice}>{texts.label(notice)}</p>
      ))}
      {external && <p className="workspace-attention">{external}</p>}
    </header>
  );
}

function entryName(entry: EntrySummaryDto, texts: ReturnType<typeof useUiTexts>) {
  return entry.nameState === "present" ? entry.name : texts.label(entryNames[entry.nameState]);
}

function EntryPanel({ document, collection, fileSummary }: {
  document: DocumentSummaryDto | undefined;
  collection: keyof typeof collectionNames;
  fileSummary: ReactNode;
}) {
  const texts = useUiTexts();
  const [selection, setSelection] = useState<string | null>(null);
  const entries = document?.entries[collection];
  const rows = entries?.kind === "available" ? entries.rows : undefined;
  const selected = rows?.find((entry) => entryKey(entry.id) === selection);
  const count = document?.counts[collection] ?? texts.label("unavailable");

  return (
    <div className="workspace-entries">
      <div className="workspace-entry-list">
        <h3 className="workspace-list-heading">{texts.label(collectionNames[collection], { count })}</h3>
        {rows ? (
          rows.length > 0 ? (
            <ol>
              {rows.map((entry) => {
                const key = entryKey(entry.id);
                return (
                  <li key={key} value={entry.index}>
                    <button
                      type="button"
                      className="workspace-entry"
                      aria-pressed={key === selection}
                      onClick={() => setSelection(key)}
                    >
                      <span className="workspace-entry-icon"><WorkspaceIcon name={entryIcons[collection]} /></span>
                      <span className="workspace-entry-index">{entry.index}</span>{" "}
                      <bdi className="workspace-name">{entryName(entry, texts)}</bdi>
                    </button>
                  </li>
                );
              })}
            </ol>
          ) : <p>{texts.label("entries-empty")}</p>
        ) : (
          <div className="workspace-entry-note">
            <p>{texts.label("entries-unavailable")}</p>
            {entries?.kind === "unavailable" && <p>{texts.label(unavailableCollections[entries.reason])}</p>}
          </div>
        )}
      </div>
      <section className="workspace-entry-details">
        {fileSummary}
        <div className="workspace-placeholder">
          {selected && (
            <h3 className="workspace-entry-detail-title">
              <span className="workspace-detail-icon"><WorkspaceIcon name={entryIcons[collection]} /></span>
              <bdi className="workspace-name">{entryName(selected, texts)}</bdi>
            </h3>
          )}
          <p>{texts.label("placeholder-entry-details")}</p>
          <p>{texts.help("placeholder-entry-details")}</p>
        </div>
      </section>
    </div>
  );
}

export function WorkspacePanels({ editor, tools, row, source, document, hidden, completeEmpty, hasFiles, activity, active, setActive, contexts, yaml }: {
  row: FileRowDto | undefined;
  source: SourceSummaryDto | undefined;
  document: DocumentSummaryDto | undefined;
  hidden: boolean;
  completeEmpty: boolean;
  hasFiles: boolean;
  tools?: ReactNode;
  editor?: EditorProps;
  activity: ReactNode;
  active: WorkspaceTab;
  setActive: (tab: WorkspaceTab) => void;
  contexts?: ContextClient;
  yaml?: YamlCommands;
}) {
  const texts = useUiTexts();
  const triggers = useRef(new Map<WorkspaceTab, HTMLButtonElement>());
  const users = editor?.client.users;
  const user = users?.snapshot();
  const diagnostics = document?.diagnostics;
  const errors = diagnostics && texts.label("count-errors", { count: diagnostics.errors });
  const warnings = diagnostics && texts.label("count-warnings", { count: diagnostics.warnings });
  const fileSummary = row && <SelectedFile row={row} source={source} document={document} hidden={hidden} />;
  const [links, setLinks] = useState<ContextLinksDto>();
  const currentLinks = links && document && scopedKey(links.subject.id) === scopedKey(document.id) &&
    links.subject.revision === document.revision ? links : undefined;
  const contextState = useSyncExternalStore(contexts ? (listener) => contexts.subscribe(listener) : emptySubscribe, contexts ? () => contexts.snapshot() : emptyContextSnapshot);
  useEffect(() => {
    if (active !== "tab-linker" || !contexts || !document) return;
    let activeRequest = true;
    contexts.api.links({ subject: { id: document.id, revision: document.revision } }).then((value) => {
      if (activeRequest) setLinks(value);
    }, () => { if (activeRequest) setLinks(undefined); });
    return () => { activeRequest = false; };
  }, [active, contexts, document]);

  useLayoutEffect(() => {
    triggers.current.get(active)?.scrollIntoView?.({ block: "nearest", inline: "nearest" });
  }, [active]);

  function navigateTabs(event: KeyboardEvent<HTMLButtonElement>, index: number) {
    let next;
    switch (event.key) {
      case "ArrowLeft":
        next = (index + tabs.length - 1) % tabs.length;
        break;
      case "ArrowRight":
        next = (index + 1) % tabs.length;
        break;
      case "Home":
        next = 0;
        break;
      case "End":
        next = tabs.length - 1;
        break;
      default:
        return;
    }
    event.preventDefault();
    const target = tabs[next].label;
    setActive(target);
    const tab = triggers.current.get(target);
    tab?.focus({ preventScroll: true });
  }

  return (
    <Tabs value={active} activationMode="manual" onValueChange={(value) => {
      const tab = tabs.find((candidate) => candidate.label === value);
      if (tab) setActive(tab.label);
    }} asChild>
      <main className="workspace-main">
        <div className="workspace-tab-strip">
          <TabsList className="workspace-tabs" variant="line" aria-label={texts.label("workspace-tabs")}>
            {tabs.map((tab, index) => (
              <TabsTrigger
                key={tab.label}
                value={tab.label}
                ref={(node) => {
                  if (node) triggers.current.set(tab.label, node);
                  else triggers.current.delete(tab.label);
                }}
                aria-label={tab.label === "tab-problems" && diagnostics
                  ? [texts.label(tab.label), errors, warnings].join(", ")
                  : undefined}
                onClick={() => { if (active !== tab.label) setActive(tab.label); }}
                onKeyDown={(event) => navigateTabs(event, index)}
              >
                <WorkspaceIcon name={tab.icon} />
                {texts.label(tab.label)}
                {tab.label === "tab-problems" && diagnostics && (
                  <span className="workspace-problems" aria-hidden="true">
                    <span title={errors} data-empty={diagnostics.errors === 0}>{diagnostics.errors}</span>
                    <span title={warnings} data-empty={diagnostics.warnings === 0}>{diagnostics.warnings}</span>
                  </span>
                )}
              </TabsTrigger>
            ))}
          </TabsList>
          {row && (tools ?? <UnavailableAction type="action-save" />)}
        </div>
        {activity}
        {tabs.map((tab) => (
          <TabsContent key={tab.label} value={tab.label} className="workspace-tab-panel">
            {active === tab.label && (
              row ? (
                tab.label === "tab-servers" && editor && document && (editor.state.session?.stale ||
                  (!document.syntaxError && document.entries.clusters.kind === "available")) ? (
                  <ClusterPanel {...editor} document={document} summary={fileSummary} />
                ) : tab.label === "tab-users" && editor && users && user && document && (user.session?.stale ||
                  (!document.syntaxError && document.entries.users.kind === "available")) ? (
                  <EntryEditor client={users} collection="users" session={user.session} summary={fileSummary}
                    shared={editor.shared} blocked={editor.blocked} document={document} busy={user.busy}
                    loading={user.loading} modal={!!editor.state.prompt || !!user.inspector}
                    dirty={changed(user.session)} applyingBlocked={!!user.session?.parameters}
                    render={(disabled) => user.session && <UserForm session={user.session} client={users} disabled={disabled} />} />
                ) : tab.label === "tab-contexts" && contexts && document ? (
                  <div className="workspace-entries"><div className="workspace-entry-list"><h3 className="workspace-list-heading">{texts.label("tab-contexts")} ({document.counts.contexts ?? texts.label("unavailable")})</h3>{document.entries.contexts.kind === "available" && <ol>{document.entries.contexts.rows.map((entry) => <li key={entryKey(entry.id)}><button type="button" className="workspace-entry" aria-pressed={contextState?.session?.target.kind === "existing" && entryKey(contextState.session.target.entry) === entryKey(entry.id)} onClick={() => contexts.choose({ kind: "existing", entry: entry.id })}><span className="workspace-entry-icon"><WorkspaceIcon name="contexts" /></span><bdi className="workspace-name">{entry.name ?? texts.label("entry-name-invalid")}</bdi></button></li>)}</ol>}</div><section className="workspace-entry-details">{fileSummary}{contextState?.session && <ContextForm session={contextState.session} client={contexts} disabled={!!contextState.busy || !!editor?.blocked} servers={document.entries.clusters.kind === "available" ? document.entries.clusters.rows : []} users={document.entries.users.kind === "available" ? document.entries.users.rows : []} />}</section></div>
                ) : tab.label === "tab-linker" && contexts && document ? (
                  <Linker key={JSON.stringify([scopedKey(document.id), document.revision])} links={currentLinks} client={contexts} disabled={!!editor?.blocked || !!contextState?.busy} openContext={(entry) => { setActive("tab-contexts"); contexts.choose({ kind: "existing", entry }); }} onLinkCreated={() => setActive("tab-contexts")} />
                ) : (tab.label === "tab-yaml" || tab.label === "tab-problems") && yaml && document ? (
                  <YamlPanel yaml={yaml} document={document} fileSummary={fileSummary} />
                ) : "collection" in tab ? (
                  <EntryPanel
                    key={JSON.stringify([rowKey(row.id), document?.revision, tab.collection])}
                    document={document}
                    collection={tab.collection}
                    fileSummary={fileSummary}
                  />
                ) : (
                  <>
                    {fileSummary}
                    <div className="workspace-placeholder">
                      <h3>{texts.label(tab.placeholder)}</h3>
                      <p>{texts.help(tab.placeholder)}</p>
                    </div>
                  </>
                )
              ) : (
                <div className="workspace-placeholder">
                  {completeEmpty ? (
                    <>
                      <h2>{texts.label("workspace-empty")}</h2>
                      <p>{texts.help("workspace-empty")}</p>
                    </>
                  ) : hasFiles && <p>{texts.label("file-selection-empty")}</p>}
                </div>
              )
            )}
          </TabsContent>
        ))}
      </main>
    </Tabs>
  );
}
