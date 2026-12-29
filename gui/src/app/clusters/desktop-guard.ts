import type { DesktopDraft } from "@/transport/transport";

// Serialize the native close check with changes to the draft flag.
export function desktopGuard(host: DesktopDraft | undefined, requested: () => void, failed: () => void) {
  let active = false;
  let polling = false;
  let waiting = false;
  let released = true;
  let pendingFile: (() => void) | undefined;
  let timer: ReturnType<typeof setTimeout>;

  async function poll() {
    if (!host || polling || waiting) return;
    clearTimeout(timer);
    polling = true;
    const sent = active;
    try {
      waiting = await host.draft(sent);
      released = !sent && !waiting;
    } catch {
      pendingFile = undefined;
      failed();
    }
    polling = false;
    if (waiting) {
      pendingFile = undefined;
      requested();
    } else if (active !== sent) {
      void poll();
    } else if (active) {
      timer = setTimeout(() => void poll(), 150);
    } else if (released) {
      const action = pendingFile;
      pendingFile = undefined;
      action?.();
    }
  }

  return {
    set(next: boolean) {
      if (!host || active === next) return;
      active = next;
      if (active) {
        released = false;
        pendingFile = undefined;
        void poll();
      } else {
        // Keep the flag during a direct transition from a draft to a history step.
        queueMicrotask(() => { if (!active && !released) void poll(); });
      }
    },
    file(action: () => void) {
      if (released) action();
      else if (!waiting && !active && !pendingFile) {
        pendingFile = action;
        void poll();
      }
    },
    async answer(discard: boolean) {
      if (!host || !waiting || polling) return;
      polling = true;
      try {
        await host.close(discard);
        released = discard;
      } catch {
        failed();
      }
      waiting = false;
      polling = false;
      if (active || !released) void poll();
    },
  };
}
