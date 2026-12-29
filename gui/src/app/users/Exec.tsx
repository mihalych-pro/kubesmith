import { Switch } from "radix-ui";
import { WorkspaceHelp } from "@/app/WorkspaceHelp";
import { useUiTexts } from "@/i18n/ui-text-context";
import { Caption, Warning } from "../clusters/ClusterFields";
import { changeTo, clear, current } from "../clusters/draft";
import { Action, ClearSection, TextField } from "./Fields";
import { Arguments, Environment } from "./Rows";
import { Menu, Presets } from "./Presets";
import { editedText, preview, textValue } from "./draft";
import type { UserProps } from "./user-client";

function ExecOptions({ client, session }: UserProps) {
  const texts = useUiTexts();
  const version = textValue(session, "exec-api-version");
  const mode = textValue(session, "exec-interactive-mode");
  const original = (session.preset ?? session.detail)?.provideClusterInfo;
  const checked = current(original, session.draft.provideClusterInfo);
  return <>
    <div className="user-columns">
      <TextField client={client} session={session} field="exec-command" />
      <Menu label="ExecConfig.apiVersion" value={version.value ?? ""}
        options={["v1", "v1beta1"].map((version) => {
          const id = "client.authentication.k8s.io/" + version;
          return { id, label: "ExecConfig.apiVersion", caption: id };
        })}
        select={(value) => client.edit(editedText(session, "exec-api-version", changeTo(version.original, value)))} />
    </div>
    <div className="cluster-field">
      <Caption label="ExecConfig.interactiveMode" />
      <div role="group" aria-label={texts.label("ExecConfig.interactiveMode")} className="user-segments">
        {(["Never", "IfAvailable", "Always"] as const).map((value) =>
          <Action label={`ExecConfig.interactiveMode.enum.${value}`} key={value} pressed={mode.value === value}
            onClick={() => client.edit(editedText(session, "exec-interactive-mode", changeTo(mode.original, value)))} />)}
        {mode.value !== undefined && <Action label="cluster-clear" suffix={texts.label("ExecConfig.interactiveMode")}
          onClick={() => client.edit(editedText(session, "exec-interactive-mode", clear(mode.original)))} />}
      </div>
    </div>
    <div className="user-columns">
      <div className="cluster-options">
        <WorkspaceHelp content={texts.help("ExecConfig.provideClusterInfo")}>
          <Switch.Root id="user-provide" className="cluster-switch" aria-label={texts.label("ExecConfig.provideClusterInfo")}
            checked={checked ?? false} onCheckedChange={(value) => client.edit({ provideClusterInfo: changeTo(original, value) })}>
            <Switch.Thumb />
          </Switch.Root>
        </WorkspaceHelp>
        <Caption label="ExecConfig.provideClusterInfo" htmlFor="user-provide" />
        {checked === undefined ? <>
          <small>{texts.label("cluster-unset")}</small>
          <Action label="cluster-off" onClick={() => client.edit({ provideClusterInfo: changeTo(original, false) })} />
        </> : <Action label="cluster-clear" suffix={texts.label("ExecConfig.provideClusterInfo")}
          onClick={() => client.edit({ provideClusterInfo: clear(original) })} />}
      </div>
      <TextField client={client} session={session} field="exec-install-hint" />
    </div>
  </>;
}

export function Exec(props: UserProps) {
  const { session, client } = props;
  const { draft, detail } = session;
  const texts = useUiTexts();
  return <>
    {detail?.environmentPatternsInvalid && <Warning label="user-exec-env-pattern-problem" />}
    {detail?.modesNeedReview && <>
      <Warning label="user-exec-rebind" />
      <Action label="user-exec-rebind" pressed={draft.reviewModes} onClick={() => client.edit({ reviewModes: !draft.reviewModes })} />
    </>}
    {!draft.clearExec && <div className="user-exec">
      <div className="user-stack">
        <ExecOptions {...props} />
        <Arguments {...props} />
      </div>
      <div className="user-stack">
        <Presets {...props} />
        <Environment {...props} />
      </div>
    </div>}
    <ClearSection {...props} section="exec" />
    {!draft.clearExec && <div className="cluster-field">
      <Caption label="user-exec-preview" />
      <pre aria-label={texts.label("user-exec-preview")} className="user-preview" tabIndex={0}>{preview(session)}</pre>
    </div>}
  </>;
}
