/// <reference types="vite/client" />
import { createHttpTransport } from "@/transport/http";
import type { Transport } from "@/transport/transport";

export { createHttpTransport } from "@/transport/http";
export { isAppError, type Transport, TransportError } from "@/transport/transport";
export { TransportProvider } from "@/transport/TransportProvider";
export { useTransport } from "@/transport/use-transport";

/** Load the native adapter only after the webview sets its host flag. */
export async function createTransport(): Promise<Transport> {
  if (import.meta.env.VITE_BROWSER_ONLY === "true") {
    const { createBrowserOnlyTransport } = await import("@/transport/browser-only");
    return createBrowserOnlyTransport();
  }
  if ("isTauri" in window && window.isTauri === true) {
    const { createTauriTransport } = await import("@/transport/tauri");
    return createTauriTransport();
  }
  return createHttpTransport();
}
