import { useEffect, useMemo, useState, useSyncExternalStore } from "react";
import { createClusterClient } from "./clusters/cluster-client";
import { createWorkspaceClient } from "@/app/workspace-client";
import { WorkspaceBrandMark } from "@/app/WorkspaceIcon";
import { WorkspaceShell } from "@/app/WorkspaceShell";
import { UiTextProvider } from "@/i18n/UiTextProvider";
import { useTransport } from "@/transport/use-transport";
import { createContextClient } from "./contexts/context-client";
import { applyThemeToDocument, publishedThemeSettings, themeSettingsEventName, type ThemeRuntimeSettings } from "./theme-runtime";

type VersionState =
  | { status: "loading" }
  | { status: "ready"; version: string }
  | { status: "failed" };

const noSubscription = () => () => {};
const noLanguage = () => undefined;

/** The text of the version line for each state. The marks are not words, so they need no locale. */
function versionText(state: VersionState): string {
  switch (state.status) {
    case "loading":
      return "…";
    case "ready":
      return state.version;
    case "failed":
      return "—";
  }
}

export function App() {
  const transport = useTransport();
  const [versionState, setVersionState] = useState<VersionState>({ status: "loading" });
  const workspace = useMemo(() => createWorkspaceClient(transport), [transport]);
  const clusters = useMemo(() => createClusterClient(transport.clusters, workspace.retry, transport.users), [transport, workspace]);
  const contexts = useMemo(() => transport.contexts ? createContextClient(transport.contexts, { notify: () => {}, leave: (proceed) => clusters.leave(proceed), refresh: workspace.retry }) : undefined, [transport, workspace, clusters]);
  const state = useSyncExternalStore(workspace.subscribe, workspace.getSnapshot);
  const browserLanguage = transport.host === "browser-only" ? transport.settings?.browserLanguage : undefined;
  const language = useSyncExternalStore(browserLanguage?.subscribe ?? noSubscription, browserLanguage?.getSnapshot ?? noLanguage);

  useEffect(() => {
    const snapshotSettings = (state.snapshot?.settings ?? {}) as ThemeRuntimeSettings;
    const published = publishedThemeSettings();
    const settings: ThemeRuntimeSettings = {
      ...published,
      ...snapshotSettings,
      darkScheme: snapshotSettings.darkScheme ?? published?.darkScheme,
      lightScheme: snapshotSettings.lightScheme ?? published?.lightScheme,
      schemes: snapshotSettings.schemes ?? published?.schemes,
    };
    let restore = applyThemeToDocument(settings);
    const media = typeof window === "undefined" || typeof window.matchMedia !== "function" ? undefined : window.matchMedia("(prefers-color-scheme: dark)");
    const handleSystemTheme = () => {
      restore();
      restore = applyThemeToDocument(settings);
    };
    const isSystem = settings.theme?.value === "system";
    if (isSystem && media) media.addEventListener?.("change", handleSystemTheme);
    const handleSettings = (event: Event) => {
      const next = (event as CustomEvent<ThemeRuntimeSettings>).detail;
      restore();
      restore = applyThemeToDocument(next);
    };
    window.addEventListener(themeSettingsEventName(), handleSettings);
    return () => {
      if (isSystem && media) media.removeEventListener?.("change", handleSystemTheme);
      window.removeEventListener(themeSettingsEventName(), handleSettings);
      restore();
    };
  }, [state.snapshot?.settings]);

  useEffect(() => {
    // Ignore a result that arrives after the effect is cleaned up.
    let active = true;
    transport.appInfo().then(
      (info) => {
        if (active) {
          setVersionState({ status: "ready", version: info.version });
        }
      },
      () => {
        if (active) {
          setVersionState({ status: "failed" });
        }
      },
    );
    return () => {
      active = false;
    };
  }, [transport]);

  return (
    <UiTextProvider language={language ?? state.snapshot?.settings?.language.value}>
      <WorkspaceShell
        key={state.selectionGeneration}
        state={state}
        clusters={transport.clusters && clusters}
        contexts={contexts}
        yaml={transport.yaml}
        settings={transport.settings}
        browserOnly={transport.host === "browser-only"}
        localFiles={transport.host === "browser-only" ? transport.localFiles : undefined}
        transfers={transport.host === "browser" ? transport.transfers : undefined}
        files={transport.host === "desktop" ? transport.files : undefined}
        desktop={transport.host === "desktop"}
        retry={workspace.retry}
        product={
          <div className="workspace-product">
            <WorkspaceBrandMark />
            <h1>Kubesmith</h1>
            <span className="workspace-version" aria-busy={versionState.status === "loading"}>{versionText(versionState)}</span>
          </div>
        }
      />
    </UiTextProvider>
  );
}
