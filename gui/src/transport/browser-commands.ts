import { userCommands } from "./user-commands";
import { clusterCommands } from "./cluster-commands";
import { contextCommands } from "./context-commands";
import { yamlCommands } from "./yaml-commands";
import { settingsCommands } from "./settings-commands";
import { pickBrowserFiles } from "./browser-transfers";
import { ClusterInterrupted, ClusterTooLarge } from "./transport";

export function browserCommands(editor: (command: string, args?: unknown) => Promise<unknown>) {
  return {
    contexts: contextCommands((command, args) => editor("context/" + command, args)),
    yaml: yamlCommands((command, args) => editor("yaml/" + command, args)),
    settings: settingsCommands((command, args) => editor("settings/" + command, args)),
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
      async pickCa(signal: AbortSignal) {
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
  };
}
