import { useLayoutEffect, useRef } from "react";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { useUiTexts } from "@/i18n/ui-text-context";
import { WorkspaceIcon } from "../WorkspaceIcon";
import { WorkspaceHelp } from "../WorkspaceHelp";
import { focusWithoutHelp } from "../focus";
import { Caption, Warning } from "../clusters/ClusterFields";
import { Credentials } from "./Credentials";
import { Exec } from "./Exec";
import { Action, ClearSection, TextField } from "./Fields";
import { ImpersonationRows, Provider } from "./Rows";
import { availableMethods, methods, titles } from "./draft";
import type { UserProps } from "./user-client";

export function UserForm({ disabled, ...props }: UserProps & { disabled: boolean }) {
  const { client, session } = props;
  const { detail, target, method, problem } = session;
  const texts = useUiTexts();
  const form = useRef<HTMLFieldSetElement>(null);
  useLayoutEffect(() => {
    if (target.kind === "new") focusWithoutHelp(form.current?.querySelector("#name"));
  }, [target]);
  useLayoutEffect(() => {
    if (!problem) return;
    const field = form.current?.querySelector<HTMLElement>("#" + problem.field) ??
      form.current?.querySelector<HTMLElement>("[role=alert]");
    field?.scrollIntoView?.({ block: "center" });
    focusWithoutHelp(field);
  }, [problem]);
  function chips(names: (string | null)[] | null) {
    if (!names) return <p>{texts.label("unavailable")}</p>;
    if (!names.length) return <p>{texts.label("user-unused")}</p>;
    return <div className="cluster-options">
      {names.map((name, index) => <span key={index} className="cluster-chip"><bdi>{name ?? texts.label("entry-name-invalid")}</bdi></span>)}
    </div>;
  }
  const name = detail?.text.find(({ field }) => field === "name")?.value;
  return <fieldset className="cluster-form user-form" ref={form} disabled={disabled} data-method={method}>
    <h2 className="workspace-entry-detail-title">
      <span className="workspace-detail-icon"><WorkspaceIcon name="key" /></span>
      <bdi className="workspace-name">{target.kind === "new" ? texts.label("user-add")
        : name?.kind === "present" ? name.value : texts.label("entry-name-invalid")}</bdi>
    </h2>
    {problem && <p role="alert" tabIndex={-1} className="cluster-error"><strong>{texts.label(titles[problem.field])}</strong> · {problem.message}</p>}
    {detail?.diagnostics.map((item, index) => <p key={index} className={item.severity === "error" ? "cluster-error" : "workspace-attention"}>
      {texts.label(titles[item.field])}{item.row !== null && " · " + (item.row + 1)} · {item.message}
    </p>)}
    <TextField {...props} field="name" />
    <div className="cluster-field user-auth-method">
      <Caption label="user-auth-method" />
      <div role="group" aria-label={texts.label("user-auth-method")} className="user-auth-buttons">
        {methods.map((value) => <Action key={value} label={`user-auth-${value}`} pressed={method === value}
          onClick={() => client.patch({ method: value })} />)}
      </div>
      {detail && availableMethods(detail).length > 1 && <Warning label="user-auth-multiple" />}
    </div>
    {method === "token" && <>
      <TextField {...props} field="token" />
      <TextField {...props} field="token-file" />
    </>}
    {method === "certificate" && <Credentials {...props} />}
    {method === "basic" && <>
      <TextField {...props} field="username" />
      <TextField {...props} field="password" />
    </>}
    {method === "provider" && <>
      {!session.draft.clearProvider && <>
        <TextField {...props} field="provider-name" />
        <Provider {...props} />
      </>}
      <ClearSection {...props} section="provider" />
    </>}
    {method === "exec" && <Exec {...props} />}
    {method === "none" && <p>{texts.help("user-auth-method")}</p>}
    <div className="user-disclosures">
      <Collapsible open={!!session.impersonation} onOpenChange={(impersonation) => client.patch({ impersonation })}>
        <WorkspaceHelp content={texts.help("user-impersonation")}>
          <CollapsibleTrigger asChild>
            <Button type="button" variant="ghost"><WorkspaceIcon name="chevron" />{texts.label("user-impersonation")}</Button>
          </CollapsibleTrigger>
        </WorkspaceHelp>
        <CollapsibleContent className="user-stack">
          <TextField {...props} field="impersonate" />
          <TextField {...props} field="impersonate-uid" />
          <ImpersonationRows {...props} />
        </CollapsibleContent>
      </Collapsible>
      {detail && <Collapsible>
        <WorkspaceHelp content={texts.help("AuthInfo.extensions")}>
          <CollapsibleTrigger asChild>
            <Button type="button" variant="ghost"><WorkspaceIcon name="chevron" />{texts.label("AuthInfo.extensions")}</Button>
          </CollapsibleTrigger>
        </WorkspaceHelp>
        <CollapsibleContent>{detail.extensions?.length === 0 ? texts.label("cluster-unset") : chips(detail.extensions)}</CollapsibleContent>
      </Collapsible>}
    </div>
    {detail && <Card className="cluster-card">
      <h3><WorkspaceIcon name="linker" /><Caption label="user-usage" /></h3>
      {detail.ambiguous && <Warning label="user-ambiguous" />}
      {chips(detail.contexts)}
      {!!detail.extraKeys.length && <>
        <Caption label="cluster-extra" />
        {chips(detail.extraKeys)}
      </>}
    </Card>}
  </fieldset>;
}
