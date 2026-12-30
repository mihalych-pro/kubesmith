import { ClusterDialog, ClusterNotice } from "./clusters/ClusterDialog";
import { createClusterClient, type ClusterClient } from "./clusters/cluster-client";
import { JwtInspector } from "./users/JwtInspector";
import type { Control } from "./files/file-controls";
import type { DesktopFiles, BrowserTransfers, BrowserLocalFiles } from "@/transport/transport";
import { createFileClient } from "@/app/files/file-client";
import { fileControls } from "@/app/files/file-controls";
import { FileTools, FileNotice } from "@/app/files/FileTools";
import { FileDialog } from "@/app/files/FileDialog";
import "@/app/files/file-actions.css";
import { useLayoutEffect, useSyncExternalStore, useMemo, useRef, useState, type ReactNode } from "react";
import type { RowIdDto } from "@bindings/RowIdDto";
import type { WorkspaceState } from "@/app/workspace-client";
import { UnavailableAction } from "@/app/UnavailableAction";
import { useWorkspaceOverlays } from "@/app/use-workspace-overlays";
import { focusFileSearch, shortcut, type NavigationCommand, type WorkspaceTab } from "@/app/workspace-commands";
import { WorkspaceAdd, WorkspacePalette } from "@/app/WorkspaceCommands";
import { WorkspaceFiles } from "@/app/WorkspaceFiles";
import { SuppressHelp, WorkspaceHelp } from "@/app/WorkspaceHelp";
import { WorkspaceIcon } from "@/app/WorkspaceIcon";
import { WorkspacePanels } from "@/app/WorkspacePanels";
import { WorkspaceActivity, WorkspaceTotals } from "@/app/WorkspaceStatus";
import { groupFiles, indexRecords, initialFile, rowKey, scopedKey, updatedFile } from "@/app/workspace-selection";
import { Input } from "@/components/ui/input";
import { TooltipProvider } from "@/components/ui/tooltip";
import { useUiTexts } from "@/i18n/ui-text-context";
import { useBrowserTransfers } from "@/app/transfers/use-browser-transfers";
import { ServerCatalog } from "@/app/transfers/ServerCatalog";
import { TransferDialog, TransferNotice } from "@/app/transfers/TransferDialog";
import { BrowserDownloadDialog } from "@/app/transfers/BrowserDownloadDialog";
import "@/app/workspace-shell.css";
import "@/app/transfers/transfers.css";
import "@/app/clusters/cluster.css";
import type { ContextClient } from "./contexts/context-client";
import { SettingsPanel } from "@/app/SettingsPanel";
import type { SettingsEditor } from "@/transport/settings-commands";

const emptyEditor = createClusterClient(undefined, () => {});

export function WorkspaceShell({ state, retry, product, desktop, files, transfers, localFiles, clusters, contexts, yaml, settings, browserOnly }: {
  clusters?: ClusterClient;
  state: WorkspaceState;
  retry: () => void;
  product: ReactNode;
  desktop: boolean;
  files?: DesktopFiles;
  transfers?: BrowserTransfers;
  localFiles?: BrowserLocalFiles;
  contexts?: ContextClient;
  yaml?: import("@/transport/transport").YamlCommands;
  settings?: SettingsEditor;
  browserOnly?: boolean;
}) {
  const texts = useUiTexts();
  const { snapshot } = state;
  const [query, setQuery] = useState("");
  const [backupsOpen, setBackupsOpen] = useState(false);
  const [activeTab, setActiveTab] = useState<WorkspaceTab>("tab-servers");
  const search = useRef<HTMLInputElement>(null);
  const localDocument = useSyncExternalStore(
    (listener) => localFiles ? localFiles.onChange(listener) : () => {},
    () => localFiles?.current,
    () => undefined,
  );
  const [download, setDownload] = useState<BrowserLocalFiles["current"]>();
  if (download && download !== localDocument) setDownload(undefined);
  const apple = /Mac|iPhone|iPad|iPod/i.test(navigator.platform);
  const capability = desktop && snapshot?.mode === "local" ? files : undefined;
  const workspaceId = snapshot?.workspaceId ?? "";
  const editor = clusters ?? emptyEditor;
  const draft = useSyncExternalStore(editor.subscribe, editor.getSnapshot);
  const user = editor.users?.snapshot();
  const protect = editor.protectedDraft();
  useLayoutEffect(() => protect ? editor.guardUnload?.() : undefined, [editor, protect]);
  const client = useMemo(() => createFileClient(capability, workspaceId, retry, clusters?.file),
    [capability, workspaceId, retry, clusters]);
  const operation = useSyncExternalStore(client.subscribe, client.getSnapshot);
  const rows = snapshot?.rows ?? [];
  const records = useMemo(() => indexRecords(snapshot), [snapshot]);
  const filter = query.trim().toLowerCase();
  const matching = filter === "" ? rows : rows.filter((row) =>
    row.displayName.toLowerCase().includes(filter) ||
    row.displayPath?.toLowerCase().includes(filter),
  );
  const groups = groupFiles(matching, records.documents);
  const visible = [...groups.memory, ...groups.disk, ...(backupsOpen ? groups.backups : [])];
  const [selection, setSelection] = useState({ snapshot, id: initialFile(rows) });

  // Resolve the selection before children render the new publication.
  let selected: RowIdDto | null = selection.id;
  if (selection.snapshot !== snapshot) {
    selected = selected || selection.snapshot?.rows.length
      ? updatedFile(selected, rows, visible, records.sources)
      : initialFile(rows);
    setSelection({ snapshot, id: selected });
  }

  const selectedKey = selected && rowKey(selected);
  const row = rows.find((item) => rowKey(item.id) === selectedKey);
  const document = row?.id.kind === "document" ? records.documents.get(scopedKey(row.id.id)) : undefined;
  const source = row?.primarySource ? records.sources.get(scopedKey(row.primarySource)) : undefined;
  const readOnly = snapshot?.settings?.readOnly.value !== false;
  const editable = (desktop ? snapshot?.mode === "local"
    : snapshot?.mode === "browser" && document?.origin.kind === "uploaded") ? document : undefined;
  const inScope = [draft.session, user?.session].every((session) =>
    !session || (editable && scopedKey(editable.id) === scopedKey(session.subject.id)));
  const inspector = inScope && user?.session?.subject.revision === editable?.revision && user?.inspector;
  useLayoutEffect(() => {
    if (activeTab !== "tab-users" || state.status !== "ready") editor.users?.mask();
  }, [activeTab, state.status, editor]);
  useLayoutEffect(() => editor.published(editable), [editor, editable]);
  useLayoutEffect(() => contexts?.published(editable ?? undefined, snapshot ?? undefined), [contexts, editable, snapshot]);
  const web = useBrowserTransfers(browserOnly ? undefined : desktop ? undefined : transfers, state, document, clusters?.leave);
  function gated(control: Control): Control {
    return { ...control, blocked: editor.busy() ? "file-error-busy" : control.blocked, run: () => editor.file(control.run) };
  }
  const localAvailable = localFiles ? {
    add: [{ label: "action-open-file" as const, icon: "file" as const, run: () => window.document.getElementById("browser-only-file-picker")?.click() }],
    actions: localDocument ? [{
      label: "browser-download-with-secrets" as const,
      icon: "download" as const,
      run: () => setDownload(localDocument),
    }] : [],
  } : undefined;
  const available = capability ? fileControls(client, document, source, readOnly, operation.busy || state.status !== "ready") : localAvailable ?? web.controls;
  const controls = available && { add: available.add.map(gated), actions: available.actions.map(gated) };
  const save = controls?.actions.find((control) => control.label === "file-action-save");
  const commands = useWorkspaceOverlays(apple, search, capability ? () => {
    if (!save || save.blocked) client.explain(save?.blocked ?? "action-save");
    else save.run();
  } : transfers ? () => editor.leave(web.save) : undefined);
  useLayoutEffect(() => {
    if (snapshot) client.published(snapshot, (id) => setSelection({ snapshot, id: { kind: "document", id } }));
  }, [client, snapshot]);
  const completeEmpty = rows.length === 0 && !snapshot?.progress.reconciliationPending &&
    snapshot?.monitor.kind !== "reconciling" &&
    (snapshot?.startup.kind === "ready" || snapshot?.startup.kind === "browser-empty");

  function run(command: NavigationCommand) {
    if (command === focusFileSearch.label) {
      commands.close("palette", search.current);
    } else {
      if (command !== activeTab) editor.leave(() => setActiveTab(command));
      commands.close("palette");
    }
  }

  return (
    <TooltipProvider delayDuration={350}>
      <div className="workspace-shell" data-shared={web.controls ? true : undefined} lang={texts.language}>
        <SuppressHelp value={!!inspector || !!draft.prompt || !!operation.prompt || !!web.prompt || !!download || commands.overlay === "palette"}>
          <aside className="workspace-sidebar" aria-label={texts.label("files")}>
            <header className="workspace-sidebar-header">
              {product}
              <div className="workspace-search-field">
                <WorkspaceIcon name="search" />
                <WorkspaceHelp content={texts.help("file-search")} side="bottom">
                  <Input
                    ref={search}
                    type="search"
                    className="workspace-search"
                    aria-label={texts.label("file-search")}
                    placeholder={texts.label("file-search")}
                    value={query}
                    onChange={(event) => setQuery(event.target.value)}
                  />
                </WorkspaceHelp>
              </div>
            </header>
            <WorkspaceFiles
              shared={!!web.controls}
              groups={groups}
              records={records}
              selection={selectedKey}
              select={(id) => {
                if (rowKey(id) !== selectedKey) editor.leave(() => contexts?.leave(() => { client.selected(); setSelection({ snapshot, id }); }) ?? (client.selected(), setSelection({ snapshot, id })));
              }}
              backupCount={snapshot?.totals.backupRowCount ?? 0}
              backupsOpen={backupsOpen}
              setBackupsOpen={setBackupsOpen}
              searching={filter !== "" && !web.storage.catalog?.files.some((file) => file.name.toLowerCase().includes(filter))}
              locations={web.storage.locations}
            >
              {web.controls && <ServerCatalog {...web.storage} ready={web.ready && !editor.busy()} open={(id) => editor.leave(() => web.storage.open(id))} filter={filter} />}
            </WorkspaceFiles>
            {localFiles && <input id="browser-only-file-picker" type="file" accept=".yaml,.yml,.kubeconfig" hidden onChange={(event) => {
              const file = event.target.files?.[0];
              event.target.value = "";
              if (file) void localFiles.open(file).then(retry);
            }} />}
            <div className="workspace-sidebar-actions">
              <WorkspaceAdd
                controls={controls?.add}
                desktop={desktop}
                apple={apple}
                open={commands.overlay === "add"}
                onOpen={(target) => commands.open("add", target)}
                onClose={() => commands.close("add")}
                restoreFocus={commands.restore}
              />
              <UnavailableAction
                type="action-settings"
                buttonRef={commands.settings}
                shortcut={shortcut("settings", apple)}
                disabled={!settings}
                showHelp={!settings && commands.overlay === "settings"}
                onActivate={(target) => commands.open("settings", target)}
                onDismiss={() => { commands.close("settings"); commands.restore(); }}
              />
            </div>
          </aside>
          <WorkspacePanels
            active={activeTab}
            setActive={(tab) => { if (tab !== activeTab) editor.leave(() => contexts?.leave(() => setActiveTab(tab)) ?? setActiveTab(tab)); }}
            editor={clusters && editable && inScope ? {
              client: editor, state: draft, shared: !desktop,
              blocked: state.status !== "ready" || operation.busy || !!operation.prompt || !!web.prompt,
            } : undefined}
            yaml={yaml}
            contexts={contexts}
            row={row}
            source={source}
            document={document}
            hidden={row !== undefined && !visible.some((item) => rowKey(item.id) === selectedKey)}
            completeEmpty={completeEmpty}
            hasFiles={rows.length > 0}
            tools={controls && <FileTools actions={controls.actions} apple={apple} />}
            activity={<>
              {web.controls && <TransferNotice catalog={web.storage.catalog} results={web.results} dismiss={web.close} />}
              {(!web.controls || !web.ready) && <WorkspaceActivity state={state} retry={retry} />}
              <FileNotice client={client} />
              {editor.users && user?.notice && <ClusterNotice label={user.notice} failure={user.failure} dismiss={editor.users.dismiss} />}
              {draft.notice && <ClusterNotice label={draft.notice} failure={draft.failure} dismiss={editor.dismiss} />}
            </>}
          />
        </SuppressHelp>
        {inspector && editor.users && <JwtInspector summary={inspector.summary} payload={inspector.payload}
          pending={inspector.pending} notice={inspector.notice} onShowPayload={editor.users.showPayload}
          onHidePayload={editor.users.hidePayload} onCopy={editor.users.copy} onClose={editor.users.mask}
          onOpen={commands.showFileDialog} onCloseAutoFocus={commands.hideFileDialog} />}
        {inScope && draft.prompt && <ClusterDialog client={editor} prompt={draft.prompt}
          onOpen={commands.showFileDialog} onClose={commands.hideFileDialog} />}
        {localFiles && download && (
          <BrowserDownloadDialog files={localFiles} reviewed={download} close={() => setDownload(undefined)}
            onOpen={commands.showFileDialog} onClose={commands.hideFileDialog} />
        )}
        {transfers && web.prompt && (
          <TransferDialog transfers={transfers} prompt={web.prompt} ready={web.ready}
            catalog={web.storage.catalog} location={web.location}
            onOpened={(id) => setSelection({ snapshot, id: { kind: "document", id } })}
            refresh={() => { retry(); web.storage.refresh(); }} close={web.close} onOpen={commands.showFileDialog} onClose={commands.hideFileDialog} />
        )}
        {operation.prompt && snapshot && (
          <FileDialog client={client} prompt={operation.prompt} snapshot={snapshot}
            readOnly={readOnly} stale={state.status !== "ready"}
            onOpen={commands.showFileDialog} onClose={commands.hideFileDialog} />
        )}
        {snapshot && <WorkspaceTotals totals={snapshot.totals} />}
        {settings && <SettingsPanel settings={settings} open={commands.overlay === "settings"}
          onClose={() => commands.close("settings")} restoreFocus={commands.restore} />}
        <WorkspacePalette
          controls={controls ? [...controls.add, ...controls.actions] : undefined}
          open={commands.overlay === "palette"}
          apple={apple}
          searchRef={commands.paletteSearch}
          onClose={() => commands.close("palette")}
          restoreFocus={commands.restore}
          run={run}
        />
      </div>
    </TooltipProvider>
  );
}
