import { createContext, useContext, useState, type ReactElement, type ReactNode } from "react";
import { guardEscape } from "@/app/workspace-commands";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useUiTexts } from "@/i18n/ui-text-context";

export const SuppressHelp = createContext(false);

export function WorkspaceHelp({ children, content, side = "top", forced = false, onDismiss }: {
  children: ReactElement;
  content: ReactNode;
  side?: "top" | "right" | "bottom";
  forced?: boolean;
  onDismiss?: () => void;
}) {
  const { language } = useUiTexts();
  const [open, setOpen] = useState(false);
  const suppressed = useContext(SuppressHelp);
  // A native dialog request can leave the pointer over the trigger.
  if (suppressed && open) setOpen(false);

  return (
    <Tooltip open={!suppressed && (forced || open)} onOpenChange={(next) => {
      if (suppressed) return;
      setOpen(next);
      if (!next && forced) onDismiss?.();
    }}>
      <TooltipTrigger asChild onFocus={(event) => {
        if (event.currentTarget.hasAttribute("data-silent-focus")) event.preventDefault();
      }}>{children}</TooltipTrigger>
      <TooltipContent
        className="workspace-overlay workspace-tooltip"
        arrowClassName="workspace-tooltip-arrow"
        lang={language}
        side={side}
        sideOffset={7}
        collisionPadding={8}
        onEscapeKeyDown={guardEscape}
      >
        {content}
      </TooltipContent>
    </Tooltip>
  );
}
