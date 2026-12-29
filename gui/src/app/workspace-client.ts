import type { WorkspaceSnapshotDto } from "@bindings/WorkspaceSnapshotDto";
import type { Transport } from "@/transport/transport";

export type WorkspaceState = Readonly<
  {
    /** Changes with the first snapshot and each accepted workspace incarnation. */
    selectionGeneration: number;
  } & (
    | { status: "loading" | "failed"; snapshot: null }
    | { status: "ready" | "stale"; snapshot: WorkspaceSnapshotDto }
  )
>;

/** Schedules one asynchronous poll and returns a function that cancels it. */
export type WorkspacePollScheduler = (poll: () => Promise<void>) => () => void;

const scheduleWorkspacePoll: WorkspacePollScheduler = (poll) => {
  const timer = setTimeout(() => void poll(), 1000);
  return () => clearTimeout(timer);
};

/**
 * Keeps one cached publication. The first subscriber starts reading.
 * The last unsubscribe stops polling and invalidates pending reads.
 */
export function createWorkspaceClient(
  transport: Pick<Transport, "workspaceSnapshot" | "workspaceChanges">,
  schedulePoll: WorkspacePollScheduler = scheduleWorkspacePoll,
) {
  const listeners = new Set<() => void>();
  let state: WorkspaceState = { status: "loading", snapshot: null, selectionGeneration: 0 };
  let generation: symbol | undefined;
  let cancelPoll: (() => void) | undefined;

  function publish(next: WorkspaceState) {
    state = next;
    for (const listener of listeners) {
      listener();
    }
  }

  function invalidate() {
    generation = undefined;
    cancelPoll?.();
    cancelPoll = undefined;
  }

  function accept(snapshot: WorkspaceSnapshotDto) {
    const previous = state.snapshot;
    const sameWorkspace = previous !== null && previous.workspaceId === snapshot.workspaceId;
    if (sameWorkspace && BigInt(snapshot.cursor) < BigInt(previous.cursor)) {
      return;
    }

    // Reset the selection scope in the same update as the new workspace.
    publish({
      status: "ready",
      snapshot,
      selectionGeneration: sameWorkspace ? state.selectionGeneration : state.selectionGeneration + 1,
    });
  }

  async function read(requestGeneration: symbol, since?: WorkspaceSnapshotDto) {
    if (generation !== requestGeneration) {
      return;
    }

    let snapshot: WorkspaceSnapshotDto | undefined;
    try {
      if (since) {
        const changes = await transport.workspaceChanges(since.workspaceId, since.cursor);
        if (generation !== requestGeneration) {
          return;
        }
        if (
          changes.resyncRequired ||
          changes.workspaceId !== since.workspaceId ||
          changes.cursor !== since.cursor ||
          changes.batches.length > 0
        ) {
          snapshot = await transport.workspaceSnapshot();
        }
      } else {
        snapshot = await transport.workspaceSnapshot();
      }
    } catch {
      if (generation === requestGeneration) {
        publish(state.snapshot ? { ...state, status: "stale" } : { ...state, status: "failed" });
      }
      return;
    }

    if (generation !== requestGeneration) {
      return;
    }
    if (snapshot) {
      accept(snapshot);
    }
    if (generation === requestGeneration && state.status === "ready") {
      const current = state.snapshot;
      cancelPoll = schedulePoll(async () => {
        if (generation === requestGeneration) {
          cancelPoll = undefined;
          await read(requestGeneration, current);
        }
      });
    }
  }

  function retry() {
    if (listeners.size === 0) {
      return;
    }
    invalidate();
    const request = Symbol();
    generation = request;
    if (state.status === "failed") {
      publish({ ...state, status: "loading" });
    }
    void read(request);
  }

  return {
    getSnapshot: () => state,
    retry,
    subscribe: (listener: () => void) => {
      const notify = () => listener();
      listeners.add(notify);
      if (listeners.size === 1) {
        retry();
      }
      return () => {
        listeners.delete(notify);
        if (listeners.size === 0) {
          invalidate();
        }
      };
    },
  };
}
