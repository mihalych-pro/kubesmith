import type { ClusterValue } from "@bindings/ClusterValue";
import type { UserApplyDto } from "@bindings/UserApplyDto";
import type { UserArgumentDto } from "@bindings/UserArgumentDto";
import type { UserDetailDto } from "@bindings/UserDetailDto";
import type { UserEffectDto } from "@bindings/UserEffectDto";
import type { UserEnvironmentDto } from "@bindings/UserEnvironmentDto";
import type { UserFieldDto } from "@bindings/UserFieldDto";
import type { UserInspectionResultDto } from "@bindings/UserInspectionResultDto";
import type { UserPresetDto } from "@bindings/UserPresetDto";
import type { UserPresetPreviewDto } from "@bindings/UserPresetPreviewDto";
import type { UserRevealDto } from "@bindings/UserRevealDto";
import catalog from "@/generated/ui-texts.json";
import { check, checkEntry, checkValue, clusterReply, isText, nullableString } from "./cluster-commands";
import { ClusterTooLarge, type UserEditor, type Material } from "./transport";

const fields: UserFieldDto[] = [
  "user", "name", "token", "token-file", "client-certificate", "client-certificate-data", "client-key",
  "client-key-data", "username", "password", "exec", "exec-command", "exec-api-version", "exec-interactive-mode",
  "exec-install-hint", "exec-provide-cluster-info", "exec-arguments", "exec-environment", "provider", "provider-name",
  "provider-config", "impersonate", "impersonate-uid", "impersonate-groups", "impersonate-extra", "extensions",
];

function checkText(value: ClusterValue<string>) {
  checkValue(value, isText);
}
function list<T>(values: T[], validate: (item: T) => void) {
  check(Array.isArray(values));
  values.forEach(validate);
}
function checkRow(row: UserArgumentDto | UserEnvironmentDto) {
  check(["automatic", "secret", "text"].includes(row.mode));
  checkText(row.value);
}
function argument(row: UserArgumentDto) {
  checkRow(row);
  checkText(row.prefix);
}
function environment(row: UserEnvironmentDto) {
  checkRow(row);
  checkText(row.name);
}
function scalars(item: UserDetailDto | UserPresetPreviewDto) {
  list(item.text, ({ field, value }) => {
    check(fields.includes(field));
    checkText(value);
    if (["token", "password", "client-key-data", "client-certificate-data"].includes(field)) check(value.kind !== "present");
  });
  checkValue(item.provideClusterInfo, (value) => typeof value === "boolean");
}
function effect(item: UserEffectDto) {
  check(fields.includes(item.field) && (item.row === null || (Number.isSafeInteger(item.row) && item.row >= 0)));
}
function detail(item: UserDetailDto) {
  scalars(item);
  check([item.hasExec, item.hasProvider, item.tokenJwt, item.ambiguous, item.modesNeedReview,
    item.environmentPatternsInvalid].every((flag) => typeof flag === "boolean") && nullableString(item.maskedExecYaml));
  checkValue(item.arguments, (rows) => { list(rows, argument); return true; });
  checkValue(item.environment, (rows) => { list(rows, environment); return true; });
  checkValue(item.providerConfig, (rows) => {
    list(rows, (row) => {
      checkText(row.name);
      checkText(row.value);
      check(row.value.kind !== "present" && typeof row.jwt === "boolean");
    });
    return true;
  });
  checkValue(item.groups, (rows) => { list(rows, checkText); return true; });
  checkValue(item.userExtra, (rows) => {
    list(rows, (row) => {
      checkText(row.name);
      checkValue(row.values, (values) => { list(values, checkText); return true; });
    });
    return true;
  });
  for (const names of [item.extensions, item.contexts]) check(names === null || Array.isArray(names) && names.every(nullableString));
  check(Array.isArray(item.extraKeys) && item.extraKeys.every(isText));
  list(item.diagnostics, (item) => {
    effect(item);
    check(["error", "warning", "info"].includes(item.severity) && isText(item.code) && isText(item.message));
  });
}

function inspection(result: UserInspectionResultDto) {
  if (result.kind === "jwt-payload") {
    check(isText(result.payload.formattedJson));
    list(result.payload.claims, (claim) => check(isText(claim.name) && "value" in claim &&
      nullableString(claim.title) && nullableString(claim.help)));
  } else if (result.kind === "jwt-summary") {
    const { alg, typ, kid, signature, expires, notBefore, issuedAt, status } = result.summary;
    check(signature === "unverified" && [alg, typ, kid].every(nullableString) &&
      ["valid", "expired", "expires-soon", "no-expiry", "not-yet-valid", "unreadable"].includes(status));
    for (const time of [expires, notBefore, issuedAt]) {
      check(time.kind === "at" ? isText(time.seconds) && /^-?\d+$/.test(time.seconds) :
        ["unreadable", "absent"].includes(time.kind));
    }
  } else {
    const { certificate, pair } = result.summary;
    check(["incomplete", "match", "mismatch", "unsupported", "encrypted", "unreadable"].includes(pair));
    check(certificate === null || Number.isSafeInteger(certificate.count) && certificate.count > 0 &&
      nullableString(certificate.commonName) && isText(certificate.notBefore) && isText(certificate.notAfter) &&
      typeof certificate.anyExpired === "boolean" && ["valid", "expired", "not-yet-valid"].includes(certificate.status));
  }
}

export function userCommands(
  send: (command: Exclude<keyof UserEditor, "pick" | "copy">, args?: Record<string, unknown>) => Promise<unknown>,
  pick: (kind: Material, signal: AbortSignal) => Promise<unknown>,
): UserEditor {
  return {
    detail: (args) => clusterReply<UserDetailDto>(() => send("detail", args), (item) => {
      checkEntry(item.entry, args.subject, false, args.entry, "user");
      detail(item);
    }),
    apply: (args) => clusterReply<UserApplyDto>(() => send("apply", args), (item) => {
      if (item.kind === "applied") {
        checkEntry(item.entry, args.subject, item.changed, args.target.kind === "existing" ? args.target.entry : undefined, "user");
      } else if (item.kind === "review") {
        check(isText(item.confirmation.ticket) && item.confirmation.ticket.length && item.confirmation.effects.length);
        list(item.confirmation.effects, effect);
      } else {
        check(item.kind === "refused" && fields.includes(item.field) && isText(item.message) &&
          ["unavailable", "required", "duplicate", "invalid", "conflict", "too-large"].includes(item.reason));
      }
    }),
    inspect: (args) => clusterReply<UserInspectionResultDto>(() => send("inspect", args), (item) => {
      check(item.kind === args.inspection.kind);
      inspection(item);
    }),
    reveal: (args) => clusterReply<UserRevealDto>(() => send("reveal", args), (item) => check(isText(item.value))),
    presets: () => clusterReply<UserPresetDto[]>(() => send("presets"), (items) => list(items, (item) => {
      check(item.textKey === "exec-preset-" + item.id && Object.hasOwn(catalog.en, item.textKey));
      list(item.parameters, (p) => check(isText(p.id) && isText(p.textKey) && p.textKey.startsWith("exec-param-") &&
        Object.hasOwn(catalog.en, p.textKey) && [p.required, p.secret, p.certificateData].every((v) => typeof v === "boolean")));
    })),
    preset: (args) => clusterReply<UserPresetPreviewDto>(() => send("preset", args), (item) => {
      scalars(item);
      list(item.arguments, argument);
      list(item.environment, environment);
      check(typeof item.replacesExec === "boolean" && nullableString(item.maskedYaml));
    }),
    async pick(kind, signal) {
      const result = await clusterReply<string | null>(() => pick(kind, signal), (value) => check(nullableString(value)));
      if (result === null || signal.aborted) return null;
      const size = new TextEncoder().encode(result).length;
      if (size > (kind === "token" ? 65536 : 8 * 1024 * 1024)) throw new ClusterTooLarge();
      if (kind !== "token") {
        const pem = result.includes("-----BEGIN ");
        const cleaned = result.replace(/[\r\n]/g, "");
        if (!pem) check(cleaned.length && /^[a-zA-Z0-9+/]+={0,2}$/.test(cleaned) && cleaned.length % 4 === 0);
        if ((pem ? size : cleaned.length / 4 * 3 - (cleaned.endsWith("==") ? 2 : cleaned.endsWith("=") ? 1 : 0)) >
            3 * 1024 * 1024) throw new ClusterTooLarge();
      }
      return result;
    },
    async copy(text) { await navigator.clipboard.writeText(text); },
  };
}
