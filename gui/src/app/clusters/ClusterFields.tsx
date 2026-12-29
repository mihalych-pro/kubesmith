import { useLayoutEffect, useRef } from "react";
import { Switch } from "radix-ui";
import { Input } from "@/components/ui/input";
import { useUiTexts } from "@/i18n/ui-text-context";
import type { UiTextKey } from "@/i18n/ui-texts";
import { WorkspaceHelp } from "../WorkspaceHelp";
import { WorkspaceIcon } from "../WorkspaceIcon";
import { FileButton } from "../files/FileDialogParts";
import type { ClusterClient } from "./cluster-client";
import { changeTo, clear, current, fields, hasCa, keep, title, type Field, type Session } from "./draft";

export type FormProps = { client: ClusterClient; session: Session; disabled: boolean; shared: boolean };

export function Caption({ label, htmlFor }: { label: UiTextKey; htmlFor?: string }) {
  const texts = useUiTexts();
  return <label htmlFor={htmlFor} id={htmlFor ? htmlFor + "-caption" : undefined} className="cluster-caption">{texts.label(label)}
    <WorkspaceHelp content={texts.help(label)}>
      <span className="cluster-help" aria-hidden="true">?</span>
    </WorkspaceHelp>
  </label>;
}

export function Warning({ label }: { label: UiTextKey }) {
  const texts = useUiTexts();
  return <div className="cluster-warning"><WorkspaceIcon name="warning" />
    <p><strong>{texts.label(label)}</strong> · {texts.help(label)}</p></div>;
}

export function Problem({ session, field }: { session: Session; field: Field | "cluster" }) {
  const texts = useUiTexts();
  const key = field === "cluster" ? field : fields[field];
  const problem = session.problem;
  if (problem?.field === key) {
    return <p className="cluster-error" role="alert">{problem.label
      ? texts.label(problem.label) + " · " + texts.help(problem.label) : problem.message}</p>;
  }
  if (field !== "cluster" && session.draft[field].kind !== "keep") return null;
  return session.detail?.diagnostics.filter((item) => item.field === key &&
    !["tls-insecure-with-ca", "tls-insecure", "cluster-ca-file-and-data"].includes(item.code))
    .map((item, index) => <p key={index} className={item.severity === "error" ? "cluster-error" : "workspace-attention"}>
      {item.message}
    </p>);
}

export function TextField({ client, session, field, invalid }: FormProps & {
  field: "name" | "server" | "tlsServerName" | "proxyUrl" | "certificateAuthority";
  invalid?: boolean;
}) {
  const texts = useUiTexts();
  const { detail, draft } = session;
  const original = detail?.[field];
  const hidden = original?.kind === "protected";
  const change = draft[field];
  const value = current(original, change) ?? "";
  const url = field === "server" || field === "proxyUrl";
  const warning = url && (/[?#]/.test(value) ||
    (field === "server" ? detail?.serverQueryOrFragment : detail?.proxyQueryOrFragment));
  const key = fields[field];
  const label = title(key);
  const optional = field !== "name" && field !== "server";
  const input = useRef<HTMLInputElement>(null);
  useLayoutEffect(() => {
    if (hidden && change.kind === "set") input.current?.focus();
  }, [hidden, change.kind]);

  return <div className="cluster-field" id={key + "-group"} role="group" aria-labelledby={key + "-caption"}>
    <Caption label={label} htmlFor={key} />
    {hidden && <div className="cluster-options">
      <strong>{texts.label("cluster-protected")}</strong>
      <FileButton label="cluster-keep" disabled={change.kind === "keep"} onClick={() => client.edit({ [field]: keep })} />
      <FileButton label="cluster-replace" disabled={change.kind === "set"}
        onClick={() => client.edit({ [field]: { kind: "set", value: "" } })} />
      <FileButton label="cluster-clear" disabled={change.kind === "remove"}
        onClick={() => client.edit({ [field]: clear(original) })} />
    </div>}
    {(!hidden || change.kind === "set") && <WorkspaceHelp content={texts.help(label)}>
      <Input ref={input} id={key} value={value} aria-label={texts.label(label)} spellCheck={false} autoComplete="off"
        type={hidden || (url && change.kind === "set") ? "password" : "text"}
        aria-invalid={invalid || session.problem?.field === key || (change.kind === "keep" && original?.kind === "invalid")}
        placeholder={original?.kind === "invalid" ? texts.label("cluster-invalid") : undefined}
        onChange={(event) => {
          const value = event.target.value;
          const next = optional && !value && !hidden ? clear(original) : changeTo(original, value);
          client.edit({ [field]: next });
        }} />
    </WorkspaceHelp>}
    {warning && <Warning label="cluster-url-warning" />}
    <Problem session={session} field={field} />
  </div>;
}

export function Flag({ client, session, field }: FormProps & {
  field: "insecureSkipTlsVerify" | "disableCompression";
}) {
  const texts = useUiTexts();
  const { detail, draft } = session;
  const original = detail?.[field];
  const value = current(original, draft[field]);
  const key = fields[field];
  const label = title(key);
  const tls = field === "insecureSkipTlsVerify";
  const conflict = tls && value && (hasCa(session, "certificateAuthority") || hasCa(session, "certificateAuthorityData"));
  const message = detail?.diagnostics.find((item) => item.code === "tls-insecure-with-ca")?.message;
  const invalid = draft[field].kind === "keep" && original?.kind === "invalid";
  return <div className="cluster-field" id={key + "-group"} role="group" aria-labelledby={key + "-caption"}>
    <div className="cluster-options">
      <WorkspaceHelp content={texts.help(label)}>
        <Switch.Root id={key} className="cluster-switch" aria-label={texts.label(label)}
          checked={value ?? false} aria-invalid={invalid || conflict || session.problem?.field === key}
          onCheckedChange={(checked) => client.edit({ [field]: changeTo(original, checked) })}>
          <Switch.Thumb />
        </Switch.Root>
      </WorkspaceHelp>
      <Caption label={label} htmlFor={key} />
      {value === undefined ? <>
        <small>{texts.label(invalid ? "cluster-invalid" : "cluster-unset")}</small>
        <FileButton label="cluster-off" onClick={() => client.edit({ [field]: changeTo(original, false) })} />
      </> : <FileButton label="cluster-clear" onClick={() => client.edit({ [field]: clear(original) })} />}
    </div>
    {conflict ? <div className="cluster-conflict">
      <WorkspaceIcon name="error" />
      <div>
        <strong>{message ?? texts.label("cluster-tls-conflict")}</strong>
        <p>{texts.help("cluster-tls-conflict")}</p>
        <div className="cluster-options">
          <FileButton label="cluster-disable-skip" icon="check"
            onClick={() => client.edit({ insecureSkipTlsVerify: changeTo(original, false) })} />
          <FileButton label="cluster-remove-ca" icon="remove" onClick={() => client.edit({
            certificateAuthority: clear(detail?.certificateAuthority),
            certificateAuthorityData: clear(detail?.certificateAuthorityData),
          })} />
        </div>
      </div>
    </div> : tls && value && <Warning label="cluster-insecure" />}
    <Problem session={session} field={field} />
  </div>;
}
