import { useLayoutEffect, useRef } from "react";
import { focusWithoutHelp } from "../focus";
import { RadioGroup } from "radix-ui";
import type { ClusterCertificateDto } from "@bindings/ClusterCertificateDto";
import { Input } from "@/components/ui/input";
import { useUiTexts } from "@/i18n/ui-text-context";
import { FileButton } from "../files/FileDialogParts";
import { WorkspaceHelp } from "../WorkspaceHelp";
import { WorkspaceIcon } from "../WorkspaceIcon";
import { Caption, Problem, TextField, Warning, type FormProps } from "./ClusterFields";
import { clear, current, fields, hasCa, title } from "./draft";

function Certificate({ certificate }: { certificate: ClusterCertificateDto }) {
  const texts = useUiTexts();
  function date(seconds: string) {
    const value = new Date(Number(seconds) * 1000);
    return Number.isNaN(value.getTime()) ? texts.label("unavailable") : value.toISOString().slice(0, 10);
  }
  return <div className="cluster-certificate">
    <WorkspaceIcon name={certificate.expired ? "warning" : "check"} />
    <strong>{texts.label("cluster-cert-count", { count: certificate.count })}</strong>
    {certificate.commonName && <span>{texts.label("cluster-cert-name")} <bdi>{certificate.commonName}</bdi></span>}
    <span>{texts.label("cluster-cert-from")} <time>{date(certificate.notBefore)}</time></span>
    <span>{texts.label("cluster-cert-until")} <time>{date(certificate.notAfter)}</time></span>
    {certificate.expired && <strong className="cluster-error">{texts.label("cluster-cert-expired")}</strong>}
  </div>;
}

export function ClusterAuthority(props: FormProps) {
  const { session, client, shared } = props;
  const texts = useUiTexts();
  const { draft, detail, source } = session;
  const data = draft.certificateAuthorityData;
  const original = detail?.certificateAuthorityData;
  const pathPresent = hasCa(session, "certificateAuthority");
  const dataPresent = hasCa(session, "certificateAuthorityData");
  const skip = current(detail?.insecureSkipTlsVerify, draft.insecureSkipTlsVerify);
  const conflict = skip && (pathPresent || dataPresent);
  const both = pathPresent && dataPresent;
  const pending = data.kind === "set";
  const key = fields.certificateAuthorityData;
  const picker = useRef<HTMLButtonElement>(null);
  const picking = useRef(false);

  useLayoutEffect(() => {
    if (picking.current && !props.disabled) {
      picking.current = false;
      focusWithoutHelp(picker.current);
    }
  }, [props.disabled]);

  return <div className="cluster-authority">
    <div className="cluster-options">
      <Caption label="cluster-ca-source" />
      {conflict && <strong className="cluster-error">{texts.label("cluster-tls-conflict")}</strong>}
    </div>
    {both && <div className="cluster-conflict">
      <WorkspaceIcon name="error" />
      <div>
        <strong>{texts.label("cluster-ca-conflict")}</strong> · {texts.help("cluster-ca-conflict")}
        <div className="cluster-options">
          <FileButton label="cluster-clear-path" onClick={() => client.edit({
            certificateAuthority: clear(detail?.certificateAuthority),
          }, "certificateAuthorityData")} />
          <FileButton label="cluster-clear-data" onClick={() => client.edit({
            certificateAuthorityData: clear(original),
          }, "certificateAuthority")} />
        </div>
      </div>
    </div>}
    <div className="cluster-options">
      <RadioGroup.Root className="cluster-options" aria-label={texts.label("cluster-ca-source")}
        value={source} onValueChange={(value) => {
          if (value === "certificateAuthority" || value === "certificateAuthorityData") client.edit({}, value);
        }}>
        {(["certificateAuthority", "certificateAuthorityData"] as const).map((field) => {
          const label = title(fields[field]);
          return <WorkspaceHelp key={field} content={texts.help(label)}>
            <RadioGroup.Item className="cluster-choice" value={field}>
              <span><RadioGroup.Indicator /></span>{texts.label(label)}
            </RadioGroup.Item>
          </WorkspaceHelp>;
        })}
      </RadioGroup.Root>
      <FileButton buttonRef={picker} label="cluster-ca-import" icon="upload" onClick={() => {
        picking.current = true;
        void client.pickCa();
      }} />
      {(pathPresent || dataPresent) && <FileButton label="cluster-ca-none" onClick={() => client.edit({
        certificateAuthority: clear(detail?.certificateAuthority), certificateAuthorityData: clear(original),
      })} />}
    </div>
    {(source === "certificateAuthority" || pathPresent) &&
      <TextField {...props} field="certificateAuthority" invalid={pathPresent && (both || !!conflict)} />}
    {source === "certificateAuthorityData" && <>
      {pending && data.value.kind === "pem" ? <div id={key} tabIndex={-1} className="cluster-certificate">
        <WorkspaceIcon name="uploaded" />{texts.label("cluster-ca-pending")} · {texts.help("cluster-ca-pending")}
      </div> : <WorkspaceHelp content={texts.help("cluster-ca-paste")}>
        <Input id={key} aria-label={texts.label("cluster-ca-paste")} type="password" autoComplete="off"
          placeholder={texts.label("cluster-ca-paste")} spellCheck={false}
          aria-invalid={both || !!conflict || session.problem?.field === key}
          value={pending ? data.value.value : ""}
          onChange={(event) => {
            const value = event.target.value;
            client.edit({ certificateAuthorityData: value ? { kind: "set", value: { kind: "base64", value } }
              : { kind: "keep" } });
          }} />
      </WorkspaceHelp>}
    </>}
    {original?.kind === "present" && data.kind === "keep" && <Certificate certificate={original.value} />}
    {original?.kind === "invalid" && data.kind === "keep" && <Warning label="cluster-cert-invalid" />}
    {shared && pending && <Warning label="cluster-ca-send" />}
    <Problem session={session} field="certificateAuthorityData" />
  </div>;
}
