import { useId, type Ref } from "react";
import { WorkspaceHelp } from "@/app/WorkspaceHelp";
import { WorkspaceIcon } from "@/app/WorkspaceIcon";
import { Button } from "@/components/ui/button";
import { useUiTexts } from "@/i18n/ui-text-context";

export function UnavailableAction({ type, buttonRef, browserOnly, shortcut, showHelp, onActivate, onDismiss, disabled = true }: {
  type: "action-settings" | "action-save";
  buttonRef?: Ref<HTMLButtonElement>;
  browserOnly?: boolean;
  shortcut?: { label: string; aria: string };
  showHelp?: boolean;
  onActivate?: (target: HTMLButtonElement) => void;
  onDismiss?: () => void;
  disabled?: boolean;
}) {
  const texts = useUiTexts();
  const description = useId();
  const label = texts.label(type);
  const help = texts.help(type === "action-settings" && !disabled ? (browserOnly ? "browser-vault-title" : "settings-title") : type);
  return (
    <div className="workspace-unavailable">
      <WorkspaceHelp
        content={<>{help}{shortcut && <kbd>{shortcut.label}</kbd>}</>}
        side={type === "action-save" ? "bottom" : "top"}
        forced={showHelp}
        onDismiss={onDismiss}
      >
        <Button
          ref={buttonRef}
          type="button"
          variant="outline"
          size="sm"
          className="workspace-action"
          aria-disabled={disabled || undefined}
          aria-label={label}
          aria-describedby={description}
          aria-keyshortcuts={shortcut?.aria}
          onClick={(event) => {
            if (onActivate) {
              event.preventDefault();
              onActivate(event.currentTarget);
            }
          }}
        >
          <WorkspaceIcon name={type === "action-settings" ? "settings" : "save"} />
          {type === "action-save" && label}
        </Button>
      </WorkspaceHelp>
      <span className="sr-only" id={description}>{help}</span>
    </div>
  );
}
