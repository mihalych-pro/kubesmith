import { useRef } from "react";
import { focusWithoutHelp } from "@/app/focus";
import type { Control } from "@/app/files/file-controls";
import type { FileClient } from "@/app/files/file-client";
import { WorkspaceHelp } from "@/app/WorkspaceHelp";
import { WorkspaceIcon } from "@/app/WorkspaceIcon";
import { guardEscape } from "@/app/workspace-commands";
import { Button } from "@/components/ui/button";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/dropdown-menu";
import { useUiTexts } from "@/i18n/ui-text-context";

export function FileTools({ actions, apple }: { actions: Control[]; apple: boolean }) {
  const texts = useUiTexts();
  const menu = useRef<HTMLButtonElement>(null);
  const visible = actions.some(({ label }) => label === "web-server-save") ? 3 : 2;
  const extra = actions.slice(visible);
  return (
    <div className="file-tools">
      {actions.slice(0, visible).map(({ label, icon, blocked, run }) => (
        <WorkspaceHelp key={label} content={texts.help(blocked ?? label)} side="bottom">
          <Button
            size="sm" variant="outline" className="workspace-action" data-action={label}
            aria-keyshortcuts={label === "web-download" || label === "file-action-save" ? apple ? "Meta+S" : "Control+S" : undefined}
            aria-label={texts.label(label)} aria-disabled={!!blocked}
            onClick={blocked ? undefined : run}
          >
            <WorkspaceIcon name={icon} />
            <span>{texts.label(label)}</span>
          </Button>
        </WorkspaceHelp>
      ))}
      {extra.length > 0 && (
        <DropdownMenu modal={false}>
          <WorkspaceHelp content={texts.help("file-action-menu")} side="bottom">
            <DropdownMenuTrigger asChild>
              <Button ref={menu} variant="outline" size="icon-sm" className="workspace-action" aria-label={texts.label("file-action-menu")}>
                <WorkspaceIcon name="down" />
              </Button>
            </DropdownMenuTrigger>
          </WorkspaceHelp>
          <DropdownMenuContent className="workspace-overlay workspace-add-menu" align="end" collisionPadding={8}
            lang={texts.language} onEscapeKeyDown={guardEscape}
            onCloseAutoFocus={(event) => {
              event.preventDefault();
              if (!window.document.querySelector(".file-dialog")) focusWithoutHelp(menu.current);
            }}>
            {extra.map(({ label, blocked, run, icon }) => (
              <DropdownMenuItem key={label} textValue={texts.label(label)} aria-label={texts.label(label)}
                aria-disabled={!!blocked} className="workspace-add-item"
                onSelect={(event) => {
                  if (blocked) return event.preventDefault();
                  focusWithoutHelp(menu.current);
                  run();
                }}>
                <span className="workspace-command-icon"><WorkspaceIcon name={icon} /></span>
                <span>
                  <span className="workspace-add-item-label">{texts.label(label)}</span>
                  <span className="workspace-add-item-help">{texts.help(blocked ?? label)}</span>
                </span>
              </DropdownMenuItem>
            ))}
          </DropdownMenuContent>
        </DropdownMenu>
      )}
    </div>
  );
}

export function FileNotice({ client }: { client: FileClient }) {
  const texts = useUiTexts();
  const { busy, notice, prompt } = client.getSnapshot();
  if (prompt || (!busy && !notice)) return null;
  return (
    <div role="status" className="file-notice">
      {notice && <div>
        <strong>{texts.label(notice.label)}</strong>
        {notice.path && <bdi>{notice.path}</bdi>}
        {notice.error && <p>{notice.error}</p>}
        {notice.results?.map(({ path, error }, index) => (
          <p key={index}><bdi>{path}</bdi> · {error ?? texts.label("file-result-opened")}</p>
        ))}
      </div>}
      {busy ? texts.label("file-result-pending") : (
        <WorkspaceHelp content={texts.help("action-close")}>
          <Button size="icon-sm" variant="outline" className="workspace-action" onClick={client.dismiss} aria-label={texts.label("action-close")}>
            <WorkspaceIcon name="close" />
          </Button>
        </WorkspaceHelp>
      )}
    </div>
  );
}
