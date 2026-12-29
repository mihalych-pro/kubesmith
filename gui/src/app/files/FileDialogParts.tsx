import type { ReactNode, Ref } from "react";
import { WorkspaceHelp } from "@/app/WorkspaceHelp";
import { WorkspaceIcon } from "@/app/WorkspaceIcon";
import { Button } from "@/components/ui/button";
import { DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { useUiTexts } from "@/i18n/ui-text-context";
import type { UiTextKey } from "@/i18n/ui-texts";

type DialogClient = {
  cancel: () => void;
  getSnapshot: () => { busy: boolean; planning?: boolean };
};

type Icon = Parameters<typeof WorkspaceIcon>[0]["name"];

export function FileButton({ buttonRef, label, onClick, primary, disabled, icon, focus, count, name, children }: {
  buttonRef?: Ref<HTMLButtonElement>;
  label: UiTextKey;
  onClick: () => void;
  primary?: boolean;
  disabled?: boolean;
  icon?: Icon;
  focus?: boolean;
  count?: number;
  name?: string;
  children?: ReactNode;
}) {
  const texts = useUiTexts();
  const caption = texts.label(label, name !== undefined ? { name } : count === undefined ? {} : { count });
  return (
    <WorkspaceHelp content={texts.help(label)}>
      <Button ref={buttonRef} type="button" className="file-button" size="sm" variant={primary ? "default" : "outline"}
        aria-label={caption} disabled={disabled} onClick={onClick} data-first={focus || undefined}>
        {icon && <WorkspaceIcon name={icon} />}
        {children ?? caption}
      </Button>
    </WorkspaceHelp>
  );
}

export function Header({ title, description, icon, client }: {
  title: string;
  description: string;
  icon: Icon;
  client: DialogClient;
}) {
  const texts = useUiTexts();
  return (
    <DialogHeader className="file-header">
      <span className="file-dialog-icon"><WorkspaceIcon name={icon} /></span>
      <div>
        <DialogTitle><bdi>{title}</bdi></DialogTitle>
        <DialogDescription>{description}</DialogDescription>
      </div>
      <WorkspaceHelp content={texts.help("action-close")} side="bottom">
        <Button type="button" variant="ghost" size="icon-sm" className="file-dismiss" disabled={client.getSnapshot().busy}
          aria-label={texts.label("action-close")} onClick={client.cancel}>
          <WorkspaceIcon name="close" />
        </Button>
      </WorkspaceHelp>
    </DialogHeader>
  );
}

export function Footer({ client, children, note, focusCancel }: {
  client: DialogClient;
  children: ReactNode;
  note?: ReactNode;
  focusCancel?: boolean;
}) {
  const texts = useUiTexts();
  const { busy, planning } = client.getSnapshot();
  return (
    <footer className="file-footer">
      <span role="status">{busy ? texts.label("file-result-pending") : note}</span>
      <FileButton label="file-action-cancel" onClick={client.cancel} disabled={busy && !planning} focus={focusCancel} />
      {children}
    </footer>
  );
}
