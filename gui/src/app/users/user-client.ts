import type { ClusterBundleDto } from "@bindings/ClusterBundleDto";
import type { DocumentSummaryDto } from "@bindings/DocumentSummaryDto";
import type { EntryIdDto } from "@bindings/EntryIdDto";
import type { UserConfirmationDto } from "@bindings/UserConfirmationDto";
import type { UserCredentialsDto } from "@bindings/UserCredentialsDto";
import type { UserDraftDto } from "@bindings/UserDraftDto";
import type { UserEffectDto } from "@bindings/UserEffectDto";
import type { UserPresetPreviewDto } from "@bindings/UserPresetPreviewDto";
import type { UserSecretFieldDto } from "@bindings/UserSecretFieldDto";
import type { UserTargetDto } from "@bindings/UserTargetDto";
import type { UserTokenFieldDto } from "@bindings/UserTokenFieldDto";
import type { UiTextKey } from "@/i18n/ui-texts";
import { ClusterTooLarge, TransportError, type ClusterCommands, type Material, type UserEditor } from "@/transport/transport";
import { entryKey, scopedKey } from "../workspace-selection";
import { availableMethods, changed, empty, set, stage, submission, type UserSession } from "./draft";
import { localPayload, localSummary, payloadView, summaryView } from "./jwt";
import type { JwtPayload, JwtSummary } from "./JwtInspector";

export type UserReview = {
  kind: "user";
  effects?: UserEffectDto[];
  preset?: UserPresetPreviewDto;
  proceed: () => void;
};

type Inspector = {
  source: string | UserTokenFieldDto;
  summary?: JwtSummary;
  payload?: JwtPayload;
  pending?: boolean;
  notice?: UiTextKey;
};

type State = {
  session?: UserSession;
  busy?: boolean;
  loading?: boolean;
  waiting?: { revision?: string; entry?: EntryIdDto; index?: number };
  notice?: UiTextKey;
  failure?: string;
  inspector?: Inspector;
  credentials?: UserCredentialsDto;
  reveal?: { id: string; value: string };
};

type Gate = {
  notify: () => void;
  leave: (proceed: () => void) => void;
  review: (prompt: UserReview) => void;
  invalidate: () => void;
  refresh: () => void;
};

export function createUserClient(api: UserEditor, history: ClusterCommands, gate: Gate) {
  let state: State = {};
  let document: DocumentSummaryDto | undefined;
  let operation = new AbortController();
  let disclosure = 0;
  let timer: ReturnType<typeof setTimeout>;
  const entries = () => document?.entries.users.kind === "available" ? document.entries.users.rows : [];

  function update(patch: State) {
    state = { ...state, ...patch };
    gate.notify();
  }

  function mask() {
    disclosure++;
    clearTimeout(timer);
    if (state.reveal || state.inspector) update({ reveal: undefined, inspector: undefined });
  }

  function reset(notice?: UiTextKey) {
    operation.abort();
    operation = new AbortController();
    mask();
    state = {};
    update({ notice });
  }

  function select(target: UserTargetDto, notice?: UiTextKey) {
    if (!document || document.entries.users.kind !== "available") return;
    if (target.kind === "existing" && !entries().some((row) => entryKey(row.id) === entryKey(target.entry))) return;
    reset(notice);
    const subject = { id: document.id, revision: document.revision };
    const session: UserSession = { target, subject, draft: empty, method: "token" };
    update({ session, loading: target.kind === "existing" });
    if (target.kind === "new") return;
    const { signal } = operation;
    api.detail({ subject, entry: target.entry }).then((detail) => {
      if (!signal.aborted) update({ loading: false, session: {
        ...session, detail, method: availableMethods(detail)[0] ?? "none",
      } });
    }, () => {
      if (!signal.aborted) update({ loading: false, notice: notice ?? "user-unavailable" });
    });
  }

  function cancel() {
    const session = state.session;
    if (!session || state.busy) return;
    if (session.target.kind === "new") return reset();
    const index = session.target.entry.index;
    const entry = entries().find((row) => row.id.index === index);
    if (entry) select({ kind: "existing", entry: entry.id });
    else reset();
  }

  function published(next?: DocumentSummaryDto) {
    const previous = document;
    document = next;
    if (previous && (!next || scopedKey(previous.id) !== scopedKey(next.id))) {
      gate.invalidate();
      reset(changed(state.session) || state.busy ? "cluster-invalidated" : undefined);
      return;
    }
    if (!next) return;
    const { session, waiting } = state;
    if (waiting) {
      if (waiting.revision && BigInt(next.revision) < BigInt(waiting.revision)) return;
      const item = entries().find(({ id }) => waiting.entry
        ? entryKey(id) === entryKey(waiting.entry) : id.index === waiting.index);
      if (item) select({ kind: "existing", entry: item.id }, state.notice);
      else reset(state.notice);
      return;
    }
    if (!session || session.stale || session.subject.revision === next.revision) return;
    mask();
    if (state.busy) return;
    gate.invalidate();
    if (!changed(session)) return reset();
    update({ session: { ...session, stale: true }, credentials: undefined });
  }

  function patch(changes: Partial<UserSession>) {
    if (!state.session || state.busy || state.session.stale) return;
    mask();
    update({ session: { ...state.session, problem: undefined, ...changes }, notice: undefined, failure: undefined });
  }

  function edit(changes: Partial<UserDraftDto>) {
    if (state.session) patch({ draft: { ...state.session.draft, ...changes } });
  }

  async function mutate(action: "apply" | "undo" | "redo", confirmation: UserConfirmationDto | null = null) {
    const { session } = state;
    if (!document || state.busy || session?.stale || (action === "apply" && (!session || session.parameters))) return;
    mask();
    const { signal } = operation;
    const index = session?.target.kind === "existing" ? session.target.entry.index : entries().length;
    update({ busy: true, notice: undefined, failure: undefined });
    try {
      if (action === "apply") {
        if (!session) return;
        const { subject, target, draft } = session;
        const result = await api.apply({ subject, target, draft: submission(draft), confirmation });
        if (signal.aborted) return;
        if (result.kind === "applied") {
          update({ waiting: { revision: result.entry.revision, entry: result.entry } });
        } else if (result.kind === "review") {
          update({ busy: false });
          gate.review({ kind: "user", effects: result.confirmation.effects,
            proceed: () => void mutate("apply", result.confirmation) });
        } else {
          update({ busy: false, session: { ...session, problem: result } });
        }
      } else {
        const { id, revision } = document;
        const result = await history[action]({ subject: { id, revision } });
        if (signal.aborted) return;
        update({ waiting: { revision: result.subject.revision } });
      }
      published(document);
    } catch (error) {
      if (signal.aborted) return;
      if (error instanceof TransportError) {
        update({ busy: false, notice: "user-failed", failure: error.error.message });
        published(document);
      } else {
        update({ session: undefined, waiting: { index }, notice: "cluster-uncertain" });
      }
    }
    if (state.waiting || state.notice === "user-failed") gate.refresh();
  }

  async function preparePreset() {
    const session = state.session;
    if (!session?.parameters || session.stale || state.busy) return;
    const { signal } = operation;
    const { subject, target, parameters } = session;
    mask();
    update({ busy: true });
    try {
      const preset = await api.preset({ subject, target, preset: parameters });
      if (signal.aborted) return;
      update({ busy: false });
      published(document);
      if (state.session !== session) return;
      gate.review({ kind: "user", preset, proceed: () => patch(stage(session, parameters, preset)) });
    } catch (error) {
      if (!signal.aborted) {
        update({ busy: false, notice: "user-failed", failure: error instanceof TransportError ? error.error.message : undefined });
        published(document);
      }
    }
  }

  async function pick(kind: Material) {
    const session = state.session;
    if (!session || session.stale || state.busy) return;
    mask();
    const { signal } = operation;
    update({ busy: true });
    try {
      const value = await api.pick(kind, signal);
      if (signal.aborted) return;
      update({ busy: false });
      published(document);
      if (value === null || session !== state.session) return;
      if (kind === "token") return openJwt(value);
      const bundle = set<ClusterBundleDto>({ kind: value.includes("-----BEGIN ") ? "pem" : "base64", value });
      edit(kind === "key" ? { keyData: bundle } : { certificateData: bundle });
    } catch (error) {
      if (signal.aborted) return;
      const notice = error instanceof ClusterTooLarge ? kind === "token" ? "user-jwt-limit" : "user-import-limit" :
        kind === "token" ? "user-jwt-invalid" : "user-import-invalid";
      update({ busy: false, notice });
      published(document);
    }
  }

  function scope() {
    const session = state.session;
    return session && !session.stale && !state.busy && session.target.kind === "existing"
      ? { subject: session.subject, entry: session.target.entry } : undefined;
  }

  async function reveal(id: string, field: UserSecretFieldDto | string) {
    mask();
    const request = disclosure;
    const args = scope();
    try {
      const value = typeof field === "string" ? field : args ? (await api.reveal({ ...args, field })).value : undefined;
      if (disclosure !== request || value === undefined) return;
      update({ reveal: { id, value } });
      timer = setTimeout(mask, 30_000);
    } catch {
      if (disclosure === request) update({ notice: "user-unavailable" });
    }
  }

  async function inspectCredentials() {
    const args = scope();
    if (!args) return;
    const { signal } = operation;
    try {
      const result = await api.inspect({ ...args, inspection: { kind: "credentials" } });
      if (!signal.aborted && scope() && result.kind === "credentials") update({ credentials: result.summary });
    } catch {
      if (!signal.aborted && scope()) update({ notice: "user-cert-invalid" });
    }
  }

  async function inspect(source: Inspector["source"], show: boolean) {
    const current = state.inspector;
    if (!current) return;
    try {
      if (typeof source === "string") {
        update({ inspector: { source, summary: current.summary ?? localSummary(source),
          payload: show ? localPayload(source) : undefined } });
      } else {
        const args = scope();
        if (!args) return;
        const kind = show ? "jwt-payload" : "jwt-summary";
        const result = await api.inspect({ ...args, inspection: { kind, field: source } });
        if (state.inspector !== current) return;
        if (result.kind === "jwt-summary") update({ inspector: { source, summary: summaryView(result.summary) } });
        if (result.kind === "jwt-payload") update({ inspector: { source, summary: current.summary, payload: payloadView(result.payload) } });
      }
    } catch (error) {
      if (state.inspector === current) update({ inspector: { source, summary: current.summary,
        notice: error instanceof ClusterTooLarge ? "user-jwt-limit" : "user-jwt-invalid" } });
    }
  }

  function openJwt(source: Inspector["source"]) {
    mask();
    update({ inspector: { source, pending: true } });
    void inspect(source, false);
  }

  return {
    snapshot: () => state, leave: () => gate.leave(() => {}), published, reset, cancel, edit, patch, mask, openJwt,
    presets: () => api.presets(),
    inspectCredentials: () => void inspectCredentials(),
    pick: (kind: Material) => void pick(kind),
    reveal: (id: string, field: UserSecretFieldDto | string) => void reveal(id, field),
    preparePreset: () => void preparePreset(),
    showPayload: () => {
      const item = state.inspector;
      if (!item || item.pending || !item.summary) return;
      update({ inspector: { ...item, pending: true } });
      void inspect(item.source, true);
    },
    hidePayload: () => {
      const item = state.inspector;
      if (item) update({ inspector: { source: item.source, summary: item.summary } });
    },
    copy: (text: string) => {
      const item = state.inspector;
      void api.copy(text).catch(() => {
        if (item && item === state.inspector) update({ inspector: { ...item, notice: "user-copy-failed" } });
      });
    },
    dismiss: () => update({ notice: undefined, failure: undefined }),
    choose(target: UserTargetDto) { gate.leave(() => select(target)); },
    apply: () => void mutate("apply"),
    history(action: "undo" | "redo") {
      if (action === "undo" ? document?.canUndo : document?.canRedo) gate.leave(() => void mutate(action));
    },
  };
}

export type UserClient = ReturnType<typeof createUserClient>;
export type UserProps = { client: UserClient; session: UserSession };
