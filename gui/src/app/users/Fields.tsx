import type { ClusterChange } from "@bindings/ClusterChange";
import type { UserFieldDto } from "@bindings/UserFieldDto";
import type { UserSecretFieldDto } from "@bindings/UserSecretFieldDto";
import { useLayoutEffect, useRef, type ReactNode } from "react";
import type { Material } from "@/transport/transport";
import { FileButton } from "../files/FileDialogParts";
import { focusWithoutHelp } from "../focus";
import { Input } from "@/components/ui/input";
import { Button } from "@/components/ui/button";
import { WorkspaceHelp } from "@/app/WorkspaceHelp";
import { WorkspaceIcon } from "@/app/WorkspaceIcon";
import { useUiTexts } from "@/i18n/ui-text-context";
import type { UiTextKey } from "@/i18n/ui-texts";
import { Caption } from "../clusters/ClusterFields";
import { keep, remove, changeTo, clear } from "../clusters/draft";
import { editedText, mask, set, textValue, titles } from "./draft";
import { looksLikeJwt } from "./jwt";
import type { UserClient, UserProps } from "./user-client";

export function MaterialPicker({ client, kind }: { client: UserClient; kind: Material }) {
  const button = useRef<HTMLButtonElement>(null);
  const picking = useRef(false);
  const busy = client.snapshot().busy;
  useLayoutEffect(() => {
    if (!busy && picking.current) {
      picking.current = false;
      focusWithoutHelp(button.current);
    }
  }, [busy]);
  return <FileButton buttonRef={button} icon="folder"
    label={kind === "token" ? "user-jwt-select-file" : kind === "certificate" ? "user-cert-import" : "user-key-import"}
    onClick={() => { picking.current = true; client.pick(kind); }} />;
}

export function Action({ label, onClick, children, disabled, pressed, suffix }: {
  label: UiTextKey; onClick: () => void; children?: ReactNode; disabled?: boolean; pressed?: boolean; suffix?: string;
}) {
  const texts = useUiTexts();
  return <WorkspaceHelp content={texts.help(label)}>
    <Button type="button" className="file-button" size="sm" variant="outline" aria-pressed={pressed}
      aria-label={[texts.label(label), suffix].filter(Boolean).join(" ")} disabled={disabled} onClick={onClick}>
      {children ?? texts.label(label)}
    </Button>
  </WorkspaceHelp>;
}

export function ValueInput({ client, id, label, value, onChange, stored, hidden, invalid, prefix = "", suffix, readOnly, protectedValue }: {
  client: UserClient; id: string; label: UiTextKey; value?: string; onChange: (value: string) => void;
  stored?: UserSecretFieldDto; hidden?: boolean; invalid?: boolean; prefix?: string; suffix?: string; readOnly?: boolean; protectedValue?: boolean;
}) {
  const texts = useUiTexts();
  const { reveal, session } = client.snapshot();
  const shown = reveal?.id === id && !session?.stale;
  const masked = hidden && !shown;
  const source = stored ?? value;
  const caption = [texts.label(label), suffix].filter(Boolean).join(" ");
  return <div className="user-value">
    <WorkspaceHelp content={texts.help(label)}>
      <Input id={id} aria-label={caption} type={masked ? "password" : "text"} readOnly={readOnly || (shown && !!stored)}
        spellCheck={false} autoComplete="off" autoCapitalize="none" aria-invalid={invalid}
        className={masked ? "user-masked" : undefined}
        value={shown ? prefix + reveal.value : value ?? ""}
        placeholder={invalid ? texts.label("cluster-invalid") : undefined}
        onChange={(event) => onChange(event.target.value)} />
    </WorkspaceHelp>
    {masked && (stored || value || readOnly || protectedValue) && <span aria-hidden="true">{prefix}{mask}</span>}
    {hidden && source !== undefined && source !== "" &&
      <Action label={shown ? "user-hide" : "user-reveal"} suffix={caption}
        onClick={() => shown ? client.mask() : client.reveal(id, source)}>
        <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.7" aria-hidden="true">
          <path d="M2 12Q12 -3 22 12Q12 27 2 12Z" /><circle cx="12" cy="12" r="3" />
          {shown && <path d="m3 3 18 18" />}
        </svg>
      </Action>}
  </div>;
}

export function TextField({ client, session, field }: UserProps & { field: UserFieldDto }) {
  const texts = useUiTexts();
  const label = titles[field];
  const { original, value, change } = textValue(session, field);
  const hidden = original?.kind === "protected";
  const secret = field === "token" || field === "password";
  const present = change.kind === "set" || (change.kind === "keep" && original && original.kind !== "absent");
  const decode = field === "token" && (change.kind === "keep" ? session.detail?.tokenJwt : value && looksLikeJwt(value));
  const edit = (next: ClusterChange<string>) => client.edit(editedText(session, field, next));
  return <div className="cluster-field">
    <Caption label={label} htmlFor={field} />
    <div className="user-line">
      <ValueInput client={client} label={label} id={field} value={value}
        invalid={session.problem?.field === field || (change.kind === "keep" && original?.kind === "invalid")}
        stored={secret && hidden && change.kind === "keep" ? { kind: field } : undefined}
        hidden={secret || (hidden && change.kind === "keep")} readOnly={hidden && !secret && change.kind === "keep"}
        onChange={(text) => edit(!text && field !== "name" ? clear(original) : changeTo(original, text))} />
      {hidden && change.kind === "keep" && <Action label="cluster-replace" suffix={texts.label(label)} onClick={() => edit(set(""))} />}
      {change.kind !== "keep" && <Action label="cluster-keep" suffix={texts.label(label)} onClick={() => edit(keep)} />}
      {field !== "name" && present && <Action label="cluster-clear" suffix={texts.label(label)}
        onClick={() => edit(clear(original))}><WorkspaceIcon name="close" /></Action>}
      {decode && <Action label="user-jwt-open" onClick={() => client.openJwt(value ?? { kind: "token" })} />}
      {field === "token-file" && <MaterialPicker client={client} kind="token" />}
    </div>
  </div>;
}

export function ClearSection({ client, session, section }: UserProps & { section: "exec" | "provider" }) {
  const texts = useUiTexts();
  const field = section === "exec" ? "clearExec" : "clearProvider";
  const cleared = session.draft[field];
  return <div className="cluster-options">
    <Action label={cleared ? "cluster-keep" : "cluster-clear"} suffix={texts.label(titles[section])}
      onClick={() => client.patch({ draft: { ...session.draft, [field]: !cleared }, parameters: section === "exec" ? undefined : session.parameters })} />
  </div>;
}

export function listChange<T>(values: T[]): ClusterChange<T[]> {
  return values.length ? set(values) : remove;
}
