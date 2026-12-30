import type { EntrySummaryDto } from "@bindings/EntrySummaryDto";
import { Input } from "@/components/ui/input";
import { useUiTexts } from "@/i18n/ui-text-context";
import { FileButton } from "../files/FileDialogParts";
import { WorkspaceHelp } from "../WorkspaceHelp";
import { WorkspaceIcon } from "../WorkspaceIcon";
import { contextChanged, type ContextClient, type ContextSession } from "./context-client";

export function ContextForm({ session, client, disabled, servers, users }: {
  session: ContextSession;
  client: ContextClient;
  disabled: boolean;
  servers: EntrySummaryDto[];
  users: EntrySummaryDto[];
}) {
  const texts = useUiTexts();
  const { detail, draft } = session;
  const name = draft.name ?? detail?.relation.entry.name ?? "";
  const namespace = draft.namespace.kind === "set" ? draft.namespace.value
    : draft.namespace.kind === "remove" ? "" : detail?.relation.namespace ?? "";
  return <fieldset className="context-form" disabled={disabled}>
    <h2 className="workspace-entry-detail-title">
      <span className="workspace-detail-icon"><WorkspaceIcon name="contexts" /></span>
      <bdi className="workspace-name">{session.target.kind === "new" ? texts.label("context-add") : name}</bdi>
    </h2>
    <label className="context-field" htmlFor="context-name">
      <span>{texts.label("NamedContext.name")}</span>
      <WorkspaceHelp content={texts.help("NamedContext.name")}>
        <Input id="context-name" value={name} disabled={detail?.editable === false}
          onChange={(event) => client.edit({ name: event.target.value })} />
      </WorkspaceHelp>
    </label>
    {(["server", "user"] as const).map((field) => {
      const options = field === "server" ? servers : users;
      const key = field === "server" ? "Context.cluster" : "Context.user";
      const current = detail?.relation[field];
      const selected = draft[field] ?? (current?.state.kind === "resolved" ? current.state.entry : undefined);
      return <label className="context-field" key={field} htmlFor={`context-${field}`}>
        <span>{texts.label(key)}</span>
        <WorkspaceHelp content={texts.help(key)}>
          <select id={`context-${field}`} value={selected?.index ?? ""} disabled={detail?.editable === false || !options.length}
            onChange={(event) => {
              const found = options.find((row) => row.id.index === Number(event.target.value));
              if (found) client.edit({ [field]: found.id });
            }}>
            {!selected && <option value="" disabled>{current?.name ?? texts.label(options.length ? key : "unavailable")}</option>}
            {options.map((row) => <option key={row.id.index} value={row.id.index}>
              {row.name ?? texts.label("entry-name-invalid")}
            </option>)}
          </select>
        </WorkspaceHelp>
      </label>;
    })}
    <label className="context-field" htmlFor="context-namespace">
      <span>{texts.label("Context.namespace")}</span>
      <WorkspaceHelp content={texts.help("Context.namespace")}>
        <Input id="context-namespace" placeholder={texts.label("context-namespace-unset")} value={namespace}
          disabled={detail?.editable === false || detail?.namespaceAvailable === false}
          onChange={(event) => client.edit({
            namespace: event.target.value ? { kind: "set", value: event.target.value } : { kind: "remove" },
          })} />
      </WorkspaceHelp>
    </label>
    {session.problem && <p className="context-problem" role="alert">{session.problem.message}</p>}
    {detail?.canSetCurrent && session.target.kind === "existing" && !session.stale &&
      <FileButton label="context-set-current" disabled={contextChanged(session)} onClick={() => client.setCurrent()} />}
  </fieldset>;
}
