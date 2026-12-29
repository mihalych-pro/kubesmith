import type { ClusterChange } from "@bindings/ClusterChange";
import type { ClusterDetailDto } from "@bindings/ClusterDetailDto";
import type { ClusterDraftDto } from "@bindings/ClusterDraftDto";
import type { ClusterFieldDto } from "@bindings/ClusterFieldDto";
import type { ClusterTargetDto } from "@bindings/ClusterTargetDto";
import type { ClusterValue } from "@bindings/ClusterValue";
import type { FileSubjectDto } from "@bindings/FileSubjectDto";
import type { UiTextKey } from "@/i18n/ui-texts";

export type Source = "certificateAuthority" | "certificateAuthorityData";
export type Field = keyof ClusterDraftDto;
export const fields = {
  name: "name",
  server: "server",
  tlsServerName: "tls-server-name",
  insecureSkipTlsVerify: "insecure-skip-tls-verify",
  certificateAuthority: "certificate-authority",
  certificateAuthorityData: "certificate-authority-data",
  proxyUrl: "proxy-url",
  disableCompression: "disable-compression",
} as const satisfies Record<Field, ClusterFieldDto>;

export function title(field: ClusterFieldDto): UiTextKey {
  if (field === "name") return "NamedCluster.name";
  if (field === "cluster") return "cluster-edit";
  return `Cluster.${field}`;
}

export const keep = { kind: "keep" } as const;
export const remove = { kind: "remove" } as const;
export const initialDraft: ClusterDraftDto = {
  name: keep, server: keep, tlsServerName: keep, insecureSkipTlsVerify: keep,
  certificateAuthority: keep, certificateAuthorityData: keep, proxyUrl: keep, disableCompression: keep,
};

export type Session = {
  subject: FileSubjectDto;
  target: ClusterTargetDto;
  detail?: ClusterDetailDto;
  draft: ClusterDraftDto;
  source: Source;
  stale?: boolean;
  problem?: { field: ClusterFieldDto; message?: string; label?: UiTextKey };
};

export function modified(session?: Session) {
  return !!session && Object.values(session.draft).some((change) => change.kind !== "keep");
}

export function current<T>(original: ClusterValue<T> | undefined, change: ClusterChange<T>) {
  if (change.kind === "set") return change.value;
  return change.kind === "keep" && original?.kind === "present" ? original.value : undefined;
}

export function changeTo<T>(original: ClusterValue<T> | undefined, value: T): ClusterChange<T> {
  return original?.kind === "present" && original.value === value ? keep : { kind: "set", value };
}

export function clear(original?: ClusterValue<unknown>) {
  return original && original.kind !== "absent" ? remove : keep;
}

export function hasCa({ draft, detail }: Session, field: Source) {
  const change = draft[field];
  if (change.kind === "set") return change.value !== "";
  const value = detail?.[field];
  return change.kind === "keep" && !!value && value.kind !== "absent" &&
    (value.kind !== "present" || value.value !== "");
}

// Compute the local review before changing any of the controls.
export function propose(session: Session, patch: Partial<ClusterDraftDto>, source = session.source) {
  const { detail } = session;
  const draft = { ...session.draft, ...patch };
  const effects: ClusterFieldDto[] = [];
  const skip = current(detail?.insecureSkipTlsVerify, session.draft.insecureSkipTlsVerify);
  const enable = !skip && current(detail?.insecureSkipTlsVerify, draft.insecureSkipTlsVerify);
  const path = patch.certificateAuthority?.kind === "set" && !!patch.certificateAuthority.value;
  const data = patch.certificateAuthorityData?.kind === "set" && !!patch.certificateAuthorityData.value.value;

  if (skip && (path || data || (patch.insecureSkipTlsVerify && (hasCa(session, "certificateAuthority") ||
    hasCa(session, "certificateAuthorityData"))))) {
    effects.push("insecure-skip-tls-verify");
    if (path || data) draft.insecureSkipTlsVerify = changeTo(detail?.insecureSkipTlsVerify, false);
  }
  for (const field of ["certificateAuthority", "certificateAuthorityData"] as const) {
    if ((enable || (field === "certificateAuthority" ? data : path)) && hasCa(session, field)) {
      draft[field] = clear(detail?.[field]);
      effects.push(fields[field]);
    } else if (patch[field] && draft[field].kind === "remove" && hasCa(session, field)) {
      effects.push(fields[field]);
    }
  }
  return { next: { ...session, draft, source, problem: undefined }, effects };
}
