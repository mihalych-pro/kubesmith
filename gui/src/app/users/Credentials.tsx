import { useUiTexts } from "@/i18n/ui-text-context";
import { Caption } from "../clusters/ClusterFields";
import { keep, remove } from "../clusters/draft";
import { Action, MaterialPicker, TextField, ValueInput } from "./Fields";
import { has, set, titles } from "./draft";
import { utc } from "./jwt";
import type { UserProps } from "./user-client";

function Embedded({ client, session, kind }: UserProps & { kind: "certificate" | "key" }) {
  const texts = useUiTexts();
  const certificate = kind === "certificate";
  const field = certificate ? "client-certificate-data" : "client-key-data";
  const label = titles[field];
  const control = certificate ? "certificateData" : "keyData";
  const draft = session.draft[control];
  const present = has(session, field);
  const stored = present && draft.kind === "keep";
  const pending = draft.kind === "set" && draft.value.value.length > 0;
  const pasted = draft.kind === "set" && draft.value.kind === "base64";
  const suffix = texts.label(label);
  const shown = client.snapshot().reveal;
  const reveal = shown?.id === field;
  return <div className="cluster-field">
    <TextField client={client} session={session} field={certificate ? "client-certificate" : "client-key"} />
    <Caption label={label} />
    <div className="cluster-options">
      <small>{texts.label(pending ? "user-import-pending" : stored ? "user-credential-embedded" : "cluster-unset")}</small>
      <MaterialPicker client={client} kind={kind} />
      <Action label="user-credential-paste-encoding" suffix={suffix} disabled={pasted}
        onClick={() => client.edit({ [control]: set({ kind: "base64", value: "" }) })} />
      {stored && !certificate && <Action label={reveal ? "user-hide" : "user-reveal"} suffix={suffix}
        onClick={() => reveal ? client.mask() : client.reveal(field, { kind: "client-key-data" })} />}
      {draft.kind !== "keep" && <Action label="cluster-keep" suffix={suffix} onClick={() => client.edit({ [control]: keep })} />}
      {(stored || pending) && <Action label="cluster-clear" suffix={suffix}
        onClick={() => client.edit({ [control]: present ? remove : keep })} />}
    </div>
    {reveal && <pre className="user-preview" tabIndex={0}>{shown.value}</pre>}
    {pasted && <ValueInput label={label} id={field + "-paste"} client={client} hidden value={draft.value.value}
      onChange={(value) => client.edit({ [control]: set({ kind: "base64", value }) })} />}
  </div>;
}

export function Credentials(props: UserProps) {
  const texts = useUiTexts();
  const { client, session } = props;
  const { credentials } = client.snapshot();
  const cert = credentials?.certificate;
  const pair = credentials?.pair;
  const certificate = has(session, "client-certificate-data");
  const key = has(session, "client-key-data");
  return <>
    <Embedded {...props} kind="certificate" />
    <Embedded {...props} kind="key" />
    {(certificate || key) && <div className="cluster-options">
      <Action label="user-cert-inspect" onClick={client.inspectCredentials} />
    </div>}
    {credentials && <div className="cluster-certificate">
      {cert && <>
        <strong>{texts.label("cluster-cert-count", { count: cert.count })}</strong>
        {cert.commonName && <bdi>{cert.commonName}</bdi>}
        <span>{texts.label("cluster-cert-from")} <time>{utc(cert.notBefore)}</time></span>
        <span>{texts.label("cluster-cert-until")} <time>{utc(cert.notAfter)}</time></span>
        {cert.anyExpired && <strong>{texts.label("cluster-cert-expired")}</strong>}
        {cert.status === "not-yet-valid" && <strong>{texts.label("user-jwt-not-yet-valid")}</strong>}
      </>}
      <strong>{texts.label(pair === "incomplete" ? certificate ? "user-pair-key-missing" : "user-pair-certificate-missing"
        : pair === "match" || pair === "mismatch" || pair === "encrypted" || pair === "unsupported"
          ? `user-pair-${pair}` : "user-pair-unavailable")}</strong>
    </div>}
  </>;
}
