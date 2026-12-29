import type { UserPresetDto } from "@bindings/UserPresetDto";
import { useEffect, useRef, useState } from "react";
import { WorkspaceHelp } from "@/app/WorkspaceHelp";
import { WorkspaceIcon } from "@/app/WorkspaceIcon";
import { Button } from "@/components/ui/button";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/dropdown-menu";
import { useUiTexts } from "@/i18n/ui-text-context";
import type { UiTextKey } from "@/i18n/ui-texts";
import { focusWithoutHelp } from "../focus";
import { guardEscape } from "../workspace-commands";
import { Caption, Warning } from "../clusters/ClusterFields";
import { Action, ValueInput } from "./Fields";
import type { UserProps } from "./user-client";

export function Menu({ label, value, options, select }: {
  label: UiTextKey; value: string; options: { id: string; label: UiTextKey; caption?: string }[];
  select: (id: string) => void;
}) {
  const texts = useUiTexts();
  const trigger = useRef<HTMLButtonElement>(null);
  const active = options.find((item) => item.id === value);
  return <div className="cluster-field">
    <Caption label={label} />
    <DropdownMenu modal={false}>
      <WorkspaceHelp content={texts.help(label)}>
        <DropdownMenuTrigger ref={trigger} asChild>
          <Button type="button" className="file-button user-menu-trigger" variant="outline" aria-label={texts.label(label)}>
            <bdi>{active ? active.caption ?? texts.label(active.label) : value || texts.label("cluster-unset")}</bdi>
            <WorkspaceIcon name="down" />
          </Button>
        </DropdownMenuTrigger>
      </WorkspaceHelp>
      <DropdownMenuContent className="workspace-overlay user-menu" lang={texts.language} align="start" collisionPadding={8}
        onEscapeKeyDown={guardEscape} onCloseAutoFocus={(event) => {
          // A delayed menu close must not move focus from another field.
          event.preventDefault();
          if (document.activeElement === document.body) focusWithoutHelp(trigger.current);
        }}>
        {options.map((item) => <WorkspaceHelp key={item.id} content={texts.help(item.label)} side="right">
          <DropdownMenuItem onSelect={() => select(item.id)}>
            {item.caption ?? texts.label(item.label)}
            {active === item && <WorkspaceIcon name="check" />}
          </DropdownMenuItem>
        </WorkspaceHelp>)}
      </DropdownMenuContent>
    </DropdownMenu>
  </div>;
}

export function Presets({ client, session }: UserProps) {
  const texts = useUiTexts();
  const [catalog, setCatalog] = useState<UserPresetDto[]>();
  useEffect(() => {
    let current = true;
    client.presets().then((items) => { if (current) setCatalog(items); }, () => { if (current) setCatalog([]); });
    return () => { current = false; };
  }, [client]);
  const input = session.parameters;
  const preset = catalog?.find((item) => item.id === input?.id);
  if (!catalog) return <p role="status">{texts.label("file-result-pending")}</p>;
  if (!catalog.length) return <Warning label="user-unavailable" />;
  return <>
    <Menu label="user-exec-preset" value={input?.id ?? (session.custom ? "custom" : session.draft.preset?.id ?? "custom")}
      options={catalog.map((item) => ({ id: item.id, label: item.textKey as UiTextKey }))}
      select={(id) => {
        const item = catalog.find((item) => item.id === id);
        if (!item || id === input?.id) return;
        // Keep all staged values when the user switches to Custom.
        client.patch(item.id === "custom" ? { custom: true, parameters: undefined } :
          { parameters: { id: item.id, parameters: [] } });
      }} />
    {preset && input && <>
      {preset.parameters.map((param) => {
        const label = param.textKey as UiTextKey;
        const id = param.id;
        const value = input.parameters.find((entry) => entry.id === id)?.value;
        return <div className="cluster-field" key={id}>
          <Caption label={label} htmlFor={id} />
          <ValueInput client={client} label={label} id={id} hidden={param.secret || param.certificateData}
            value={value} onChange={(value) => {
              const parameters = input.parameters.filter((entry) => entry.id !== id);
              if (value) parameters.push({ id, value });
              client.patch({ parameters: { ...input, parameters } });
            }} />
          {param.required && !value && <small>{texts.label("user-field-required")}</small>}
        </div>;
      })}
      <div className="cluster-options">
        <Action label="cluster-cancel" onClick={() => client.patch({ parameters: undefined })} />
        <Action label="user-exec-preset-review" onClick={client.preparePreset}
          disabled={preset.parameters.some((param) => param.required && !input.parameters.some((row) => row.id === param.id))} />
      </div>
    </>}
  </>;
}
