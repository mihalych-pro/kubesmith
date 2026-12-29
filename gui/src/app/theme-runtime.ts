import { DEFAULT_THEME_SCHEMES, schemeCatalog, type ThemeScheme } from "./theme-schemes";

export interface ThemeRuntimeSetting<T> {
  value: T;
}

export interface ThemeRuntimeSettings {
  theme?: ThemeRuntimeSetting<"system" | "light" | "dark">;
  darkScheme?: ThemeRuntimeSetting<string>;
  lightScheme?: ThemeRuntimeSetting<string>;
  schemes?: ThemeScheme[];
}

const THEME_SETTINGS_EVENT = "kubesmith:theme-settings";
let lastPublishedSettings: ThemeRuntimeSettings | undefined;

export function publishThemeSettings(settings: ThemeRuntimeSettings): void {
  lastPublishedSettings = settings;
  if (typeof window !== "undefined") window.dispatchEvent(new CustomEvent<ThemeRuntimeSettings>(THEME_SETTINGS_EVENT, { detail: settings }));
}

export function themeSettingsEventName(): string {
  return THEME_SETTINGS_EVENT;
}

export function publishedThemeSettings(): ThemeRuntimeSettings | undefined {
  return lastPublishedSettings;
}

function valueOf<T>(setting: unknown, fallback: T): T {
  if (!setting || typeof setting !== "object" || !("value" in setting)) return fallback;
  return ((setting as { value: T }).value ?? fallback);
}

function systemMode(): "light" | "dark" {
  return typeof window !== "undefined" && typeof window.matchMedia === "function" && window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
}

function selectScheme(settings: ThemeRuntimeSettings, mode: "light" | "dark"): ThemeScheme {
  const schemes = schemeCatalog(settings.schemes);
  const preferred = valueOf(mode === "dark" ? settings.darkScheme : settings.lightScheme, mode === "dark" ? "kubesmith-dark" : "kubesmith-light");
  return schemes.find((scheme) => scheme.id === preferred && scheme.mode === mode) ??
    schemes.find((scheme) => scheme.id === (mode === "dark" ? "kubesmith-dark" : "kubesmith-light")) ??
    schemes.find((scheme) => scheme.mode === mode) ?? DEFAULT_THEME_SCHEMES[mode === "dark" ? 0 : 1];
}

/** Apply one selected scheme to both shadcn tokens and the legacy shell tokens. */
export function applyThemeToDocument(settings: ThemeRuntimeSettings, root: HTMLElement = document.documentElement): () => void {
  const configured = valueOf(settings.theme, "system");
  const mode = configured === "system" ? systemMode() : configured;
  const scheme = selectScheme(settings, mode);
  const style = root.style;
  const tokens: Record<string, string> = {
    "--background": scheme.background,
    "--foreground": scheme.foreground,
    "--card": scheme.card,
    "--card-foreground": scheme.foreground,
    "--popover": scheme.card,
    "--popover-foreground": scheme.foreground,
    "--primary": scheme.primary,
    "--primary-foreground": scheme.primaryFg,
    "--secondary": scheme.sidebar,
    "--secondary-foreground": scheme.foreground,
    "--muted": scheme.sidebar,
    "--muted-foreground": scheme.mutedFg,
    "--accent": scheme.primary,
    "--accent-foreground": scheme.primaryFg,
    "--border": scheme.border,
    "--input": scheme.border,
    "--ring": scheme.primary,
    "--shell-ink": scheme.foreground,
    "--shell-success": scheme.success ?? scheme.primary,
    "--shell-text": scheme.foreground,
    "--shell-muted": scheme.mutedFg,
    "--shell-line": scheme.border,
    "--shell-surface": scheme.sidebar,
    "--shell-layer": scheme.card,
    "--shell-accent": scheme.primary,
    "--shell-selected": `color-mix(in srgb, ${scheme.primary} 16%, ${scheme.background})`,
    "--shell-selected-line": `color-mix(in srgb, ${scheme.primary} 46%, ${scheme.border})`,
    "--shell-attention": `color-mix(in srgb, ${scheme.warning} 65%, ${scheme.foreground})`,
    "--shell-attention-bg": `color-mix(in srgb, ${scheme.warning} 18%, ${scheme.background})`,
    "--shell-danger": `color-mix(in srgb, ${scheme.destructive} 70%, ${scheme.foreground})`,
    "--shell-danger-bg": `color-mix(in srgb, ${scheme.destructive} 16%, ${scheme.background})`,
  };
  const previous = new Map<string, string>();
  for (const [name, value] of Object.entries(tokens)) {
    previous.set(name, style.getPropertyValue(name));
    style.setProperty(name, value);
  }
  const previousTheme = root.dataset.theme;
  const hadDark = root.classList.contains("dark");
  root.dataset.theme = scheme.id;
  root.classList.toggle("dark", mode === "dark");
  root.style.colorScheme = mode;
  return () => {
    for (const [name, value] of previous) {
      if (value) style.setProperty(name, value);
      else style.removeProperty(name);
    }
    if (previousTheme) root.dataset.theme = previousTheme;
    else delete root.dataset.theme;
    root.classList.toggle("dark", hadDark);
  };
}
