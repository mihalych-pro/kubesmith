import type { BrowserServerFile } from "@bindings/BrowserServerFile";
import type { BrowserStorage } from "@bindings/BrowserStorage";
import { WorkspaceHelp } from "@/app/WorkspaceHelp";
import { WorkspaceIcon } from "@/app/WorkspaceIcon";
import { Button } from "@/components/ui/button";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import { useUiTexts } from "@/i18n/ui-text-context";

export function SharedWarning({ catalog }: { catalog?: BrowserStorage }) {
  const texts = useUiTexts();
  if (catalog?.folders.length === 0) return texts.help("web-shared");
  return <>{texts.help("web-server-access")} {catalog?.writable !== false && texts.help("web-server-write")}</>;
}

export function ServerCatalog({ catalog, loading, refresh, open, filter, ready }: {
  catalog?: BrowserStorage;
  loading: boolean;
  refresh: () => void;
  open: (id: string) => void;
  filter: string;
  ready: boolean;
}) {
  const texts = useUiTexts();
  if (catalog?.folders.length === 0 || (!catalog && loading)) return null;

  function fileRow(file: BrowserServerFile) {
    return <li key={file.id}>
      <WorkspaceHelp side="right" content={texts.help("web-server-open")}>
        <button className="workspace-file" type="button" disabled={!ready} onClick={() => open(file.id)}>
          <WorkspaceIcon name="file" className="workspace-file-icon" />
          <bdi className="workspace-name workspace-file-name">{file.name}</bdi>
        </button>
      </WorkspaceHelp>
    </li>;
  }

  return <section className="web-catalog" aria-label={texts.label("web-catalog")} aria-busy={loading}>
    <header>
      <h3>{texts.label("web-catalog")}</h3>
      <WorkspaceHelp content={texts.help("web-refresh")} side="right">
        <Button size="icon-sm" variant="ghost" aria-label={texts.label("web-refresh")}
          aria-disabled={loading} onClick={loading ? undefined : refresh}>
          <WorkspaceIcon name="refresh" />
        </Button>
      </WorkspaceHelp>
    </header>
    {!catalog && <p role="alert">{texts.label("web-catalog-failed")}</p>}
    {catalog?.folders.map((folder) => {
      const files = catalog.files.filter((file) => file.folderId === folder.id && file.name.toLowerCase().includes(filter));
      const backups = files.filter((file) => file.backup);
      if (filter && !files.length) return null;
      return <section key={folder.id} aria-label={folder.label}>
        <h4><WorkspaceIcon name="folder" /><bdi>{folder.label}</bdi></h4>
        {!files.length && <p>{texts.label("web-server-empty")}</p>}
        <ul>{files.filter((file) => !file.backup).map(fileRow)}</ul>
        {!!backups.length && <Collapsible key={filter ? "filtered" : "all"} className="workspace-backups" defaultOpen={!!filter}>
          <WorkspaceHelp side="right" content={texts.help("group-backups")}>
            <CollapsibleTrigger>
              <WorkspaceIcon name="chevron" className="workspace-backup-chevron" />
              <WorkspaceIcon name="archive" />
              {texts.label("group-backups", { count: backups.length })}
            </CollapsibleTrigger>
          </WorkspaceHelp>
          <CollapsibleContent><ul>{backups.map(fileRow)}</ul></CollapsibleContent>
        </Collapsible>}
      </section>;
    })}
  </section>;
}
