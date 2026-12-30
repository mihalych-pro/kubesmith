import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { BrowserStorage } from "@bindings/BrowserStorage";
import type { DocumentSummaryDto } from "@bindings/DocumentSummaryDto";
import type { BrowserSelection, BrowserTransfers } from "@/transport/transport";
import type { Control } from "@/app/files/file-controls";
import { scopedKey } from "@/app/workspace-selection";
import { addActions, transferCommands } from "@/app/workspace-commands";
import type { WorkspaceState } from "@/app/workspace-client";
import { useUiTexts } from "@/i18n/ui-text-context";

export type StoragePrompt =
  | { kind: "upload"; selection: BrowserSelection; workspaceId: string }
  | { kind: "save"; document: DocumentSummaryDto; onCommit: () => void };

export type Prompt = StoragePrompt
  | { kind: "open"; workspaceId: string; fileId?: string }
  | { kind: "download" | "remove"; document: DocumentSummaryDto };

export type Outcome = { name: string; message: string };

function useCatalog(transfers: BrowserTransfers | undefined, workspaceId: string | undefined, cursor?: string) {
  const [generation, setGeneration] = useState(0);
  const [result, setResult] = useState<{ generation: number; cursor?: string; catalog?: BrowserStorage }>();
  useEffect(() => {
    if (!transfers || !workspaceId) return;
    const controller = new AbortController();
    const { signal } = controller;
    transfers.catalog(workspaceId, signal).then(
      (catalog) => { if (!signal.aborted) setResult({ generation, cursor, catalog }); },
      () => { if (!signal.aborted) setResult({ generation, cursor }); },
    );
    return () => controller.abort();
  }, [workspaceId, cursor, transfers, generation]);
  const loading = result?.generation !== generation || result.cursor !== cursor;
  const catalog = result?.catalog?.workspaceId === workspaceId ? result?.catalog : undefined;
  return { catalog, loading, refresh: () => setGeneration((value) => value + 1) };
}

export function useBrowserTransfers(transfers: BrowserTransfers | undefined, state: WorkspaceState, document?: DocumentSummaryDto,
  leave?: (action: () => void, stay: () => void) => void, browserOnly = false) {
  const texts = useUiTexts();
  const [prompt, setPrompt] = useState<Prompt | null>(null);
  const [committing, setCommitting] = useState(false);
  const [results, setResults] = useState<Outcome[]>([]);
  const pending = useRef<BrowserSelection | null>(null);
  const picker = useRef<AbortController | null>(null);
  const workspaceId = state.snapshot?.mode === "browser" ? state.snapshot.workspaceId : undefined;
  const enabled = !!transfers && !!workspaceId;
  const ready = state.status === "ready" && state.snapshot.startup.kind !== "initializing";
  const selected = document?.origin.kind === "uploaded" ? document : undefined;
  const storage = useCatalog(browserOnly ? undefined : transfers, workspaceId, state.snapshot?.cursor);
  const { catalog } = storage;
  const locations = new Map<string, string>();
  for (const binding of catalog?.bindings ?? []) {
    const folder = catalog?.folders.find(({ id }) => id === binding.folderId);
    locations.set(scopedKey(binding.documentId), texts.label("web-saved", { folder: folder?.label ?? "…", name: binding.name }));
  }
  const location = selected && locations.get(scopedKey(selected.id));

  // Keep the result if polling publishes the new revision before the save reply.
  if (prompt && !committing && (!enabled || ("workspaceId" in prompt
    ? prompt.workspaceId !== workspaceId
    : !selected || scopedKey(selected.id) !== scopedKey(prompt.document.id) || selected.revision !== prompt.document.revision))) {
    setPrompt(null);
  }

  useLayoutEffect(() => () => {
    pending.current?.release();
    pending.current = null;
    picker.current?.abort();
  }, [workspaceId, transfers]);

  function receive(selection: BrowserSelection) {
    if (!workspaceId || !ready || prompt || pending.current) return selection.release();
    pending.current = selection;
    setResults([]);
    setPrompt({ kind: "upload", selection, workspaceId });
  }

  useLayoutEffect(() => transfers?.onDrop((selection) => {
    if (leave) leave(() => receive(selection), () => selection.release());
    else receive(selection);
  }));

  function close(outcomes: Outcome[] = []) {
    pending.current?.release();
    pending.current = null;
    setPrompt(null);
    setCommitting(false);
    setResults(outcomes);
  }

  async function pick() {
    if (!transfers || !ready || prompt) return;
    picker.current?.abort();
    const controller = new AbortController();
    picker.current = controller;
    const selection = await transfers.pick(controller.signal);
    if (!selection) return;
    if (controller.signal.aborted) selection.release();
    else receive(selection);
  }

  function open(fileId?: string) {
    if (!workspaceId || !ready || prompt) return;
    setResults([]);
    setPrompt({ kind: "open", fileId, workspaceId });
  }

  const wait = ready ? undefined : "workspace-stale";
  const add = addActions.filter((action) => action.browser).map(({ label, icon }): Control =>
    label === "action-open-file" ? { label: browserOnly ? "browser-open" : "web-open", icon: browserOnly ? "file" : "upload", blocked: wait, run: () => void pick() }
      : { label, icon, blocked: label, run() {} });
  if (catalog?.folders.length) {
    add.splice(1, 0, { label: "web-server-open", icon: "folder", blocked: wait, run: () => open() });
  }
  const actions = transferCommands.map(({ label, icon }): Control => ({
    icon, label: browserOnly && label === "web-remove" ? "browser-remove" : label,
    blocked: wait ?? (!selected ? "file-selection-empty"
      : label === "web-download" && selected.syntaxError ? (browserOnly ? "file-invalid-yaml" : "web-invalid-yaml") : undefined),
    run() {
      if (!selected || !ready) return;
      setResults([]);
      setPrompt({ kind: label === "web-download" ? "download" : "remove", document: selected });
    },
  }));
  if (selected?.needsDestination && !location && catalog?.writable && catalog.folders.length) {
    actions.splice(1, 0, {
      label: "web-server-save", icon: "save", blocked: wait ?? (selected.syntaxError ? "file-invalid-yaml" : undefined),
      run() {
        setResults([]);
        setPrompt({ kind: "save", document: selected, onCommit: () => setCommitting(true) });
      },
    });
  }

  function save() {
    const download = actions.find(({ label }) => label === "web-download");
    if (download?.blocked) {
      setResults([{ name: selected?.displayName ?? "", message: texts.help(download.blocked) }]);
    } else {
      download?.run();
    }
  }

  return { prompt, results, close, save, ready, controls: enabled ? { add, actions } : undefined,
    storage: { ...storage, open, locations }, location };
}
