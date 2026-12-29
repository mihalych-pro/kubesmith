import { useLayoutEffect, useRef } from "react";
import { Card } from "@/components/ui/card";
import { useUiTexts } from "@/i18n/ui-text-context";
import { focusWithoutHelp } from "../focus";
import { WorkspaceIcon } from "../WorkspaceIcon";
import { ClusterAuthority } from "./ClusterAuthority";
import { Caption, Flag, Problem, TextField, Warning, type FormProps } from "./ClusterFields";

export function ClusterForm(props: FormProps) {
  const { session, disabled } = props;
  const { detail, problem, target } = session;
  const texts = useUiTexts();
  const form = useRef<HTMLFieldSetElement>(null);

  useLayoutEffect(() => {
    if (!problem) return;
    const field = form.current?.querySelector<HTMLElement>("#" + problem.field) ??
      form.current?.querySelector<HTMLElement>("#" + problem.field + "-group button:enabled") ??
      form.current?.querySelector<HTMLElement>(".cluster-authority button");
    field?.scrollIntoView?.({ block: "center" });
    focusWithoutHelp(field);
  }, [problem]);
  useLayoutEffect(() => {
    if (target.kind === "new") focusWithoutHelp(form.current?.querySelector("#name"));
  }, [target]);

  function chips(names: (string | null)[] | null, contexts = false) {
    if (!names) return <p>{texts.label("unavailable")}</p>;
    if (!names.length) return <p>{texts.label("cluster-unused")}</p>;
    return <div className="cluster-options">
      {names.map((name, index) => <span key={index} className="cluster-chip">
        {contexts && <WorkspaceIcon name="contexts" />}<bdi>{name ?? texts.label("entry-name-invalid")}</bdi>
      </span>)}
    </div>;
  }

  return <fieldset className="cluster-form" ref={form} disabled={disabled}>
    <h2 className="workspace-entry-detail-title" id="cluster" tabIndex={-1}>
      <span className="workspace-detail-icon"><WorkspaceIcon name="servers" /></span>
      <bdi className="workspace-name">{target.kind === "new" ? texts.label("cluster-add")
        : detail?.name.kind === "present" ? detail.name.value : texts.label("entry-name-invalid")}</bdi>
    </h2>
    <Problem session={session} field="cluster" />
    <TextField {...props} field="name" />
    <TextField {...props} field="server" />
    <TextField {...props} field="tlsServerName" />
    <Flag {...props} field="insecureSkipTlsVerify" />
    <ClusterAuthority {...props} />
    <TextField {...props} field="proxyUrl" />
    <Flag {...props} field="disableCompression" />
    {detail && <Card className="cluster-card">
      <h3><WorkspaceIcon name="linker" /><Caption label="cluster-usage" /></h3>
      {detail.ambiguous && <Warning label="cluster-ambiguous" />}
      {chips(detail.contexts, true)}
      {detail.extensions?.length !== 0 && <>
        <h3><Caption label="Cluster.extensions" /></h3>
        {chips(detail.extensions)}
      </>}
      {detail.extraKeys.length > 0 && <>
        <Warning label="cluster-extra" />
        {chips(detail.extraKeys)}
      </>}
    </Card>}
  </fieldset>;
}
