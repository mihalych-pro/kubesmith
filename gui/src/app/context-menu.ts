import type { Transport } from "@/transport/transport";

/** Elements that keep the native text menu (Cut, Copy, Paste). */
const EDITABLE_SELECTOR = "input, textarea, [contenteditable]:not([contenteditable='false'])";

function blockDefaultMenu(event: MouseEvent) {
  if (event.target instanceof Element && event.target.closest(EDITABLE_SELECTOR) !== null) {
    return;
  }
  event.preventDefault();
}

/**
 * Blocks the default WebView context menu (for example "Reload") in the desktop app.
 * Editable elements keep the native text menu. In a plain browser the function does nothing,
 * so the web mode keeps the menu of the browser.
 * Call it once at startup. It returns a function that removes the listener.
 */
export function installContextMenuGuard(host: Transport["host"]): () => void {
  if (host !== "desktop") {
    return () => undefined;
  }
  document.addEventListener("contextmenu", blockDefaultMenu);
  return () => document.removeEventListener("contextmenu", blockDefaultMenu);
}
