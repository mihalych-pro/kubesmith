export interface ThemeScheme {
  id: string;
  name: string;
  source: string;
  mode: string;
  background: string;
  foreground: string;
  card: string;
  sidebar: string;
  primary: string;
  primaryFg: string;
  mutedFg: string;
  border: string;
  warning: string;
  destructive: string;
  success: string | null;
}

/** The built-in catalog mirrors Termix Classic Themes and the two Kubesmith defaults. */
export const DEFAULT_THEME_SCHEMES: readonly ThemeScheme[] = [
  { id: "kubesmith-dark", name: "kubesmith Dark", source: "kubesmith", mode: "dark", background: "#09090b", foreground: "#fafafa", card: "#18181b", sidebar: "#111113", primary: "#6366f1", primaryFg: "#ffffff", mutedFg: "#a1a1aa", border: "#27272a", warning: "#f59e0b", destructive: "#ef4444", success: "#22c55e" },
  { id: "kubesmith-light", name: "kubesmith Light", source: "kubesmith", mode: "light", background: "#ffffff", foreground: "#09090b", card: "#fafafa", sidebar: "#fafafa", primary: "#4f46e5", primaryFg: "#ffffff", mutedFg: "#71717a", border: "#e4e4e7", warning: "#d97706", destructive: "#dc2626", success: "#16a34a" },
  { id: "dark", name: "Classic Dark", source: "termix", mode: "dark", background: "#0c0d0b", foreground: "#fafafa", card: "#181917", sidebar: "#141513", primary: "#e5e5e5", primaryFg: "#181917", mutedFg: "#a4a4a4", border: "#292a28", warning: "#f3ca3e", destructive: "#ff6467", success: null },
  { id: "catppuccin", name: "Catppuccin", source: "termix", mode: "dark", background: "#1e1e2e", foreground: "#cdd6f4", card: "#202235", sidebar: "#181825", primary: "#89b4fa", primaryFg: "#1e1e2e", mutedFg: "#b8c0e0", border: "#3a3c4e", warning: "#f9e2af", destructive: "#f38ba8", success: null },
  { id: "dracula", name: "Dracula", source: "termix", mode: "dark", background: "#282a36", foreground: "#f8f8f2", card: "#2d303d", sidebar: "#21222c", primary: "#8be9fd", primaryFg: "#282a36", mutedFg: "#a8b3d9", border: "#3f4353", warning: "#f1fa8c", destructive: "#ff5555", success: null },
  { id: "gruvbox", name: "Gruvbox", source: "termix", mode: "dark", background: "#282828", foreground: "#ebdbb2", card: "#32302f", sidebar: "#1d2021", primary: "#fabd2f", primaryFg: "#282828", mutedFg: "#c4b59d", border: "#44413d", warning: "#fabd2f", destructive: "#fb4934", success: null },
  { id: "nord", name: "Nord", source: "termix", mode: "dark", background: "#2e3440", foreground: "#eceff4", card: "#353c4a", sidebar: "#2a303b", primary: "#88c0d0", primaryFg: "#2e3440", mutedFg: "#b4c0d4", border: "#464d5b", warning: "#ebcb8b", destructive: "#bf616a", success: null },
  { id: "one-dark", name: "One Dark", source: "termix", mode: "dark", background: "#282c34", foreground: "#abb2bf", card: "#2f343d", sidebar: "#21252b", primary: "#61afef", primaryFg: "#282c34", mutedFg: "#9aa3b2", border: "#3d414b", warning: "#e5c07b", destructive: "#e06c75", success: null },
  { id: "solarized", name: "Solarized", source: "termix", mode: "dark", background: "#002b36", foreground: "#b7c4c4", card: "#073642", sidebar: "#073642", primary: "#268bd2", primaryFg: "#002b36", mutedFg: "#9fb3b3", border: "#20464f", warning: "#b58900", destructive: "#dc322f", success: null },
  { id: "tokyo-night", name: "Tokyo Night", source: "termix", mode: "dark", background: "#1a1b26", foreground: "#c0caf5", card: "#1f2335", sidebar: "#16161e", primary: "#7aa2f7", primaryFg: "#1a1b26", mutedFg: "#8b93bd", border: "#313344", warning: "#e0af68", destructive: "#f7768e", success: null },
  { id: "colorblind-dark", name: "Colorblind Dark", source: "termix", mode: "dark", background: "#0c0d0b", foreground: "#fafafa", card: "#181917", sidebar: "#141513", primary: "#e5e5e5", primaryFg: "#181917", mutedFg: "#a4a4a4", border: "#292a28", warning: "#f0e442", destructive: "#e8641b", success: "#56b4e9" },
  { id: "high-contrast-dark", name: "High Contrast Dark", source: "termix", mode: "dark", background: "#000000", foreground: "#ffffff", card: "#0a0a0a", sidebar: "#000000", primary: "#ffffff", primaryFg: "#000000", mutedFg: "#d4d4d4", border: "#9a9a9a", warning: "#ffb000", destructive: "#ff6b6b", success: "#4dff7c" },
  { id: "light", name: "Classic Light", source: "termix", mode: "light", background: "#ffffff", foreground: "#111210", card: "#ffffff", sidebar: "#fafafa", primary: "#181917", primaryFg: "#fafafa", mutedFg: "#525252", border: "#e5e5e5", warning: "#eab305", destructive: "#e7000b", success: null },
  { id: "colorblind-light", name: "Colorblind Light", source: "termix", mode: "light", background: "#ffffff", foreground: "#111210", card: "#ffffff", sidebar: "#fafafa", primary: "#181917", primaryFg: "#fafafa", mutedFg: "#525252", border: "#e5e5e5", warning: "#e69f00", destructive: "#b83c00", success: "#0072b2" },
  { id: "high-contrast-light", name: "High Contrast Light", source: "termix", mode: "light", background: "#ffffff", foreground: "#000000", card: "#ffffff", sidebar: "#ffffff", primary: "#000000", primaryFg: "#ffffff", mutedFg: "#3d3d3d", border: "#595959", warning: "#8a4b00", destructive: "#b00020", success: "#006b2e" },
];

export function schemeCatalog(value: unknown): readonly ThemeScheme[] {
  if (!Array.isArray(value)) return DEFAULT_THEME_SCHEMES;
  const valid = value.filter((item): item is ThemeScheme => {
    if (!item || typeof item !== "object") return false;
    const candidate = item as Partial<ThemeScheme>;
    return typeof candidate.id === "string" && typeof candidate.name === "string" &&
      (candidate.mode === "dark" || candidate.mode === "light") &&
      typeof candidate.background === "string" && typeof candidate.foreground === "string" &&
      typeof candidate.primary === "string";
  });
  return valid.length > 0 ? valid : DEFAULT_THEME_SCHEMES;
}
