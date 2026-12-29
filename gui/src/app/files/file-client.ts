import type { DocumentIdDto } from "@bindings/DocumentIdDto";
import type { FileCommand } from "@bindings/FileCommand";
import type { FileCompletion } from "@bindings/FileCompletion";
import type { FileSelectionPurpose } from "@bindings/FileSelectionPurpose";
import type { FileTicket } from "@bindings/FileTicket";
import type { WorkspaceSnapshotDto } from "@bindings/WorkspaceSnapshotDto";
import { scopedKey } from "@/app/workspace-selection";
import type { UiTextKey } from "@/i18n/ui-texts";
import { type DesktopFiles, isAppError, TransportError } from "@/transport/transport";

type Completion<K extends FileCompletion["kind"]> = Extract<FileCompletion, { kind: K }>;
export type Review = Completion<"preview"> & { dropped: boolean };
export type Plan = Completion<"copies"> & { names: Array<string | null> };
export type Decision = Extract<FileCompletion, { decision: string }>;
export type Prompt = Review | Decision | { kind: "new" | "paste" };
export type Notice = {
  label: UiTextKey;
  path?: string;
  error?: string;
  results?: { path: string; error?: string }[];
};
type State = {
  planning: boolean;
  prompt: Prompt | null;
  plan: Plan | null;
  busy: boolean;
  unix: boolean;
  notice: Notice | null;
};

const initial: State = { planning: false, prompt: null, plan: null, busy: false, unix: false, notice: null };
const abandoned = new WeakSet<DesktopFiles>();

/** One shell owns the native completion slot for one workspace. */
export function createFileClient(host: DesktopFiles | undefined, workspaceId: string, refresh: () => void,
  leave?: (action: () => void) => void) {
  let state = initial;
  let active = false;
  let epoch = 0;
  let notify = () => {};
  let pollTimer: ReturnType<typeof setTimeout>;
  let eventTimer: ReturnType<typeof setTimeout>;
  let lastExit: string | undefined;
  let cancelPlan = false;
  let folderGeneration: string | undefined;
  let snapshot: WorkspaceSnapshotDto | null = null;
  let awaitingSnapshot: WorkspaceSnapshotDto | null = null;
  let selection: DocumentIdDto | undefined;
  let superseded = false;
  let inputs: string[] = [];

  function update(patch: Partial<State>) {
    state = { ...state, ...patch };
    notify();
  }

  function published(next: WorkspaceSnapshotDto, select: (id: DocumentIdDto) => void) {
    if (next.workspaceId !== workspaceId) return;
    snapshot = next;
    if (awaitingSnapshot && next !== awaitingSnapshot) {
      awaitingSnapshot = null;
      update({ busy: false });
    }
    const intent = selection;
    if (intent && next.documents.some((doc) => scopedKey(doc.id) === scopedKey(intent))) {
      select(intent);
      selection = undefined;
    }
    if (!folderGeneration) return;
    const { monitor, progress, startup } = next;
    if (startup.kind === "incomplete" || monitor.kind === "off") {
      folderGeneration = undefined;
      update({ notice: { label: "file-error-folder" }, busy: false });
    } else if ((monitor.kind === "ready" || monitor.kind === "degraded") &&
      BigInt(monitor.generation) >= BigInt(folderGeneration) && !progress.reconciliationPending) {
      folderGeneration = undefined;
      update({ notice: { label: "file-result-folder" }, busy: false });
    }
  }

  function complete(result: FileCompletion, action?: FileCommand, dropped = false) {
    const done = { planning: false, prompt: null, plan: null, busy: false, notice: null };
    switch (result.kind) {
      case "pending":
        return;
      case "reset":
        awaitingSnapshot = snapshot;
        update({ prompt: null, plan: null, busy: !!awaitingSnapshot });
        refresh();
        return;
      case "preview":
        inputs = result.files.map((file) => file.path);
        update({ ...done, prompt: { ...result, dropped } });
        return;
      case "copies":
        if (action?.kind === "plan-copies") {
          update({ busy: false, planning: false, plan: { ...result, names: action.names } });
          if (cancelPlan) void execute({ kind: "cancel", review: action.review });
        }
        return;
      case "validation":
      case "discard":
      case "comparison":
      case "copy-validation":
      case "exit-review":
        update({ ...done, prompt: result });
        return;
      case "cancelled":
      case "exit-granted":
        update(done);
        return;
      case "committed": {
        const first = result.items.find((item) => item.kind === "opened");
        if (!superseded) selection = first?.id;
        const results = result.items.map((item, index) => ({
          path: inputs[index], error: item.kind === "failed" ? item.message : undefined,
        }));
        update({ ...done, notice: results.length === 1 && first
          ? { label: "file-result-opened" }
          : { label: "file-result-batch", results } });
        break;
      }
      case "opened":
        if (!superseded) selection = result.id;
        update({ ...done, notice: { label: "file-result-opened" } });
        break;
      case "folder-queued":
        folderGeneration = result.generation;
        break;
      case "exported":
        update({ ...done, notice: { label: "file-result-exported", path: result.path } });
        break;
      case "saved":
      case "reloaded":
      case "closed":
        update({ ...done, notice: { label: `file-result-${result.kind}` } });
        break;
    }
    refresh();
  }

  async function poll(ticket: FileTicket, generation: number) {
    while (host && active && epoch === generation) {
      if (ticket.workspaceId !== workspaceId) throw new Error();
      const result = await host.poll(ticket);
      if (result.kind !== "pending") return result;
      await new Promise<void>((resume) => { pollTimer = setTimeout(resume, 75); });
    }
  }

  async function recover(generation: number) {
    if (!host) return;
    update({ prompt: null, busy: true, planning: false, plan: null, notice: { label: "file-error-action" } });
    try {
      const result = await poll(await host.reset(), generation);
      if (active && generation === epoch && result?.kind === "reset") complete(result);
    } catch {
      if (!active || generation !== epoch) return;
      // Retry only the reset. A write must never run twice.
      pollTimer = setTimeout(() => void recover(generation), 1000);
    }
  }

  async function execute(request: FileCommand | FileSelectionPurpose, dropped = false) {
    if (!host || !active || state.busy) return;
    const generation = epoch;
    const current = () => active && epoch === generation;
    if (!state.prompt) superseded = false;
    const planning = request.kind === "plan-copies";
    const picking = request.kind === "copy-folder" || request.kind === "save-as" || request.kind === "export";
    cancelPlan = false;
    update({ busy: true, planning, notice: null, ...(!planning && !picking && { prompt: null }) });
    try {
      let action: FileCommand;
      if (request.kind === "open-files" || request.kind === "add-folder" ||
          request.kind === "copy-folder" || request.kind === "export" || request.kind === "save-as") {
        const selected = await host.pick(request);
        if (!current()) return;
        if (!selected) {
          update({ busy: false });
          return;
        }
        if (request.kind !== "copy-folder") update({ prompt: null });
        switch (request.kind) {
          case "open-files":
            action = { kind: "preview", selection: selected.handle };
            break;
          case "copy-folder":
            if (state.prompt?.kind === "preview") {
              update({ busy: false, prompt: { ...state.prompt, folder: selected }, plan: null });
            }
            return;
          case "add-folder":
            action = { kind: "add-folder", selection: selected.handle };
            break;
          default:
            action = { ...request, selection: selected.handle };
        }
      } else {
        action = request;
      }
      const ticket = await host.submit({ workspaceId, action });
      const result = await poll(ticket, generation);
      if (current() && result) complete(result, action, dropped);
    } catch (reason) {
      if (!current()) return;
      if (reason instanceof TransportError && (reason.cause === undefined || isAppError(reason.cause))) {
        if (request.kind === "resolve" && request.decision === lastExit) lastExit = undefined;
        update({ busy: false, planning: false, prompt: null, plan: null, notice: { label: "file-error-action", error: reason.error.message } });
        refresh();
      } else {
        await recover(generation);
      }
    }
  }

  async function events(generation: number) {
    if (!active || !host || generation !== epoch) return;
    try {
      if (!state.busy) {
        const { unix, event } = await host.event();
        if (!active || generation !== epoch) return;
        if (unix !== state.unix) update({ unix });
        if (event?.kind === "drop") {
          const preview = () => execute({ kind: "preview", selection: event.selection.handle }, true);
          if (leave) leave(() => void preview());
          else await preview();
        } else if (event?.kind === "exit-review" && event.decision !== lastExit && !state.busy) {
          lastExit = event.decision;
          update({ prompt: event, plan: null });
          refresh();
        } else if (event?.kind === "error") {
          update({ notice: { label: "file-error-action", error: event.error.message } });
        }
      }
    } catch {
      if (active && generation === epoch) update({ notice: { label: "file-error-action" } });
    }
    if (active && generation === epoch) eventTimer = setTimeout(() => void events(generation), 150);
  }

  function subscribe(listener: () => void) {
    if (!host) return () => {};
    notify = listener;
    active = true;
    const generation = ++epoch;
    // Allow an immediate teardown before requesting a one-use native event.
    queueMicrotask(() => {
      if (!active || generation !== epoch) return;
      if (abandoned.delete(host)) void recover(generation);
      void events(generation);
    });
    return () => {
      active = false;
      notify = () => {};
      clearTimeout(eventTimer);
      clearTimeout(pollTimer);
      if (state.busy || state.prompt) abandoned.add(host);
    };
  }

  return {
    subscribe,
    published,
    getSnapshot: () => state,
    submit: (request: FileCommand | FileSelectionPurpose) => { void execute(request); },
    selected() { selection = undefined; superseded = true; },
    input(kind: "paste" | "new") {
      if (active && !state.busy) {
        superseded = false;
        update({ prompt: { kind }, notice: null });
      }
    },
    explain: (label: UiTextKey) => {
      if (!state.busy && !state.prompt) update({ notice: { label } });
    },
    dismiss: () => { update({ notice: null }); },
    cancel: () => {
      if (state.planning) cancelPlan = true;
      if (state.busy || !state.prompt) return;
      const prompt = state.prompt;
      if (prompt.kind === "preview") void execute({ kind: "cancel", review: prompt.review });
      else if ("decision" in prompt) void execute({ kind: "resolve", decision: prompt.decision, answer: "cancel" });
      else update({ prompt: null });
    },
  };
}

export type FileClient = ReturnType<typeof createFileClient>;
