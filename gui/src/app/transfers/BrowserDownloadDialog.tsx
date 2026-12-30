import { FileButton, Footer, Header } from "@/app/files/FileDialogParts";
import { WorkspaceIcon } from "@/app/WorkspaceIcon";
import { useUiTexts } from "@/i18n/ui-text-context";
import type { BrowserLocalFiles } from "@/transport/transport";
import { TransferFrame } from "./TransferFrame";

export function BrowserDownloadDialog({ files, reviewed, close, onOpen, onClose }: {
  files: BrowserLocalFiles;
  reviewed: NonNullable<BrowserLocalFiles["current"]>;
  close: () => void;
  onOpen: () => void;
  onClose: (event: Event) => void;
}) {
  const texts = useUiTexts();
  const client = { cancel: close, getSnapshot: () => ({ busy: false }) };

  function confirm() {
    close();
    // A replacement file can have the same name and revision.
    if (files.current !== reviewed) return;
    const url = URL.createObjectURL(files.export(false));
    try {
      const link = document.createElement("a");
      link.href = url;
      link.download = reviewed.name;
      link.click();
    } finally {
      URL.revokeObjectURL(url);
    }
  }

  return (
    <TransferFrame prompt={{ kind: "browser-download" }} cancel={close} onOpen={onOpen} onClose={onClose}>
      <Header client={client} icon="download" title={texts.label("web-download-title", { name: reviewed.name })}
        description={texts.label("browser-download-warning")} />
      <div className="file-dialog-body">
        <div className="web-warning" role="alert">
          <WorkspaceIcon name="key" />{texts.help("browser-download-warning")}
        </div>
      </div>
      <Footer client={client} focusCancel>
        <FileButton primary icon="download" label="browser-download-with-secrets" onClick={confirm} />
      </Footer>
    </TransferFrame>
  );
}
