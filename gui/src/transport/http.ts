import { userCommands } from "./user-commands";
import { clusterCommands } from "./cluster-commands";
import { contextCommands } from "./context-commands";
import { yamlCommands } from "./yaml-commands";
import { settingsCommands } from "./settings-commands";
import { createBrowserTransfers, pickBrowserFiles } from "@/transport/browser-transfers";
import type { AppInfo } from "@bindings/AppInfo";
import type { WorkspaceChangesArgs } from "@bindings/WorkspaceChangesArgs";
import type { WorkspaceChangesDto } from "@bindings/WorkspaceChangesDto";
import type { WorkspaceSnapshotDto } from "@bindings/WorkspaceSnapshotDto";
import {
  ClusterInterrupted,
  ClusterTooLarge,
  describeFailure,
  internalError,
  isAppError,
  type Transport,
  TransportError,
} from "@/transport/transport";

/** The parsed JSON body, or `undefined` when the body is not JSON. */
async function readJson(response: Response): Promise<unknown> {
  try {
    return (await response.json()) as unknown;
  } catch {
    return undefined;
  }
}

/** Serialize integer handles without rounding them in JavaScript. */
function writeJson(value: unknown): string {
  return JSON.stringify(value, (_key, item: unknown) =>
    typeof item === "bigint" ? `__KUBESMITH_BIGINT_${item.toString()}__` : item,
  ).replace(/"__KUBESMITH_BIGINT_(\d+)__"/g, "$1");
}

/**
 * Makes the transport of the web mode. Each method sends an HTTP request to the route
 * of its command under `/api`.
 * The default `baseUrl` is empty, so the request goes to the origin of the page
 * and the CSP `default-src 'self'` allows it.
 * Tests give their own `fetchFn` instead of the global `fetch`.
 */
export function createHttpTransport(fetchFn: typeof fetch = fetch, baseUrl = ""): Transport {
  async function get<T>(route: string, query?: URLSearchParams): Promise<T> {
    let response: Response;
    try {
      const url = `${baseUrl}${route}${query ? `?${query}` : ""}`;
      response = await fetchFn(url, {
        method: "GET",
        headers: { Accept: "application/json" },
      });
    } catch (reason) {
      throw internalError(describeFailure(reason), reason);
    }

    const body = await readJson(response);
    if (response.ok) {
      if (body === undefined) {
        throw internalError(`GET ${route} returned a body that is not JSON`);
      }
      return body as T;
    }
    // The server sends a failed command as an `AppError` body with status 4xx or 5xx.
    if (isAppError(body)) {
      throw new TransportError(body);
    }
    throw internalError(`GET ${route} failed with status ${response.status}`);
  }

  async function editor(command: string, args?: unknown) {
    const response = await fetchFn(baseUrl + "/api/workspace/" + command, {
      cache: "no-store", redirect: "error", signal: AbortSignal.timeout(30000),
      ...(args ? { method: "POST", headers: { "Content-Type": "application/json" }, body: writeJson(args) }
        : { method: "GET" }),
    });
    if (response.headers.get("Content-Type")?.split(";")[0].trim() !== "application/json" ||
        response.headers.has("Content-Disposition")) throw new ClusterInterrupted();
    const body = await readJson(response);
    if (!response.ok && response.status !== 408 && (response.status < 500 || response.status === 503) &&
        isAppError(body) && Object.keys(body).length === 2) {
      throw new TransportError({ kind: body.kind, message: body.message });
    }
    if (response.status !== 200) throw new ClusterInterrupted();
    return body;
  }

  return {
    host: "browser",
    contexts: contextCommands((command, args) => editor("context/" + command.replaceAll("_", "-"), args)),
    yaml: yamlCommands((command, args) => editor("yaml/" + command.replaceAll("_", "-"), args)),
    settings: settingsCommands((command, args) =>
      editor(command === "detail" ? "settings" : "settings/" + command.replaceAll("_", "-"), args),
    ),
    users: userCommands((command, args) => editor("user/" + command, args), async (kind, signal) => {
      const file = await pickBrowserFiles(signal, false, (files) => files[0]);
      if (!file || signal.aborted) return null;
      if (file.size > (kind === "token" ? 65536 : 8 * 1024 * 1024)) throw new ClusterTooLarge();
      const bytes = await file.arrayBuffer();
      return signal.aborted ? null : new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes);
    }),
    clusters: {
      ...clusterCommands((command, args) => editor("cluster/" + command, args)),
      guardUnload() {
        function warn(event: BeforeUnloadEvent) {
          event.preventDefault();
          event.returnValue = true;
        }
        window.addEventListener("beforeunload", warn);
        return () => window.removeEventListener("beforeunload", warn);
      },
      async pickCa(signal) {
        const file = await pickBrowserFiles(signal, false, (files) => files[0]);
        if (!file || signal.aborted) return null;
        if (file.size > 3 * 1024 * 1024) throw new ClusterTooLarge();
        try {
          const bytes = await file.arrayBuffer();
          if (signal.aborted) return null;
          const pem = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(bytes);
          // Keep unrelated files and other PEM blocks off the wire.
          if (!pem.includes("-----BEGIN CERTIFICATE-----") ||
              /-----BEGIN (?!CERTIFICATE-----)/.test(pem)) throw new ClusterInterrupted();
          return pem;
        } catch {
          throw new ClusterInterrupted();
        }
      },
    },
    transfers: createBrowserTransfers(fetchFn, baseUrl),
    appInfo: () => get<AppInfo>("/api/app-info"),
    workspaceSnapshot: () => get<WorkspaceSnapshotDto>("/api/workspace/snapshot"),
    workspaceChanges(workspaceId, cursor) {
      const args: WorkspaceChangesArgs = { workspaceId, cursor };
      return get<WorkspaceChangesDto>("/api/workspace/changes", new URLSearchParams(args));
    },
  };
}
