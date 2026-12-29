export const workspaceTabs = [
  { label: "tab-servers", icon: "servers", collection: "clusters" },
  { label: "tab-users", icon: "users", collection: "users" },
  { label: "tab-contexts", icon: "contexts", collection: "contexts" },
  { label: "tab-linker", icon: "linker", placeholder: "placeholder-linker" },
  { label: "tab-yaml", icon: "yaml", placeholder: "placeholder-yaml" },
  { label: "tab-problems", icon: "problems", placeholder: "placeholder-problems" },
] as const;

export type WorkspaceTab = typeof workspaceTabs[number]["label"];

export const focusFileSearch = { label: "action-focus-file-search", icon: "search" } as const;

export const navigationCommands = [...workspaceTabs, focusFileSearch] as const;
export type NavigationCommand = typeof navigationCommands[number]["label"];

export const addActions = [
  { label: "action-open-file", icon: "file", browser: true },
  { label: "action-open-folder", icon: "folder", browser: false },
  { label: "action-paste-yaml", icon: "paste", browser: true },
  { label: "action-new-kubeconfig", icon: "filePlus", browser: true },
] as const;

export const shortcutKeys = { palette: "k", add: "o", settings: "," } as const;
export type WorkspaceOverlay = keyof typeof shortcutKeys;

export function shortcut(overlay: WorkspaceOverlay, apple: boolean) {
  const key = shortcutKeys[overlay].toUpperCase();
  return { label: apple ? `⌘${key}` : `Ctrl+${key}`, aria: `${apple ? "Meta" : "Control"}+${key}` };
}

export function isComposing(event: KeyboardEvent) {
  return event.isComposing || event.keyCode === 229;
}

export function guardEscape(event: KeyboardEvent) {
  if (event.repeat || isComposing(event)) event.preventDefault();
}

export const documentCommands = [
  { label: "file-action-save-as", icon: "filePlus" },
  { label: "file-action-save", icon: "save" },
  { label: "file-action-export", icon: "upload" },
  { label: "file-action-compare", icon: "linker" },
  { label: "file-action-reload", icon: "folder" },
  { label: "file-action-close", icon: "close" },
  { label: "file-action-reopen", icon: "file" },
] as const;

export const transferCommands = [
  { label: "web-remove", icon: "remove" },
  { label: "web-download", icon: "download" },
] as const;
