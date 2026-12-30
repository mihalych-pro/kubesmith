import type { SettingsEditorResponseDto } from "@bindings/SettingsEditorResponseDto";
import type { SettingsEditorDto } from "@bindings/SettingsEditorDto";
import type { SettingsEditorSetting } from "@bindings/SettingsEditorSetting";
import type { SettingsKeyDto } from "@bindings/SettingsKeyDto";
import type { SettingsValueDto } from "@bindings/SettingsValueDto";
import type { SettingsEditor } from "./settings-commands";
import { BrowserVault, formatBrowserSettings, parseBrowserSettings, type BrowserSettings } from "./browser-vault";

const origin = { kind: "built-in" } as never;
function setting<T>(value: T): SettingsEditorSetting<T> { return { value, origin, overridden: false }; }
function defaults(): SettingsEditorDto {
  return {
    language: setting("system"), theme: setting("system"), darkScheme: setting("kubesmith-dark"), lightScheme: setting("kubesmith-light"),
    tuiSchemeSource: setting("terminal"), tuiScheme: setting("tokyo-night"), tuiColorDepth: setting("auto"), schemes: [],
    sourceFiles: setting([]), sourceFolders: setting([]), recentSources: setting([]), maxDepth: setting(8), ignore: setting([]),
    backupPatterns: setting([]), backup: setting(false), readOnly: setting(false), secretArgPatterns: setting({ patterns: [], builtIn: true }),
    secretEnvPatterns: setting({ patterns: [], builtIn: true }), problems: [],
  };
}

function applyValue(settings: SettingsEditorDto, key: SettingsKeyDto, value: SettingsValueDto): void {
  const map: Record<string, keyof SettingsEditorDto> = {
    language: "language", "theme-mode": "theme", "dark-scheme": "darkScheme", "light-scheme": "lightScheme",
    "tui-scheme-source": "tuiSchemeSource", "tui-scheme": "tuiScheme", "tui-color-depth": "tuiColorDepth",
    "source-files": "sourceFiles", "source-folders": "sourceFolders", "recent-sources": "recentSources", "max-depth": "maxDepth",
    ignore: "ignore", "backup-patterns": "backupPatterns", "backup-before-first-write": "backup", "read-only": "readOnly",
    "secret-arg-patterns": "secretArgPatterns", "secret-env-patterns": "secretEnvPatterns",
  };
  const field = map[key];
  if (!field) return;
  const next = value.kind === "language" || value.kind === "theme" || value.kind === "scheme" || value.kind === "scheme-source" || value.kind === "color-depth" || value.kind === "bool" || value.kind === "count" || value.kind === "list"
    ? value.value : undefined;
  if (next !== undefined) (settings[field] as { value: unknown }).value = next;
}

/** Provides settings in browser-only mode without a server or host file. */
export function createBrowserSettingsEditor(vault = new BrowserVault()): SettingsEditor & {
  readonly browserOnly: true;
  exportSettings(format: "yaml" | "toml"): string;
  importSettings(text: string, format: "yaml" | "toml"): Promise<void>;
  persist(passphrase: string): Promise<void>;
  unlock(passphrase: string): Promise<void>;
  lock(): void;
  deleteVault(): Promise<void>;
  fontSettings(): { family: string; size: number };
  setFontSettings(family: string, size: number): void;
} {
  const settings = defaults();
  const languageListeners = new Set<() => void>();
  let fontFamily = "system-ui";
  let fontSize = 14;
  let revision = 0;
  const response = (): SettingsEditorResponseDto => ({ revision: String(revision), settings, changes: [], preview: null });
  const editor: SettingsEditor & { readonly browserOnly: true; exportSettings(format: "yaml" | "toml"): string; importSettings(text: string, format: "yaml" | "toml"): Promise<void>; persist(passphrase: string): Promise<void>; unlock(passphrase: string): Promise<void>; lock(): void; deleteVault(): Promise<void>; fontSettings(): { family: string; size: number }; setFontSettings(family: string, size: number): void } = {
    browserOnly: true,
    browserLanguage: {
      subscribe(listener) {
        languageListeners.add(listener);
        window.addEventListener("languagechange", listener);
        return () => {
          languageListeners.delete(listener);
          window.removeEventListener("languagechange", listener);
        };
      },
      getSnapshot() {
        const language = settings.language.value;
        return language === "system" ? navigator.language.split("-")[0].toLowerCase() : language;
      },
    },
    detail: () => Promise.resolve(response()),
    set: (args) => {
      applyValue(settings, args.key, args.value);
      revision += 1;
      if (args.key === "language") languageListeners.forEach((notify) => notify());
      return Promise.resolve(response());
    },
    reset: () => Promise.resolve(response()), revert: () => Promise.resolve(response()), preview: () => Promise.resolve(response()), apply: () => Promise.resolve(response()), cancel: () => Promise.resolve(response()), reload: () => Promise.resolve(response()),
    exportSettings: (format) => formatBrowserSettings({ language: settings.language.value, theme: settings.theme.value, fontFamily, fontSize }, format),
    importSettings: async (text, format) => {
      const values: BrowserSettings = parseBrowserSettings(text, format);
      if (typeof values.language === "string" && ["system", "en", "ru", "es", "de", "zh"].includes(values.language)) {
        applyValue(settings, "language", { kind: "language", value: values.language as never });
      }
      if (typeof values.theme === "string" && ["system", "light", "dark"].includes(values.theme)) {
        applyValue(settings, "theme-mode", { kind: "theme", value: values.theme as never });
      }
      if (typeof values.fontFamily === "string" && values.fontFamily.length > 0) fontFamily = values.fontFamily;
      if (typeof values.fontSize === "number" && values.fontSize >= 8 && values.fontSize <= 40) fontSize = values.fontSize;
      revision += 1;
      languageListeners.forEach((notify) => notify());
      await Promise.resolve();
    },
    persist: (passphrase) => vault.save({ settings: { language: settings.language.value, theme: settings.theme.value, fontFamily, fontSize } }, passphrase),
    unlock: async (passphrase) => {
      const value = await vault.unlock(passphrase) as { settings?: BrowserSettings };
      await editor.importSettings(formatBrowserSettings(value.settings ?? {}, "toml"), "toml");
    },
    lock: () => vault.lock(),
    deleteVault: () => vault.delete(),
    fontSettings: () => ({ family: fontFamily, size: fontSize }),
    setFontSettings: (family, size) => { fontFamily = family; fontSize = size; revision += 1; document.documentElement.style.setProperty("--workspace-font-family", family); document.documentElement.style.setProperty("--workspace-font-size", `${size}px`); },
  };
  return editor;
}
