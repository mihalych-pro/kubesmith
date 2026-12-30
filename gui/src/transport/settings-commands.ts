import type { SettingsEditorResponseDto } from "@bindings/SettingsEditorResponseDto";
import type { SettingsMutationArgs } from "@bindings/SettingsMutationArgs";
import type { SettingsRevisionArgs } from "@bindings/SettingsRevisionArgs";
import type { SettingsSetArgs } from "@bindings/SettingsSetArgs";

export interface SettingsEditor {
  readonly browserLanguage?: {
    subscribe: (listener: () => void) => () => void;
    getSnapshot: () => string;
  };
  detail(): Promise<SettingsEditorResponseDto>;
  set(args: SettingsSetArgs): Promise<SettingsEditorResponseDto>;
  reset(args: SettingsMutationArgs): Promise<SettingsEditorResponseDto>;
  revert(args: SettingsMutationArgs): Promise<SettingsEditorResponseDto>;
  preview(args: SettingsRevisionArgs): Promise<SettingsEditorResponseDto>;
  apply(args: SettingsRevisionArgs): Promise<SettingsEditorResponseDto>;
  cancel(args: SettingsRevisionArgs): Promise<SettingsEditorResponseDto>;
  reload(args: SettingsRevisionArgs): Promise<SettingsEditorResponseDto>;
}

type SettingsCall = (
  command: "detail" | "set" | "reset" | "revert" | "preview" | "apply" | "cancel" | "reload",
  args?: SettingsSetArgs | SettingsMutationArgs | SettingsRevisionArgs,
) => Promise<unknown>;

/** Adapt the shared settings command DTOs to a transport implementation. */
export function settingsCommands(call: SettingsCall): SettingsEditor {
  const command = <T>(name: Parameters<SettingsCall>[0], args?: Parameters<SettingsCall>[1]) =>
    call(name, args) as Promise<T>;
  return {
    detail: () => command<SettingsEditorResponseDto>("detail"),
    set: (args) => command<SettingsEditorResponseDto>("set", args),
    reset: (args) => command<SettingsEditorResponseDto>("reset", args),
    revert: (args) => command<SettingsEditorResponseDto>("revert", args),
    preview: (args) => command<SettingsEditorResponseDto>("preview", args),
    apply: (args) => command<SettingsEditorResponseDto>("apply", args),
    cancel: (args) => command<SettingsEditorResponseDto>("cancel", args),
    reload: (args) => command<SettingsEditorResponseDto>("reload", args),
  };
}
