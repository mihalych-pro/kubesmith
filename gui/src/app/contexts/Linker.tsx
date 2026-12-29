import { useLayoutEffect, useRef, useState } from "react";
import { useUiTexts } from "@/i18n/ui-text-context";
import { FileButton } from "../files/FileDialogParts";
import { WorkspaceIcon } from "../WorkspaceIcon";
import { entryKey } from "../workspace-selection";
import type { ContextClient } from "./context-client";
import type { ContextLinksDto } from "@bindings/ContextLinksDto";
import type { EntryIdDto } from "@bindings/EntryIdDto";
import "./context.css";

// The SVG scrolls with the nodes. Measure all endpoints in its coordinate system.
function useConnections(links?: ContextLinksDto) {
  const canvas = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const grid = canvas.current;
    if (!grid || !links) return;
    const nodes = grid.querySelectorAll<HTMLButtonElement>(".linker-node");
    const paths = grid.querySelectorAll<SVGPathElement>(".linker-edge-line");
    const draw = () => {
      const origin = grid.getBoundingClientRect();
      const bounds = new Map(Array.from(nodes, (node) => [node.dataset.entry, node.getBoundingClientRect()]));
      for (const path of paths) {
        const from = bounds.get(path.dataset.from);
        const to = bounds.get(path.dataset.to);
        if (!from || !to) continue;
        const x1 = from.right - origin.left;
        const x2 = to.left - origin.left;
        const y1 = from.top + from.height / 2 - origin.top;
        const y2 = to.top + to.height / 2 - origin.top;
        const middle = (x1 + x2) / 2;
        path.setAttribute("d", `M ${x1} ${y1} C ${middle} ${y1} ${middle} ${y2} ${x2} ${y2}`);
      }
    };
    const observer = new ResizeObserver(draw);
    observer.observe(grid);
    grid.querySelectorAll(".linker-node, h3").forEach((item) => observer.observe(item));
    draw();
    return () => observer.disconnect();
  }, [links]);
  return canvas;
}

export function Linker({ links, client, disabled, openContext, onLinkCreated }: {
  links: ContextLinksDto | undefined;
  client: ContextClient;
  disabled: boolean;
  openContext?: (entry: EntryIdDto) => void;
  onLinkCreated?: () => void;
}) {
  const texts = useUiTexts();
  const [pair, setPair] = useState<{ server?: EntryIdDto; user?: EntryIdDto }>({});
  const [selected, setSelected] = useState<string>();
  const canvas = useConnections(links);
  const servers = links?.servers.kind === "available" ? links.servers.rows : [];
  const users = links?.users.kind === "available" ? links.users.rows : [];
  const contexts = links?.contexts ?? [];
  const cannotLink = disabled || !pair.server || !pair.user;
  function startLink() {
    if (pair.server && pair.user && links) client.startLink(links.subject, pair.server, pair.user, onLinkCreated);
  }

  return <section className="linker" aria-label={texts.label("tab-linker")}>
    <header className="linker-toolbar">
      <FileButton label="linker-link" primary disabled={cannotLink} onClick={startLink} />
      <FileButton label="linker-auto-name" disabled={cannotLink} onClick={startLink} />
      <span className="linker-current">{texts.label("context-current")} <bdi>{links?.current.name ?? texts.label("current-context-unset")}</bdi></span>
    </header>
    {!links ? <p className="workspace-placeholder">{texts.label("linker-loading")}</p> :
      <div className="linker-canvas" ref={canvas}>
        <svg className="linker-edges" aria-hidden="true">
          {contexts.map(({ entry, server, user }) => {
            const id = entryKey(entry.id);
            const broken = server.state.kind !== "resolved" || user.state.kind !== "resolved";
            return <g key={id} className={broken ? "linker-edge-broken" : selected === id ? "linker-edge-selected" : undefined}>
              {server.state.kind === "resolved" && <path className="linker-edge-line" data-from={entryKey(server.state.entry)} data-to={id} />}
              {user.state.kind === "resolved" && <path className="linker-edge-line" data-from={id} data-to={entryKey(user.state.entry)} />}
            </g>;
          })}
        </svg>
        <div className="linker-column">
          <h3><WorkspaceIcon name="servers" />{texts.label("tab-servers")} ({servers.length})</h3>
          {servers.map((row) => <button key={entryKey(row.id)} data-entry={entryKey(row.id)}
            className={pair.server?.index === row.id.index ? "linker-node selected" : "linker-node"}
            onClick={() => setPair({ ...pair, server: row.id })}>
            <WorkspaceIcon name="servers" /><bdi>{row.name ?? texts.label("entry-name-invalid")}</bdi>
          </button>)}
        </div>
        <div className="linker-column">
          <h3><WorkspaceIcon name="contexts" />{texts.label("tab-contexts")} ({contexts.length})</h3>
          {contexts.map(({ entry, server, user, namespace }) => {
            const id = entryKey(entry.id);
            const broken = server.state.kind !== "resolved" || user.state.kind !== "resolved";
            return <button key={id} data-entry={id}
              className={`linker-node ${selected === id ? "selected" : ""} ${broken ? "broken" : ""}`}
              onClick={() => {
                setSelected(id);
                openContext?.(entry.id);
                if (server.state.kind === "resolved" && user.state.kind === "resolved") {
                  setPair({ server: server.state.entry, user: user.state.entry });
                }
              }}>
              <WorkspaceIcon name="contexts" />
              <span><bdi>{entry.name ?? texts.label("entry-name-invalid")}</bdi><small>{namespace ?? texts.label("context-namespace-unset")}</small></span>
            </button>;
          })}
        </div>
        <div className="linker-column">
          <h3><WorkspaceIcon name="users" />{texts.label("tab-users")} ({users.length})</h3>
          {users.map((row) => <button key={entryKey(row.id)} data-entry={entryKey(row.id)}
            className={pair.user?.index === row.id.index ? "linker-node selected" : "linker-node"}
            onClick={() => setPair({ ...pair, user: row.id })}>
            <WorkspaceIcon name="key" /><bdi>{row.name ?? texts.label("entry-name-invalid")}</bdi>
          </button>)}
        </div>
      </div>}
  </section>;
}
