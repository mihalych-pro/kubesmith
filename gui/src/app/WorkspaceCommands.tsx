import { useId, useRef, type RefObject } from "react";
import type { Control } from "@/app/files/file-controls";
import { defaultFilter } from "cmdk";
import { WorkspaceHelp } from "@/app/WorkspaceHelp";
import { WorkspaceIcon } from "@/app/WorkspaceIcon";
import { addActions, guardEscape, navigationCommands, shortcut, type NavigationCommand } from "@/app/workspace-commands";
import { Button } from "@/components/ui/button";
import { Command, CommandEmpty, CommandInput, CommandItem, CommandList } from "@/components/ui/command";
import { Dialog, DialogClose, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/dropdown-menu";
import { useUiTexts } from "@/i18n/ui-text-context";

export function WorkspaceAdd({ controls, desktop, apple, open, onOpen, onClose, restoreFocus }: {
  desktop: boolean;
  controls?: Control[];
  apple: boolean;
  open: boolean;
  onOpen: (target: HTMLButtonElement | null) => void;
  onClose: () => void;
  restoreFocus: (event: Event) => void;
}) {
  const texts = useUiTexts();
  const description = useId();
  const actions: Control[] = controls ?? addActions.filter((action) => desktop || action.browser)
    .map((action) => ({ ...action, blocked: action.label, run() {} }));
  const uploads = actions.some(({ label }) => label === "web-open" || label === "browser-open");
  const actionsId = useId();
  const button = useRef<HTMLButtonElement>(null);
  const outsideInteraction = useRef(false);
  const keys = shortcut("add", apple);

  return (
    <DropdownMenu modal={false} open={open} onOpenChange={(next) => {
      if (next) onOpen(button.current);
      else onClose();
    }}>
      <div className="workspace-add">
        <WorkspaceHelp content={<>{texts.help("action-add")}<kbd>{keys.label}</kbd></>}>
          <DropdownMenuTrigger ref={button} asChild aria-describedby={description} aria-keyshortcuts={keys.aria}>
            <Button variant="outline" size="sm" className="workspace-action">
              <WorkspaceIcon name="plus" />
              {texts.label("action-add")}
              <WorkspaceIcon name="down" className="workspace-action-chevron" />
            </Button>
          </DropdownMenuTrigger>
        </WorkspaceHelp>
        <span className="sr-only" id={description}>{texts.help("action-add")}</span>
      </div>
      <DropdownMenuContent
        className="workspace-overlay workspace-add-menu"
        data-uploads={uploads || undefined}
        lang={texts.language}
        side="top"
        align="start"
        sideOffset={6}
        collisionPadding={8}
        onInteractOutside={() => { outsideInteraction.current = true; }}
        onCloseAutoFocus={(event) => {
          if (outsideInteraction.current) {
            outsideInteraction.current = false;
            return;
          }
          restoreFocus(event);
        }}
        onEscapeKeyDown={guardEscape}
      >
        {actions.map((action) => (
          <DropdownMenuItem
            key={action.label}
            className="workspace-add-item"
            textValue={texts.label(action.label)}
            aria-label={texts.label(action.label)}
            aria-disabled={!!action.blocked}
            aria-describedby={`${actionsId}-${action.label}`}
            onSelect={(event) => action.blocked ? event.preventDefault() : action.run()}
          >
            <span className="workspace-command-icon">
              <WorkspaceIcon name={!desktop && action.label === "action-open-file" ? "upload" : action.icon} />
            </span>
            <span>
              <span className="workspace-add-item-label">{texts.label(action.label)}</span>
              <span className="workspace-add-item-help" id={`${actionsId}-${action.label}`}>{texts.help(action.blocked ?? action.label)}</span>
            </span>
            {(action.label === "web-open" || action.label === "browser-open") && <kbd>{keys.label}</kbd>}
          </DropdownMenuItem>
        ))}
        {uploads && <p className="web-drop"><WorkspaceIcon name="pointer" />{texts.label("web-drop")}</p>}
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

export function WorkspacePalette({ controls, open, apple, searchRef, onClose, restoreFocus, run }: {
  open: boolean;
  apple: boolean;
  searchRef: RefObject<HTMLInputElement | null>;
  onClose: () => void;
  restoreFocus: (event: Event) => void;
  controls?: Control[];
  run: (command: NavigationCommand) => void;
}) {
  const texts = useUiTexts();
  const keys = shortcut("palette", apple);

  return (
    <Dialog open={open} onOpenChange={(next) => { if (!next) onClose(); }}>
      <DialogContent
        className="workspace-overlay workspace-palette"
        overlayClassName="workspace-dialog-scrim"
        lang={texts.language}
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          searchRef.current?.focus();
        }}
        onCloseAutoFocus={restoreFocus}
        onEscapeKeyDown={guardEscape}
      >
        <DialogHeader className="workspace-palette-header">
          <DialogTitle>{texts.label("command-palette")}</DialogTitle>
          <kbd>{keys.label}</kbd>
          <WorkspaceHelp content={texts.help("action-close")} side="bottom">
            <DialogClose asChild aria-label={texts.label("action-close")}>
              <Button variant="outline" size="icon-sm" className="workspace-action workspace-command-close">
                <WorkspaceIcon name="close" />
              </Button>
            </DialogClose>
          </WorkspaceHelp>
        </DialogHeader>
        <DialogDescription className="sr-only">{texts.help("command-palette")}</DialogDescription>
        <Command
          label={texts.label("command-search")}
          vimBindings={false}
          filter={(_value, query, keywords) => defaultFilter(keywords?.[0] ?? "", query)}
          onKeyDown={(event) => {
            if (event.key === "Enter" && event.repeat) event.preventDefault();
          }}
        >
          <CommandInput
            ref={searchRef}
            placeholder={texts.label("command-search")}
            wrapperClassName="workspace-command-search"
            leadingIcon={<WorkspaceIcon name="search" />}
          />
          <CommandList label={texts.label("command-palette")} className="workspace-command-list">
            <CommandEmpty>{texts.label("command-search-empty")}</CommandEmpty>
            {navigationCommands.map((command) => (
              <CommandItem
                key={command.label}
                value={command.label}
                keywords={[texts.label(command.label)]}
                onSelect={() => run(command.label)}
                className="workspace-command-item"
              >
                <span className="workspace-command-icon"><WorkspaceIcon name={command.icon} /></span>
                {texts.label(command.label)}
              </CommandItem>
            ))}
            {controls?.map(({ label, icon, blocked, run }) => (
              <CommandItem key={label} value={label} keywords={[texts.label(label)]}
                disabled={!!blocked} onSelect={() => { onClose(); run(); }}
                className="workspace-command-item">
                <span className="workspace-command-icon"><WorkspaceIcon name={icon} /></span>
                {texts.label(label)}
                {blocked && <small>{texts.label(blocked)}</small>}
              </CommandItem>
            ))}
          </CommandList>
        </Command>
      </DialogContent>
    </Dialog>
  );
}
