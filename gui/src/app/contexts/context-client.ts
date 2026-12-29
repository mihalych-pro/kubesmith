import type { ContextApplyDto } from "@bindings/ContextApplyDto";
import type { ContextDetailDto } from "@bindings/ContextDetailDto";
import type { ContextDraftDto } from "@bindings/ContextDraftDto";
import type { ContextTargetDto } from "@bindings/ContextTargetDto";
import type { DocumentSummaryDto } from "@bindings/DocumentSummaryDto";
import type { EntryIdDto } from "@bindings/EntryIdDto";
import type { FileSubjectDto } from "@bindings/FileSubjectDto";
import type { WorkspaceSnapshotDto } from "@bindings/WorkspaceSnapshotDto";
import type { UiTextKey } from "@/i18n/ui-texts";
import { TransportError, type ContextCommands } from "@/transport/transport";
import { entryKey, scopedKey } from "../workspace-selection";

const empty: ContextDraftDto = { name: null, server: null, user: null, namespace: { kind: "keep" } };

type Session = {
  subject: FileSubjectDto;
  target: ContextTargetDto;
  draft: ContextDraftDto;
  detail?: ContextDetailDto;
  problem?: Extract<ContextApplyDto, { kind: "refused" }>;
  stale?: boolean;
  fromLinker?: boolean;
};

type State = { session?: Session; loading?: boolean; busy?: boolean; notice?: UiTextKey; failure?: string };

type Gate = {
  notify: () => void;
  leave: (proceed: () => void) => void;
  refresh: () => void;
};

type Waiting = {
  snapshot?: WorkspaceSnapshotDto;
  entry?: EntryIdDto;
  revision?: string;
  names?: readonly (string | null)[];
  index?: number;
};

export function contextChanged(session?: Session) {
  const draft = session?.draft;
  return !!draft && (draft.name !== null || draft.server !== null || draft.user !== null || draft.namespace.kind !== "keep");
}

export function createContextClient(api: ContextCommands, gate: Gate) {
  const listeners = new Set<() => void>();
  let state: State = {};
  let document: DocumentSummaryDto | undefined;
  let snapshot: WorkspaceSnapshotDto | undefined;
  let waiting: Waiting | undefined;
  let request = 0;

  function update(patch: State) {
    state = { ...state, ...patch };
    gate.notify();
    listeners.forEach((listener) => listener());
  }

  function reset(notice?: UiTextKey) {
    request++;
    waiting = undefined;
    state = {};
    update({ notice });
  }

  function entries() {
    const list = document?.entries.contexts;
    return list?.kind === "available" ? list.rows : [];
  }

  function select(target: ContextTargetDto, options: { notice?: UiTextKey; recovery?: boolean } = {}) {
    if (!document || document.syntaxError || document.entries.contexts.kind !== "available") {
      reset(options.notice);
      return;
    }
    const subject = { id: document.id, revision: document.revision };
    if (target.kind === "existing" && !entries().some(({ id }) => entryKey(id) === entryKey(target.entry))) {
      reset(options.notice);
      return;
    }
    const id = ++request;
    const session: Session = { target, subject, draft: empty };
    const loading = target.kind === "existing";
    state = {};
    update({ session, loading, busy: loading && options.recovery, notice: options.notice });
    if (target.kind === "existing") {
      void api.detail({ subject, entry: target.entry }).then((detail) => {
        if (id === request) update({ loading: false, busy: false, session: { ...session, detail } });
      }, () => {
        if (id === request) update({ loading: false, busy: false, notice: options.notice ?? "context-failed" });
      });
    }
  }

  function published(next?: DocumentSummaryDto, publication?: WorkspaceSnapshotDto) {
    const previous = document;
    document = next;
    snapshot = publication;
    if (previous && (!next || scopedKey(next.id) !== scopedKey(previous.id))) {
      reset(contextChanged(state.session) || state.busy ? "cluster-invalidated" : undefined);
      return;
    }
    if (!next) return;
    if (waiting && waiting.snapshot !== publication && (!waiting.revision || BigInt(next.revision) >= BigInt(waiting.revision))) {
      const completed = waiting;
      waiting = undefined;
      const row = entries().find(({ id, name }) => completed.entry
        ? entryKey(id) === entryKey(completed.entry)
        : completed.index === id.index && completed.names?.includes(name));
      if (row && !state.session?.fromLinker) {
        select({ kind: "existing", entry: row.id }, { notice: state.notice, recovery: true });
      } else {
        reset(state.notice);
      }
      return;
    }

    const { session } = state;
    if (!session || waiting || session.subject.revision === next.revision || session.stale) return;
    // Keep an in-flight mutation bound to its original revision until it replies.
    if (state.busy && !state.loading) return;
    if (!contextChanged(session)) {
      reset();
      return;
    }
    request++;
    update({ session: { ...session, stale: true }, loading: false, busy: false });
  }

  function edit(patch: Partial<ContextDraftDto>) {
    const { session } = state;
    if (!session || session.stale || state.busy) return;
    update({ session: { ...session, draft: { ...session.draft, ...patch }, problem: undefined } });
  }

  function cancel() {
    const { session } = state;
    if (!session || state.busy) return;
    if (session.target.kind === "new") return reset();
    if (session.stale || session.subject.revision !== document?.revision) return reset();
    update({ session: { ...session, draft: empty, problem: undefined } });
  }

  function startLink(subject: FileSubjectDto, server: EntryIdDto, user: EntryIdDto, onCreated?: () => void) {
    gate.leave(() => {
      if (!document || scopedKey(document.id) !== scopedKey(subject.id) || document.revision !== subject.revision) return;
      const id = ++request;
      update({ loading: true, notice: undefined, failure: undefined });
      void api.suggestName({ subject, server, user }).then((reply) => {
        if (id !== request || document?.revision !== subject.revision || scopedKey(document.id) !== scopedKey(subject.id)) return;
        update({ loading: false, session: {
          subject, target: { kind: "new" }, fromLinker: true, draft: { ...empty, name: reply.name, server, user },
        } });
        onCreated?.();
      }, () => {
        if (id === request && document?.revision === subject.revision) update({ loading: false, notice: "context-failed" });
      });
    });
  }

  async function mutate(action: "apply" | "setCurrent" | "undo" | "redo") {
    const { session } = state;
    if (!document || state.busy || session?.stale) return;
    if (session && session.subject.revision !== document.revision) return;
    const subject = { id: document.id, revision: document.revision };
    const id = ++request;
    const target = session?.target.kind === "existing" ? session.target.entry : undefined;
    const index = target ? target.index : action === "apply" ? entries().length : undefined;
    const names = [session?.detail?.relation.entry.name ?? null, session?.draft.name ?? null];
    const stillCurrent = () => id === request;
    update({ busy: true, notice: undefined, failure: undefined });
    try {
      if (action === "apply" || action === "setCurrent") {
        if (!session || (action === "setCurrent" && !target)) return;
        const result = action === "apply" ? await api.apply({ subject, target: session.target, draft: session.draft })
          : await api.setCurrent({ subject, entry: target! });
        if (!stillCurrent()) return;
        if (result.kind === "refused") {
          update({ busy: false, session: { ...session, problem: result } });
          published(document, snapshot);
          return;
        }
        waiting = { snapshot, revision: result.entry.revision, entry: result.entry };
      } else {
        const result = await api[action]({ subject });
        if (!stillCurrent()) return;
        waiting = { snapshot, revision: result.subject.revision, index, names };
      }
    } catch (error) {
      if (!stillCurrent()) return;
      if (error instanceof TransportError) {
        update({ busy: false, notice: "context-failed", failure: error.error.message });
        published(document, snapshot);
      } else {
        waiting = { snapshot, index, names };
        update({ notice: "cluster-uncertain" });
      }
    }
    gate.refresh();
  }

  return {
    api, published, reset, edit, cancel, startLink,
    snapshot: () => state,
    leave(proceed: () => void) { gate.leave(proceed); },
    subscribe(listener: () => void) { listeners.add(listener); return () => listeners.delete(listener); },
    choose(target: ContextTargetDto) { gate.leave(() => select(target)); },
    apply() { if (contextChanged(state.session)) void mutate("apply"); },
    setCurrent() {
      if (state.session?.detail?.canSetCurrent && !contextChanged(state.session)) void mutate("setCurrent");
    },
    history(action: "undo" | "redo") {
      if (action === "undo" ? document?.canUndo : document?.canRedo) gate.leave(() => void mutate(action));
    },
    dismiss() { update({ notice: undefined, failure: undefined }); },
  };
}

export type ContextClient = ReturnType<typeof createContextClient>;
export type ContextSession = Session;
