import type { ClusterChange } from "@bindings/ClusterChange";
import type { ClusterValue } from "@bindings/ClusterValue";
import type { FileSubjectDto } from "@bindings/FileSubjectDto";
import type { UserArgumentEditDto } from "@bindings/UserArgumentEditDto";
import type { UserDetailDto } from "@bindings/UserDetailDto";
import type { UserDraftDto } from "@bindings/UserDraftDto";
import type { UserEnvironmentEditDto } from "@bindings/UserEnvironmentEditDto";
import type { UserFieldDto } from "@bindings/UserFieldDto";
import type { UserPresetInputDto } from "@bindings/UserPresetInputDto";
import type { UserPresetPreviewDto } from "@bindings/UserPresetPreviewDto";
import type { UserTargetDto } from "@bindings/UserTargetDto";
import type { UiTextKey } from "@/i18n/ui-texts";
import { current, keep } from "../clusters/draft";

export const titles = {
  user: "NamedAuthInfo.user", name: "NamedAuthInfo.name", token: "AuthInfo.token", "token-file": "AuthInfo.tokenFile",
  username: "AuthInfo.username", password: "AuthInfo.password", "client-key": "AuthInfo.client-key",
  "client-key-data": "AuthInfo.client-key-data", "client-certificate": "AuthInfo.client-certificate",
  "client-certificate-data": "AuthInfo.client-certificate-data", exec: "AuthInfo.exec",
  "exec-command": "ExecConfig.command", "exec-arguments": "ExecConfig.args", "exec-environment": "ExecConfig.env",
  "exec-install-hint": "ExecConfig.installHint", "exec-interactive-mode": "ExecConfig.interactiveMode",
  "exec-api-version": "ExecConfig.apiVersion", "exec-provide-cluster-info": "ExecConfig.provideClusterInfo",
  provider: "AuthInfo.auth-provider", "provider-name": "AuthProviderConfig.name", "provider-config": "AuthProviderConfig.config",
  impersonate: "AuthInfo.as", "impersonate-uid": "AuthInfo.as-uid", "impersonate-extra": "AuthInfo.as-user-extra",
  "impersonate-groups": "AuthInfo.as-groups", extensions: "AuthInfo.extensions",
} as const satisfies Record<UserFieldDto, UiTextKey>;

export const methods = ["token", "certificate", "exec", "provider", "basic", "none"] as const;
export type Method = typeof methods[number];

export const empty: UserDraftDto = {
  text: [], certificateData: keep, keyData: keep, provideClusterInfo: keep, arguments: keep, environment: keep,
  providerConfig: keep, groups: keep, userExtra: keep, clearExec: false, clearProvider: false,
  reviewModes: false, preset: null,
};

export interface UserSession {
  subject: FileSubjectDto;
  target: UserTargetDto;
  detail?: UserDetailDto;
  draft: UserDraftDto;
  method: Method;
  impersonation?: boolean;
  stale?: boolean;
  preset?: UserPresetPreviewDto;
  parameters?: UserPresetInputDto;
  custom?: boolean;
  problem?: { field: UserFieldDto; message: string };
}

export function changed(session?: UserSession) {
  if (!session) return false;
  const draft = session.draft;
  return !!(session.parameters || draft.preset || draft.text.length || draft.reviewModes || draft.clearExec ||
    draft.clearProvider || [draft.certificateData, draft.keyData, draft.provideClusterInfo, draft.arguments,
      draft.environment, draft.providerConfig, draft.groups, draft.userExtra].some((item) => item.kind !== "keep"));
}

export function set<T>(value: T): ClusterChange<T> { return { kind: "set", value }; }

export function rows<T>(value?: ClusterValue<T[]>) {
  return value?.kind === "present" ? value.value : [];
}

export function textValue(session: UserSession, field: UserFieldDto) {
  const projection = field.startsWith("exec-") && session.preset ? session.preset : session.detail;
  const original = projection?.text.find((item) => item.field === field)?.value;
  const change = session.draft.text.find((item) => item.field === field)?.change ?? keep;
  return { original, change, value: current(original, change) };
}

export function has(session: UserSession, field: UserFieldDto) {
  const { original, change } = textValue(session, field);
  return change.kind === "set" || (change.kind === "keep" && !!original && original.kind !== "absent");
}

export function availableMethods(detail: UserDetailDto) {
  const fields = detail.text.filter((item) => item.value.kind !== "absent").map((item) => item.field);
  const items: Method[] = [];
  if (fields.includes("token") || fields.includes("token-file")) items.push("token");
  if (fields.some((key) => key.startsWith("client-"))) items.push("certificate");
  if (detail.hasExec) items.push("exec");
  if (detail.hasProvider) items.push("provider");
  if (fields.includes("username") || fields.includes("password")) items.push("basic");
  return items;
}

export function editedText(session: UserSession, field: UserFieldDto, change: ClusterChange<string>) {
  const text = session.draft.text.filter((item) => item.field !== field);
  if (change.kind !== "keep") text.push({ field, change });
  return { text };
}

export function stage(session: UserSession, input: UserPresetInputDto, preset: UserPresetPreviewDto): UserSession {
  const draft = { ...session.draft, preset: input, clearExec: false, arguments: keep, environment: keep,
    provideClusterInfo: keep, text: session.draft.text.filter((item) => !item.field.startsWith("exec-")) };
  return { ...session, draft, parameters: undefined, preset, custom: false, problem: undefined };
}

export function execRows(session: UserSession) {
  const { detail, draft, preset } = session;
  const args = preset?.arguments ?? rows(detail?.arguments);
  const env = preset?.environment ?? rows(detail?.environment);
  function list<T>(change: ClusterChange<T[]>, initial: T[]) {
    return change.kind === "keep" ? initial : change.kind === "remove" ? [] : change.value;
  }
  const argumentsList = list<UserArgumentEditDto>(draft.arguments, args.map((_, original) => ({ original, mode: keep, value: keep })));
  const environment = list<UserEnvironmentEditDto>(draft.environment, env.map((_, original) =>
    ({ original, mode: keep, value: keep, name: keep })));
  return { args, env, argumentsList, environment };
}

export const mask = "••••••••";

// The host alone has the effective patterns. Hide unclassified edits until publication.
export function preview(session: UserSession) {
  const { args, env, argumentsList, environment } = execRows(session);
  const { detail, draft, preset } = session;
  if (draft.clearExec) return "";
  const lines = ["exec:"];
  for (const field of ["exec-api-version", "exec-command", "exec-interactive-mode", "exec-install-hint"] as const) {
    const { value } = textValue(session, field);
    if (has(session, field)) lines.push("  " + titles[field].split(".")[1] + ": " + JSON.stringify(value ?? mask));
  }
  const provide = current((preset ?? detail)?.provideClusterInfo, draft.provideClusterInfo);
  if (provide !== undefined) lines.push("  provideClusterInfo: " + String(provide));
  if (argumentsList.length) lines.push("  args:");
  for (const [index, row] of argumentsList.entries()) {
    const original = row.original === null ? undefined : args[row.original];
    const prefix = original?.prefix.kind === "present" && row.value.kind === "keep" ? original.prefix.value : "";
    const mode = row.mode.kind === "set" ? row.mode.value : original?.mode;
    const value = current(original?.value, row.value);
    const safe = row.value.kind === "keep" && row.original === index && mode !== "secret" &&
      (index === 0 || (argumentsList[index - 1].original === index - 1 && argumentsList[index - 1].value.kind === "keep"));
    lines.push("    - " + JSON.stringify(safe && value !== undefined ? value : prefix + mask));
  }
  if (environment.length) lines.push("  env:");
  for (const row of environment) {
    const name = current(row.original === null ? undefined : env[row.original]?.name, row.name);
    lines.push("    - name: " + JSON.stringify(name ?? mask), "      value: " + JSON.stringify(mask));
  }
  return lines.join("\n");
}

// Keep disabled controls available for a reversal before Apply.
export function submission(draft: UserDraftDto): UserDraftDto {
  const next = { ...draft };
  if (next.clearExec) {
    next.text = next.text.filter(({ field }) => !field.startsWith("exec-"));
    next.preset = null;
    next.provideClusterInfo = next.arguments = next.environment = keep;
    next.reviewModes = false;
  }
  if (next.clearProvider) {
    next.text = next.text.filter(({ field }) => !field.startsWith("provider-"));
    next.providerConfig = keep;
  }
  return next;
}
