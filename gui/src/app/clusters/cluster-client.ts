import { createUserClient, type UserReview } from "../users/user-client";
import { changed } from "../users/draft";
import { contextChanged, createContextClient } from "../contexts/context-client";
import type { WorkspaceSnapshotDto } from "@bindings/WorkspaceSnapshotDto";
import type { ContextCommands, UserEditor } from "@/transport/transport";
import type { ClusterConfirmationDto } from "@bindings/ClusterConfirmationDto";
import type { ClusterDraftDto } from "@bindings/ClusterDraftDto";
import type { ClusterFieldDto } from "@bindings/ClusterFieldDto";
import type { ClusterTargetDto } from "@bindings/ClusterTargetDto";
import type { DocumentSummaryDto } from "@bindings/DocumentSummaryDto";
import type { EntryIdDto } from "@bindings/EntryIdDto";
import type { UiTextKey } from "@/i18n/ui-texts";
import { ClusterTooLarge, TransportError, type ClusterEditor } from "@/transport/transport";
import { scopedKey, entryKey } from "../workspace-selection";
import { desktopGuard } from "./desktop-guard";
import { initialDraft, modified, propose, type Session, type Source } from "./draft";

export type Prompt =
  | UserReview
  | { kind: "leave"; proceed: () => void; stay?: () => void }
  | { kind: "review"; draft: ClusterDraftDto; effects: ClusterFieldDto[]; proceed: () => void };

type Publication = {
  revision?: string;
  entry?: EntryIdDto;
  index?: number;
};

type State = {
  session?: Session;
  loading?: boolean;
  busy?: boolean;
  waiting?: Publication;
  prompt?: Prompt;
  notice?: UiTextKey;
  failure?: string;
};

function rows(document?: DocumentSummaryDto) {
  const list = document?.entries.clusters;
  return list?.kind === "available" ? list.rows : [];
}

export function createClusterClient(editor: ClusterEditor | undefined, refresh: () => void, userApi?: UserEditor, contextApi?: ContextCommands) {
  let state: State = {};
  let document: DocumentSummaryDto | undefined;
  let notify = () => {};
  let operation = new AbortController();
  let closePending = false;
  const guard = desktopGuard(editor?.desktop, () => {
    closePending = true;
    checkClose();
  }, () => update({ notice: "cluster-failed" }));

  const users = userApi && editor && createUserClient(userApi, editor, {
    notify: () => update({}), leave, refresh, review: (prompt) => update({ prompt }),
    invalidate() {
      if (state.prompt?.kind === "user" || (state.prompt?.kind === "leave" && changed(users?.snapshot().session))) {
        if (state.prompt.kind === "leave") state.prompt.stay?.();
        update({ prompt: undefined });
      }
    },
  });
  const contexts = contextApi && createContextClient(contextApi, { notify: () => update({}), leave, refresh });
  const busy = (): boolean => !!state.busy || !!users?.snapshot().busy || !!contexts?.snapshot().busy;
  const dirtyContext = () => contextChanged(contexts?.snapshot().session);
  const protectedDraft = (): boolean => busy() || dirtyContext() || modified(state.session) || changed(users?.snapshot().session) ||
    state.prompt?.kind === "review" || state.prompt?.kind === "user";

  function checkClose() {
    if (!closePending || busy() || state.prompt) return;
    closePending = false;
    leave(() => void guard.answer(true), () => void guard.answer(false));
  }

  function update(patch: State) {
    state = { ...state, ...patch };
    guard.set(protectedDraft());
    notify();
    if (closePending) queueMicrotask(checkClose);
  }

  function reset(notice?: UiTextKey) {
    operation.abort();
    operation = new AbortController();
    const prompt = state.prompt;
    state = {};
    if (prompt?.kind === "leave") prompt.stay?.();
    update({ notice });
  }

  function leave(proceed?: () => void, stay?: () => void) {
    if (busy() || state.prompt) return stay?.();
    users?.mask();
    if (dirtyContext() || modified(state.session) || changed(users?.snapshot().session)) {
      update({ prompt: { kind: "leave", proceed: () => {
        if (dirtyContext()) contexts?.cancel();
        else if (changed(users?.snapshot().session)) users?.cancel();
        else cancel();
        proceed?.();
      }, stay } });
    } else {
      proceed?.();
    }
  }

  function file(action: () => void) {
    leave(() => guard.file(action));
  }

  function decide(accepted: boolean) {
    const prompt = state.prompt;
    if (!prompt) return;
    state = { ...state, prompt: undefined };
    if (accepted) prompt.proceed();
    else if (prompt.kind === "leave") prompt.stay?.();
    update({});
  }

  function select(target: ClusterTargetDto, notice?: UiTextKey) {
    if (!editor || !document || document.entries.clusters.kind !== "available") return;
    if (target.kind === "existing" && !rows(document).some((item) => entryKey(item.id) === entryKey(target.entry))) return;
    reset(notice);
    const subject = { id: document.id, revision: document.revision };
    const session: Session = { target, subject, draft: initialDraft, source: "certificateAuthority" };
    update({ session, loading: target.kind === "existing" });
    if (target.kind === "new") return;
    const { signal } = operation;
    editor.detail({ subject, entry: target.entry }).then((detail) => {
      if (signal.aborted) return;
      const source = detail.certificateAuthorityData.kind === "absent" ? "certificateAuthority" : "certificateAuthorityData";
      update({ session: { ...session, detail, source }, loading: false });
    }, () => {
      if (!signal.aborted) update({ loading: false, notice: notice ?? "cluster-unavailable" });
    });
  }

  function reloadCurrent() {
    const target = state.session?.target;
    const entry = target?.kind === "existing" && rows(document).find((row) => row.id.index === target.entry.index);
    if (entry) select({ kind: "existing", entry: entry.id });
    else reset();
  }

  function cancel() {
    const session = state.session;
    if (state.busy || !session) return;
    if (session.stale || session.target.kind === "new") return reloadCurrent();
    const source = session.detail?.certificateAuthorityData.kind === "absent" ? "certificateAuthority" : "certificateAuthorityData";
    update({ session: { ...session, draft: initialDraft, source, problem: undefined }, failure: undefined, notice: undefined });
  }

  function published(next?: DocumentSummaryDto, snapshot?: WorkspaceSnapshotDto) {
    if (snapshot || !next) contexts?.published(next, snapshot);
    if (!editor) return;
    users?.published(next);
    const previous = document;
    document = next;
    if (previous && (!next || scopedKey(previous.id) !== scopedKey(next.id))) {
      reset(modified(state.session) || state.busy ? "cluster-invalidated" : undefined);
      return;
    }
    if (!next) return;
    const { session, waiting } = state;
    if (waiting) {
      if (waiting.revision && BigInt(next.revision) < BigInt(waiting.revision)) return;
      const item = rows(next).find(({ id }) => waiting.entry
        ? entryKey(id) === entryKey(waiting.entry) : id.index === waiting.index);
      if (item) select({ kind: "existing", entry: item.id }, state.notice);
      else reset(state.notice);
      return;
    }
    if (!session || state.busy || session.stale || session.subject.revision === next.revision) return;
    if (!modified(session)) return reset();
    if (state.prompt?.kind === "leave") state.prompt.stay?.();
    update({ session: { ...session, stale: true }, prompt: undefined });
  }

  function edit(patch: Partial<ClusterDraftDto>, source?: Source) {
    const { session } = state;
    if (!session || session.stale || state.busy || state.prompt) return;
    const { next, effects } = propose(session, patch, source);
    const proceed = () => update({ session: next, notice: undefined, failure: undefined });
    if (effects.length) update({ prompt: { kind: "review", draft: next.draft, effects, proceed } });
    else proceed();
  }

  async function pickCa() {
    const { session } = state;
    if (!editor || !session || session.stale || state.busy || state.prompt) return;
    const { signal } = operation;
    update({ busy: true });
    try {
      const value = await editor.pickCa(signal);
      if (signal.aborted) return;
      update({ busy: false });
      published(document);
      if (value !== null && state.session === session) {
        edit({ certificateAuthorityData: { kind: "set", value: { kind: "pem", value } } }, "certificateAuthorityData");
      }
    } catch (error) {
      if (signal.aborted) return;
      const label = error instanceof ClusterTooLarge ? "cluster-ca-limit" : "cluster-ca-error";
      update({ busy: false, session: { ...session, problem: { field: "certificate-authority-data", label } } });
      published(document);
    }
  }

  async function mutate(action: "apply" | "undo" | "redo", confirmation: ClusterConfirmationDto | null = null) {
    const { session } = state;
    if (!editor || !document || state.busy || state.prompt || session?.stale) return;
    const subject = { id: document.id, revision: document.revision };
    const { signal } = operation;
    const index = session?.target.kind === "existing" ? session.target.entry.index
      : action === "apply" ? rows(document).length : undefined;
    update({ busy: true, notice: undefined, failure: undefined });
    try {
      if (action === "apply" && session) {
        const { target, draft, subject } = session;
        const result = await editor.apply({ subject, target, draft, confirmation });
        if (signal.aborted) return;
        if (result.kind === "refused") {
          update({ busy: false, session: { ...session, problem: result } });
        } else if (result.kind === "review") {
          update({ busy: false, prompt: { kind: "review", draft, effects: result.confirmation.effects,
            proceed: () => void mutate("apply", result.confirmation) } });
        } else {
          update({ waiting: { revision: result.entry.revision, entry: result.entry } });
        }
      } else if (action !== "apply") {
        const result = await editor[action]({ subject });
        if (signal.aborted) return;
        update({ waiting: { revision: result.subject.revision } });
      }
      published(document);
    } catch (error) {
      if (signal.aborted) return;
      if (error instanceof TransportError) {
        update({ busy: false, notice: "cluster-failed", failure: error.error.message });
        published(document);
      } else {
        update({ session: undefined, waiting: { index }, notice: "cluster-uncertain" });
      }
    }
    if (state.waiting || state.notice === "cluster-failed") refresh();
  }

  return {
    users, contexts, protectedDraft, busy,
    guardUnload: editor?.guardUnload,
    subscribe: (listener: () => void) => {
      notify = listener;
      return () => {
        const detached = () => {};
        notify = detached;
        queueMicrotask(() => {
          if (notify === detached) { users?.reset(); contexts?.reset(); reset(); }
        });
      };
    },
    getSnapshot: () => state,
    published, leave, file, decide, edit, pickCa, cancel,
    dismiss: () => { update({ notice: undefined, failure: undefined }); },
    choose(target: ClusterTargetDto) { leave(() => select(target)); },
    apply: () => { if (state.session) void mutate("apply"); },
    history(action: "undo" | "redo") {
      const allowed = action === "undo" ? document?.canUndo : document?.canRedo;
      if (allowed) leave(() => void mutate(action));
    },
  };
}

export type ClusterClient = ReturnType<typeof createClusterClient>;
export type EditorProps = { client: ClusterClient; state: State; shared: boolean; blocked: boolean };
