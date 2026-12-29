import { focusWithoutHelp } from "@/app/focus";
import { useCallback, useEffect, useLayoutEffect, useRef, useState, type RefObject } from "react";
import { isComposing, shortcutKeys, type WorkspaceOverlay } from "@/app/workspace-commands";

export function useWorkspaceOverlays(apple: boolean, fallback: RefObject<HTMLInputElement | null>, save?: () => void) {
  const [overlay, setOverlay] = useState<WorkspaceOverlay | null>(null);
  const dialog = useRef(false);
  const saveAction = useRef(save);
  useLayoutEffect(() => { saveAction.current = save; }, [save]);
  const current = useRef<WorkspaceOverlay | null>(null);
  const invoker = useRef<HTMLElement | null>(null);
  const settings = useRef<HTMLButtonElement>(null);
  const paletteSearch = useRef<HTMLInputElement>(null);

  const open = useCallback((next: WorkspaceOverlay, trigger?: HTMLElement | null) => {
    const previous = current.current;
    if (previous === next) {
      if (next === "palette") paletteSearch.current?.focus();
      return;
    }
    if (previous === null) {
      const active = window.document.activeElement;
      invoker.current = trigger ?? (active instanceof HTMLElement && active !== window.document.body ? active : fallback.current);
    }
    current.current = next;
    setOverlay(next);
    if (next === "settings" && previous === null) settings.current?.focus();
  }, [fallback]);

  const restore = useCallback((event?: Event) => {
    event?.preventDefault();
    if (dialog.current) return;
    // A replacement modal manages its own focus.
    if (current.current === "palette" || current.current === "add") return;
    if (current.current === "settings") {
      settings.current?.focus();
      return;
    }
    const target = invoker.current?.isConnected ? invoker.current : fallback.current;
    invoker.current = null;
    focusWithoutHelp(target);
  }, [fallback]);

  function close(expected: WorkspaceOverlay, focus?: HTMLElement | null) {
    if (current.current !== expected) return;
    if (focus) invoker.current = focus;
    current.current = null;
    setOverlay(null);
  }

  useEffect(() => {
    let composing = false;
    const start = () => { composing = true; };
    const end = () => { composing = false; };

    function onKeyDown(event: KeyboardEvent) {
      const primary = apple ? event.metaKey && !event.ctrlKey : event.ctrlKey && !event.metaKey;
      if (!primary || event.defaultPrevented || event.shiftKey || event.altKey || composing || isComposing(event)) return;
      const key = event.key.toLowerCase();
      if (key === "s" && saveAction.current) {
        event.preventDefault();
        if (!event.repeat && !dialog.current && !current.current) saveAction.current();
        return;
      }
      if (dialog.current) return;
      const entry = (Object.keys(shortcutKeys) as WorkspaceOverlay[]).find((candidate) => shortcutKeys[candidate] === key);
      if (!entry) return;
      event.preventDefault();
      if (!event.repeat) open(entry);
    }

    window.addEventListener("compositionstart", start);
    window.addEventListener("compositionend", end);
    window.addEventListener("blur", end);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("compositionstart", start);
      window.removeEventListener("compositionend", end);
      window.removeEventListener("blur", end);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [apple, open]);

  function showFileDialog() {
    const active = window.document.activeElement;
    if (!dialog.current && !invoker.current && active instanceof HTMLElement && active !== window.document.body) {
      invoker.current = active;
    }
    dialog.current = true;
    current.current = null;
    setOverlay(null);
  }

  function hideFileDialog(event: Event) {
    event.preventDefault();
    if (window.document.querySelector(".file-dialog")) return;
    dialog.current = false;
    restore();
  }

  return { overlay, settings, paletteSearch, open, close, restore, showFileDialog, hideFileDialog };
}
