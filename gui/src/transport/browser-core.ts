import initialize, { BrowserWorkspace } from "@/generated/browser-core/kubesmith_browser_core";
import type { SettingsEditorResponseDto } from "@bindings/SettingsEditorResponseDto";
import type { WorkspaceSnapshotDto } from "@bindings/WorkspaceSnapshotDto";
import { BrowserVaultError } from "./browser-vault";
import { internalError, isAppError, TransferInterrupted, TransportError } from "./transport";

export interface StoredDocument {
  name: string;
  text: string;
}

let loading: ReturnType<typeof initialize> | undefined;

async function start() {
  try {
    await (loading ??= initialize());
    return new BrowserWorkspace();
  } catch {
    loading = undefined;
    throw internalError("Cannot start the browser workspace");
  }
}

function invoke<T>(workspace: BrowserWorkspace, command: string, args?: unknown): T {
  try {
    workspace.set_system_language(navigator.language);
    const json = workspace.call(command, JSON.stringify(args ?? {}), Math.floor(Date.now() / 1000));
    const reply = JSON.parse(json) as { ok: T } | { error: unknown };
    if ("error" in reply && isAppError(reply.error)) {
      throw new TransportError({ kind: reply.error.kind, message: reply.error.message });
    }
    if ("ok" in reply) return reply.ok;
  } catch (error) {
    // Drop runtime errors. Their messages can contain document text.
    if (error instanceof TransportError) throw error;
  }
  throw internalError("Browser workspace command failed");
}

/** Keep all commands on one workspace, including after a vault restore. */
export class BrowserCore {
  private workspace?: BrowserWorkspace;
  private starting?: Promise<BrowserWorkspace>;

  private active() {
    if (!this.workspace) throw new BrowserVaultError("unavailable");
    return this.workspace;
  }

  private async ready() {
    try {
      this.workspace ??= await (this.starting ??= start());
    } finally {
      this.starting = undefined;
    }
  }

  async call<T>(command: string, args?: unknown, signal?: AbortSignal): Promise<T> {
    await this.ready();
    if (signal?.aborted) throw new TransferInterrupted();
    return invoke<T>(this.active(), command, args);
  }

  settingsToml(): string {
    return invoke(this.active(), "settings/dump");
  }

  async dump() {
    await this.ready();
    return {
      settingsToml: this.settingsToml(),
      documents: invoke<StoredDocument[]>(this.active(), "dump"),
    };
  }

  async restore(toml: string, documents: StoredDocument[]): Promise<SettingsEditorResponseDto> {
    await this.ready();
    const current = this.active();
    if (!documents.length) return invoke(current, "settings/restore", { toml });
    if (invoke<WorkspaceSnapshotDto>(current, "snapshot").documents.length) {
      throw new BrowserVaultError("occupied");
    }

    // Replace the empty workspace only after all uploads succeed.
    const next = new BrowserWorkspace(toml);
    try {
      const { workspaceId } = invoke<WorkspaceSnapshotDto>(next, "snapshot");
      for (const { name, text } of documents) {
        invoke(next, "upload", { workspaceId, displayName: name, text, acknowledgeShared: true });
      }
      const settings = invoke<SettingsEditorResponseDto>(next, "settings/detail");
      this.workspace = next;
      current.free();
      return settings;
    } catch (error) {
      next.free();
      throw error;
    }
  }
}
