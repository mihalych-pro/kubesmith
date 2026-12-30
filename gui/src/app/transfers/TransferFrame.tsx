import { useLayoutEffect, useRef, type ReactNode } from "react";
import { focusWithoutHelp } from "@/app/focus";
import { isComposing } from "@/app/workspace-commands";
import { Dialog, DialogContent } from "@/components/ui/dialog";
import { useUiTexts } from "@/i18n/ui-text-context";
import type { Prompt } from "./use-browser-transfers";

export function TransferFrame({ prompt, cancel, children, onOpen, onClose }: {
  prompt: Prompt | { kind: "browser-download" };
  onOpen: () => void;
  onClose: (event: Event) => void;
  cancel: () => void;
  children: ReactNode;
}) {
  const panel = useRef<HTMLDivElement>(null);
  const texts = useUiTexts();
  useLayoutEffect(() => {
    function escape(event: KeyboardEvent) {
      if (event.key !== "Escape" || isComposing(event) || event.repeat) return;
      event.stopPropagation();
      event.preventDefault();
      cancel();
    }
    window.addEventListener("keydown", escape, true);
    return () => window.removeEventListener("keydown", escape, true);
  }, [cancel]);

  return (
    <Dialog open onOpenChange={(open) => { if (!open) cancel(); }}>
      <DialogContent ref={panel} className="workspace-overlay file-dialog web-dialog" data-transfer={prompt.kind}
        overlayClassName="workspace-dialog-scrim web-scrim" lang={texts.language}
        onOpenAutoFocus={(event) => {
          event.preventDefault();
          onOpen();
          focusWithoutHelp(panel.current?.querySelector<HTMLElement>("[data-first]"));
        }} onCloseAutoFocus={onClose}>
        {children}
      </DialogContent>
    </Dialog>
  );
}
