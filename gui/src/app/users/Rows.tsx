import type { ClusterChange } from "@bindings/ClusterChange";
import type { ClusterValue } from "@bindings/ClusterValue";
import type { UserArgumentEditDto } from "@bindings/UserArgumentEditDto";
import type { UserEnvironmentEditDto } from "@bindings/UserEnvironmentEditDto";
import type { UserExtraEditDto } from "@bindings/UserExtraEditDto";
import type { UserGroupEditDto } from "@bindings/UserGroupEditDto";
import type { UserModeDto } from "@bindings/UserModeDto";
import type { UserProviderEditDto } from "@bindings/UserProviderEditDto";
import { useLayoutEffect, useRef, type ReactNode } from "react";
import { WorkspaceIcon } from "@/app/WorkspaceIcon";
import { useUiTexts } from "@/i18n/ui-text-context";
import type { UiTextKey } from "@/i18n/ui-texts";
import { Caption } from "../clusters/ClusterFields";
import { keep, current, changeTo } from "../clusters/draft";
import { focusWithoutHelp } from "../focus";
import { Action, listChange, ValueInput } from "./Fields";
import { execRows, rows, set } from "./draft";
import { looksLikeJwt } from "./jwt";
import type { UserProps } from "./user-client";

interface ListProps<T> {
  label: UiTextKey;
  add: UiTextKey;
  values: T[];
  create: () => T;
  change: (values: T[]) => void;
  children: (value: T, index: number, patch: (changes: Partial<T>) => void) => ReactNode;
}

function List<T>({ label, add, values, create, change, children }: ListProps<T>) {
  const texts = useUiTexts();
  const panel = useRef<HTMLDivElement>(null);
  const focus = useRef<number | null>(null);
  useLayoutEffect(() => {
    if (focus.current === null) return;
    const target = panel.current?.children[focus.current + 1]?.querySelector<HTMLElement>("input,button:enabled");
    focus.current = null;
    focusWithoutHelp(target);
    target?.scrollIntoView?.({ block: "nearest" });
  });

  function move(from: number, to: number | null) {
    const next = values.slice();
    const [item] = next.splice(from, 1);
    if (to !== null) next.splice(to, 0, item);
    focus.current = to ?? Math.min(from, next.length);
    change(next);
  }
  return <div role="group" aria-label={texts.label(label)} className="user-list" ref={panel}>
    <Caption label={label} />
    {values.map((row, index) => {
      const suffix = String(index + 1);
      const last = index + 1 === values.length;
      return <div className="user-row" key={index} onKeyDown={(event) => {
        if (!event.altKey || event.nativeEvent.isComposing || event.defaultPrevented) return;
        const delta = event.key === "ArrowUp" ? -1 : event.key === "ArrowDown" ? 1 : 0;
        if (delta && index + delta >= 0 && index + delta < values.length) {
          event.preventDefault();
          move(index, index + delta);
        }
      }}>
        <small>{suffix}</small>
        <div className="user-row-fields">{children(row, index, (patch) =>
          change(values.map((item, position) => position === index ? { ...item, ...patch } : item)))}</div>
        <div className="user-order">
          <Action label="user-list-move-up" suffix={suffix} disabled={!index} onClick={() => move(index, index - 1)}>↑</Action>
          <Action label="user-list-move-down" suffix={suffix} disabled={last} onClick={() => move(index, index + 1)}>↓</Action>
          <Action label="user-list-remove-row" suffix={suffix} onClick={() => move(index, null)}>
            <WorkspaceIcon name="close" />
          </Action>
        </div>
      </div>;
    })}
    <div><Action label={add} onClick={() => { focus.current = values.length; change([...values, create()]); }} /></div>
  </div>;
}

function Mode({ value, change, suffix }: {
  value: UserModeDto; change: (value: UserModeDto) => void; suffix: string;
}) {
  const texts = useUiTexts();
  return <div role="group" className="user-segments" aria-label={texts.label("user-exec-mode") + " " + suffix}>
    {(["automatic", "text", "secret"] as const).map((mode) =>
      <Action key={mode} label={`user-exec-mode-${mode}`} pressed={value === mode} onClick={() => change(mode)} />)}
  </div>;
}

export function Arguments({ session, client }: UserProps) {
  const { args, argumentsList } = execRows(session);
  return <List<UserArgumentEditDto> label="ExecConfig.args" add="user-list-add-arg" values={argumentsList}
    create={() => ({ original: null, mode: set("automatic"), value: set("") })}
    change={(items) => client.edit({ arguments: listChange(items) })}>
    {(row, index, patch) => {
      const old = row.original === null ? undefined : args[row.original];
      const mode = row.mode.kind === "set" ? row.mode.value : old?.mode ?? "automatic";
      const stored = row.value.kind === "keep" && old?.value.kind === "protected";
      const prefix = stored && old.prefix.kind === "present" ? old.prefix.value : "";
      const previous = argumentsList[index - 1];
      const uncertain = row.value.kind !== "keep" || row.original !== index ||
        (index > 0 && (previous.original !== index - 1 || previous.value.kind !== "keep"));
      return <>
        <ValueInput client={client} label="ExecConfig.args" id={"argument-" + index} suffix={String(index + 1)}
          protectedValue={stored} hidden={stored || mode === "secret" || mode === "automatic" && uncertain}
          stored={stored && !session.preset && row.original !== null ? { kind: "argument", row: row.original } : undefined}
          invalid={old?.value.kind === "invalid" && row.value.kind === "keep"} prefix={prefix}
          value={current(old?.value, row.value)} onChange={(value) => patch({ value: changeTo(old?.value, value) })} />
        <Mode value={mode} suffix={String(index + 1)} change={(value) => patch({ mode: set(value) })} />
      </>;
    }}
  </List>;
}

export function Environment({ session, client }: UserProps) {
  const { env, environment } = execRows(session);
  return <List<UserEnvironmentEditDto> label="ExecConfig.env" add="user-list-add-env" values={environment}
    create={() => ({ original: null, mode: set("automatic"), name: set(""), value: set("") })}
    change={(items) => client.edit({ environment: listChange(items) })}>
    {(row, index, patch) => {
      const old = row.original === null ? undefined : env[row.original];
      const mode = row.mode.kind === "set" ? row.mode.value : old?.mode ?? "automatic";
      const stored = row.value.kind === "keep" && old?.value.kind === "protected";
      const suffix = String(index + 1);
      return <>
        <ValueInput client={client} label="ExecEnvVar.name" id={"env-name-" + index} suffix={suffix}
          invalid={old?.name.kind === "invalid" && row.name.kind === "keep"}
          value={current(old?.name, row.name)} onChange={(value) => patch({ name: changeTo(old?.name, value) })} />
        <ValueInput client={client} label="ExecEnvVar.value" id={"env-value-" + index} suffix={suffix}
          protectedValue={stored} hidden={stored || mode === "secret" || mode === "automatic" && (row.name.kind !== "keep" || row.value.kind !== "keep")}
          stored={stored && !session.preset && row.original !== null ? { kind: "environment", row: row.original } : undefined}
          invalid={old?.value.kind === "invalid" && row.value.kind === "keep"}
          value={current(old?.value, row.value)} onChange={(value) => patch({ value: changeTo(old?.value, value) })} />
        <Mode value={mode} suffix={suffix} change={(value) => patch({ mode: set(value) })} />
      </>;
    }}
  </List>;
}

export function Provider({ session, client }: UserProps) {
  const original = rows(session.detail?.providerConfig);
  const change = session.draft.providerConfig;
  const items = change.kind === "set" ? change.value : change.kind === "remove" ? [] :
    original.map((_, original) => ({ original, name: keep, value: keep }));
  return <List<UserProviderEditDto> label="AuthProviderConfig.config" add="user-list-add-provider" values={items}
    create={() => ({ original: null, name: set(""), value: set("") })}
    change={(items) => client.edit({ providerConfig: listChange(items) })}>
    {(row, index, patch) => {
      const old = row.original === null ? undefined : original[row.original];
      const suffix = String(index + 1);
      const name = current(old?.name, row.name);
      const value = current(old?.value, row.value);
      const decode = (name === "id-token" || name === "refresh-token") &&
        (row.value.kind === "keep" ? old?.jwt : value && looksLikeJwt(value));
      return <>
        <ValueInput client={client} label="user-provider-key" id={"provider-name-" + index} suffix={suffix}
          value={name} onChange={(value) => patch({ name: changeTo(old?.name, value) })} />
        <ValueInput client={client} label="user-provider-value" id={"provider-value-" + index} suffix={suffix} hidden
          stored={old?.value.kind === "protected" && row.value.kind === "keep" && row.original !== null
            ? { kind: "provider", row: row.original } : undefined}
          value={value} onChange={(value) => patch({ value: set(value) })} />
        {decode && <Action label="user-jwt-open" onClick={() => client.openJwt(value ?? { kind: "provider", row: row.original! })} />}
      </>;
    }}
  </List>;
}

function Groups({ client, values, change, update, parent }: Pick<UserProps, "client"> & {
  values: ClusterValue<string>[]; change: ClusterChange<UserGroupEditDto[]>;
  update: (items: ClusterChange<UserGroupEditDto[]>) => void; parent?: number;
}) {
  const items = change.kind === "set" ? change.value : change.kind === "remove" ? [] :
    values.map((_, original) => ({ original, value: keep }));
  const label = parent === undefined ? "AuthInfo.as-groups" : "user-extra-value";
  return <List<UserGroupEditDto> label={label} add={parent === undefined ? "user-list-add-group" : "user-list-add-value"}
    values={items} create={() => ({ original: null, value: set("") })} change={(items) => update(listChange(items))}>
    {(row, index, patch) => {
      const old = row.original === null ? undefined : values[row.original];
      return <ValueInput client={client} label={label} id={`group-${parent ?? "main"}-${index}`} suffix={String(index + 1)}
        value={current(old, row.value)} onChange={(value) => patch({ value: changeTo(old, value) })} />;
    }}
  </List>;
}

export function ImpersonationRows({ client, session }: UserProps) {
  const original = rows(session.detail?.userExtra);
  const change = session.draft.userExtra;
  const items = change.kind === "set" ? change.value : change.kind === "remove" ? [] :
    original.map((_, original) => ({ original, name: keep, values: keep }));
  return <>
    <Groups client={client} values={rows(session.detail?.groups)} change={session.draft.groups}
      update={(groups) => client.edit({ groups })} />
    <List<UserExtraEditDto> label="AuthInfo.as-user-extra" add="user-list-add-extra" values={items}
      create={() => ({ original: null, name: set(""), values: set([{ original: null, value: set("") }]) })}
      change={(items) => client.edit({ userExtra: listChange(items) })}>
      {(row, index, patch) => {
        const old = row.original === null ? undefined : original[row.original];
        return <>
          <ValueInput client={client} label="user-extra-key" id={"attribute-" + index} suffix={String(index + 1)}
            value={current(old?.name, row.name)} onChange={(value) => patch({ name: changeTo(old?.name, value) })} />
          <Groups client={client} parent={index} values={rows(old?.values)} change={row.values}
            update={(values) => patch({ values })} />
        </>;
      }}
    </List>
  </>;
}
