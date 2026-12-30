import type { LanguageDto } from "@bindings/LanguageDto";
import type { SettingsEditorResponseDto } from "@bindings/SettingsEditorResponseDto";
import type { BrowserCore, StoredDocument } from "./browser-core";
import { BrowserVault, BrowserVaultError, formatBrowserSettings, parseBrowserSettings, type BrowserSettings } from "./browser-vault";
import type { SettingsEditor } from "./settings-commands";

function settingsToml(values: BrowserSettings) {
  if (values.settingsToml !== undefined) {
    if (typeof values.settingsToml !== "string") throw new BrowserVaultError("invalid");
    return values.settingsToml;
  }
  // Read the flat language and theme fields from the first browser vault format.
  const { language = "system", theme = "system" } = values;
  if (typeof language !== "string" || typeof theme !== "string") throw new BrowserVaultError("invalid");
  return `[general]\nlanguage = ${JSON.stringify(language)}\n[appearance]\nmode = ${JSON.stringify(theme)}\n`;
}

function validFont(family: string, size: number) {
  return typeof family === "string" && family.trim().length > 0 && Number.isFinite(size) && size >= 8 && size <= 40;
}

export function createBrowserSettingsEditor(core: BrowserCore, commands: SettingsEditor, vault = new BrowserVault()) {
  const listeners = new Set<() => void>();
  let language: LanguageDto = "system";
  let fontFamily = "system-ui";
  let fontSize = 14;

  function publish(response: SettingsEditorResponseDto) {
    const draft = response.changes.find(({ key }) => key === "language")?.after;
    const next = draft?.kind === "language" ? draft.value : response.settings.language.value;
    if (language !== next) {
      language = next;
      listeners.forEach((notify) => notify());
    }
    return response;
  }

  function setFontSettings(family: string, size: number) {
    if (!validFont(family, size)) return;
    fontFamily = family;
    fontSize = size;
    document.documentElement.style.setProperty("--workspace-font-family", family);
    document.documentElement.style.setProperty("--workspace-font-size", `${size}px`);
  }

  async function restore(settings: BrowserSettings, documents: StoredDocument[]) {
    const { fontFamily: family = fontFamily, fontSize: size = fontSize } = settings;
    if (!validFont(family, size) || !Array.isArray(documents) ||
        documents.some((item) => typeof item?.name !== "string" || typeof item.text !== "string")) {
      throw new BrowserVaultError("invalid");
    }
    const response = await core.restore(settingsToml(settings), documents);
    setFontSettings(family, size);
    publish(response);
  }

  const editor: SettingsEditor = {
    browserLanguage: {
      subscribe(listener) {
        listeners.add(listener);
        window.addEventListener("languagechange", listener);
        return () => {
          listeners.delete(listener);
          window.removeEventListener("languagechange", listener);
        };
      },
      getSnapshot() {
        return language === "system" ? navigator.language.split("-")[0].toLowerCase() : language;
      },
    },
    detail: () => commands.detail().then(publish),
    set: (args) => commands.set(args).then(publish),
    reset: (args) => commands.reset(args).then(publish),
    revert: (args) => commands.revert(args).then(publish),
    preview: (args) => commands.preview(args).then(publish),
    apply: (args) => commands.apply(args).then(publish),
    cancel: (args) => commands.cancel(args).then(publish),
    reload: (args) => commands.reload(args).then(publish),
  };
  return {
    ...editor,
    browserOnly: true as const,
    fontSettings: () => ({ family: fontFamily, size: fontSize }),
    setFontSettings,
    exportSettings(format: "yaml" | "toml") {
      return formatBrowserSettings({ settingsToml: core.settingsToml(), fontFamily, fontSize }, format);
    },
    async importSettings(text: string, format: "yaml" | "toml") {
      const values = parseBrowserSettings(text, format);
      if (!["language", "theme", "fontFamily", "fontSize", "settingsToml"].some((key) => Object.hasOwn(values, key))) {
        throw new BrowserVaultError("invalid");
      }
      await restore(values, []);
    },
    hasSavedVault: () => vault.hasRecord(),
    async persist(passphrase: string) {
      if (!passphrase) throw new BrowserVaultError("invalid");
      const { settingsToml, documents } = await core.dump();
      await vault.save({ settings: { settingsToml, fontFamily, fontSize }, documents }, passphrase);
    },
    async unlock(passphrase: string) {
      try {
        const value = await vault.unlock(passphrase) as { settings?: BrowserSettings; documents?: StoredDocument[] };
        if (!value?.settings) throw new BrowserVaultError("invalid");
        await restore(value.settings, value.documents ?? []);
      } catch (error) {
        vault.lock();
        if (error instanceof BrowserVaultError) throw error;
        throw new BrowserVaultError("invalid");
      }
    },
    lock: () => vault.lock(),
    deleteVault: () => vault.delete(),
  };
}
