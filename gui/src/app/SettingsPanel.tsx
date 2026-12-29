import { useEffect, useMemo, useState, type CSSProperties } from "react";
import type { LanguageDto } from "@bindings/LanguageDto";
import type { SettingsEditorResponseDto } from "@bindings/SettingsEditorResponseDto";
import type { SettingsKeyDto } from "@bindings/SettingsKeyDto";
import type { SettingsSetArgs } from "@bindings/SettingsSetArgs";
import type { SettingsValueDto } from "@bindings/SettingsValueDto";
import type { ThemeDto } from "@bindings/ThemeDto";
import type { SettingsEditor } from "@/transport/settings-commands";
import { schemeCatalog, type ThemeScheme } from "./theme-schemes";
import { publishThemeSettings } from "./theme-runtime";
import { Button } from "@/components/ui/button";
import { Dialog, DialogClose, DialogContent, DialogDescription, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { useUiTexts } from "@/i18n/ui-text-context";

type ThemeSettingsKey = "dark-scheme" | "light-scheme" | "tui-scheme-source" | "tui-scheme" | "tui-color-depth";
type SettingsKey = SettingsKeyDto | ThemeSettingsKey;
type Section = "general" | "appearance" | "sources" | "files" | "secrets";
type BrowserOnlySettings = SettingsEditor & {
  readonly browserOnly: true;
  persist(passphrase: string): Promise<void>;
  unlock(passphrase: string): Promise<void>;
  exportSettings(format: "yaml" | "toml"): string;
  importSettings(text: string, format: "yaml" | "toml"): Promise<void>;
  lock(): void;
  deleteVault(): Promise<void>;
  fontSettings(): { family: string; size: number };
  setFontSettings(family: string, size: number): void;
};

const fields: Record<Section, SettingsKey[]> = {
  general: ["language"],
  appearance: [],
  sources: ["source-files", "source-folders", "recent-sources"],
  files: ["max-depth", "ignore", "backup-patterns", "backup-before-first-write", "read-only"],
  secrets: ["secret-arg-patterns", "secret-env-patterns"],
};

const settingNames: Record<SettingsKey, string> = {
  language: "language",
  "theme-mode": "theme",
  "source-files": "sourceFiles",
  "source-folders": "sourceFolders",
  "recent-sources": "recentSources",
  "max-depth": "maxDepth",
  ignore: "ignore",
  "backup-patterns": "backupPatterns",
  "backup-before-first-write": "backup",
  "read-only": "readOnly",
  "secret-arg-patterns": "secretArgPatterns",
  "secret-env-patterns": "secretEnvPatterns",
  "dark-scheme": "darkScheme",
  "light-scheme": "lightScheme",
  "tui-scheme-source": "tuiSchemeSource",
  "tui-scheme": "tuiScheme",
  "tui-color-depth": "tuiColorDepth",
};

const listKeys = new Set<SettingsKeyDto>([
  "source-files", "source-folders", "recent-sources", "ignore", "backup-patterns",
  "secret-arg-patterns", "secret-env-patterns",
]);

function valueFor(response: SettingsEditorResponseDto, key: SettingsKey): unknown {
  const changed = response.changes.find((item) => item.key === key);
  if (changed?.after) return changed.after.value;
  const setting = (response.settings as unknown as Record<string, { value: unknown }>)[settingNames[key]];
  if (!setting) return key === "tui-scheme-source" ? "terminal" : key === "tui-color-depth" ? "auto" : "";
  if (key === "secret-arg-patterns" || key === "secret-env-patterns") {
    return (setting.value as { patterns: string[] }).patterns;
  }
  return setting.value;
}

function setting(response: SettingsEditorResponseDto, key: SettingsKey) {
  return (response.settings as unknown as Record<string, { value: unknown; overridden: boolean; origin: unknown }>)[settingNames[key]] ?? {
    value: valueFor(response, key), overridden: false, origin: { kind: "built-in" },
  };
}

function dtoValue(key: SettingsKey, value: unknown): SettingsValueDto {
  if (key === "language") return { kind: "language", value: value as LanguageDto };
  if (key === "theme-mode") return { kind: "theme", value: value as ThemeDto };
  if (key === "dark-scheme" || key === "light-scheme" || key === "tui-scheme") return { kind: "scheme", value: String(value) } as unknown as SettingsValueDto;
  if (key === "tui-scheme-source") return { kind: "scheme-source", value: String(value) } as unknown as SettingsValueDto;
  if (key === "tui-color-depth") return { kind: "color-depth", value: String(value) } as unknown as SettingsValueDto;
  if (key === "max-depth") return { kind: "count", value: Number(value) };
  if (key === "backup-before-first-write" || key === "read-only") return { kind: "bool", value: Boolean(value) };
  return { kind: "list", value: Array.isArray(value) ? value.map(String) : [] };
}

function SettingField({ response, keyName, busy, onSet, onRevert }: {
  response: SettingsEditorResponseDto;
  keyName: SettingsKey;
  busy: boolean;
  onSet: (args: SettingsSetArgs) => void;
  onRevert: (key: SettingsKey) => void;
}) {
  const texts = useUiTexts();
  const source = setting(response, keyName);
  const current = valueFor(response, keyName);
  const [text, setText] = useState(Array.isArray(current) ? current.join("\n") : String(current));
  const textName = keyName === "theme-mode" ? "theme" : keyName === "backup-before-first-write" ? "backup-before-write" : keyName;
  const textKey = `settings-${textName}` as Parameters<typeof texts.label>[0];
  const label = texts.label(textKey);
  const changed = response.changes.some((item) => item.key === keyName);
  const list = listKeys.has(keyName);
  const disabled = busy || source.overridden;
  const update = (value: unknown) => onSet({ revision: response.revision, key: keyName, value: dtoValue(keyName, value) });
  return <div className="settings-field">
    <div className="settings-field-heading">
      <label htmlFor={`settings-${keyName}`}>{label}</label>
      {source.overridden && <span className="settings-origin">{texts.label("settings-override")}</span>}
      {changed && <Button type="button" size="xs" variant="ghost" onClick={() => onRevert(keyName)} disabled={busy}>{texts.label("settings-revert")}</Button>}
    </div>
    {list ? <textarea id={`settings-${keyName}`} className="settings-list-input" value={text} disabled={disabled}
      aria-label={label} onChange={(event) => { setText(event.target.value); update(event.target.value.split("\n").filter((line) => line.length > 0)); }} />
      : keyName === "language" ? <select id={`settings-${keyName}`} value={String(current)} disabled={disabled} onChange={(event) => update(event.target.value)}>
        {(["system", "en", "ru", "es", "de", "zh"] as LanguageDto[]).map((value) => <option key={value} value={value}>{value}</option>)}
      </select>
      : keyName === "theme-mode" ? <select id={`settings-${keyName}`} value={String(current)} disabled={disabled} onChange={(event) => update(event.target.value)}>
        {(["system", "light", "dark"] as ThemeDto[]).map((value) => <option key={value} value={value}>{value}</option>)}
      </select>
      : (keyName === "dark-scheme" || keyName === "light-scheme" || keyName === "tui-scheme-source" || keyName === "tui-scheme" || keyName === "tui-color-depth") ? <Input id={`settings-${keyName}`} value={String(current)} disabled={disabled} onChange={(event) => update(event.target.value)} />
      : typeof current === "boolean" ? <label className="settings-check"><input id={`settings-${keyName}`} type="checkbox" checked={current} disabled={disabled} onChange={(event) => update(event.target.checked)} />{texts.help(textKey)}</label>
      : <Input id={`settings-${keyName}`} type="number" value={String(current)} disabled={disabled} onChange={(event) => update(Number(event.target.value))} />}
    <small>{texts.help(textKey)}</small>
  </div>;
}

function optionLabel(texts: ReturnType<typeof useUiTexts>, group: string, value: string): string {
  return texts.label(`settings-${group}-${value}` as Parameters<typeof texts.label>[0]);
}

function safeLabel(texts: ReturnType<typeof useUiTexts>, key: string, fallback: string): string {
  try {
    return texts.label(key as Parameters<typeof texts.label>[0]);
  } catch {
    return fallback;
  }
}

function schemeLabel(texts: ReturnType<typeof useUiTexts>, scheme: ThemeScheme): string {
  return safeLabel(texts, `theme-scheme-${scheme.id}`, scheme.name);
}

function textValue(value: unknown, fallback: string): string {
  return typeof value === "string" && value.length > 0 ? value : fallback;
}

function SchemeCard({ scheme, selected, disabled, onSelect, texts }: {
  scheme: ThemeScheme;
  selected: boolean;
  disabled: boolean;
  onSelect: () => void;
  texts: ReturnType<typeof useUiTexts>;
}) {
  return <button type="button" className={`theme-scheme-card${selected ? " is-selected" : ""}`} disabled={disabled} aria-pressed={selected} onClick={onSelect}>
    <span className="theme-scheme-preview" style={{
      "--scheme-background": scheme.background,
      "--scheme-foreground": scheme.foreground,
      "--scheme-card": scheme.card,
      "--scheme-sidebar": scheme.sidebar,
      "--scheme-primary": scheme.primary,
      "--scheme-muted": scheme.mutedFg,
      "--scheme-border": scheme.border,
    } as CSSProperties} aria-hidden="true">
      <span className="theme-scheme-preview-sidebar"><i /><i /><i /><i /></span>
      <span className="theme-scheme-preview-content"><i className="theme-scheme-preview-heading" /><i className="theme-scheme-preview-line" /><span className="theme-scheme-preview-dots"><b style={{ background: scheme.success ?? scheme.primary }} /><b style={{ background: scheme.warning }} /><b style={{ background: scheme.destructive }} /></span></span>
    </span>
    <span className="theme-scheme-name">{schemeLabel(texts, scheme)}</span>
    {scheme.source === "kubesmith" && <span className="theme-scheme-badge">Kubesmith</span>}
    {selected && <span className="theme-scheme-check" aria-label={safeLabel(texts, "settings-theme-selected", "Selected")}>✓</span>}
  </button>;
}

function AppearanceSection({ response, busy, onSet, texts, browserOnly }: {
  response: SettingsEditorResponseDto;
  busy: boolean;
  onSet: (args: SettingsSetArgs) => void;
  texts: ReturnType<typeof useUiTexts>;
  browserOnly?: BrowserOnlySettings;
}) {
  const update = (key: SettingsKey, value: string) => onSet({ revision: response.revision, key, value: dtoValue(key, value) });
  const currentMode = textValue(valueFor(response, "theme-mode"), "system") as ThemeDto;
  const darkScheme = textValue(valueFor(response, "dark-scheme"), "kubesmith-dark");
  const lightScheme = textValue(valueFor(response, "light-scheme"), "kubesmith-light");
  const source = textValue(valueFor(response, "tui-scheme-source"), "terminal");
  const tuiScheme = textValue(valueFor(response, "tui-scheme"), "tokyo-night");
  const colorDepth = textValue(valueFor(response, "tui-color-depth"), "auto");
  const schemes = schemeCatalog((response.settings as unknown as { schemes?: unknown }).schemes);
  const dark = schemes.filter((scheme) => scheme.mode === "dark");
  const light = schemes.filter((scheme) => scheme.mode === "light");
  const disabled = (key: SettingsKey) => busy || setting(response, key).overridden;
  const segmented = (key: SettingsKey, value: string, values: readonly string[]) => <div className="settings-segmented" role="group" aria-label={safeLabel(texts, `settings-${key}`, key)}>
    {values.map((item) => <button key={item} type="button" className={value === item ? "is-active" : ""} disabled={disabled(key)} aria-pressed={value === item} onClick={() => update(key, item)}>{optionLabel(texts, key === "theme-mode" ? "theme-mode" : key, item)}</button>)}
  </div>;
  const font = browserOnly?.fontSettings();
  return <div className="settings-appearance">
    {browserOnly && font && <section className="settings-appearance-group">
      <header><h3>{safeLabel(texts, "settings-font", "Font")}</h3></header>
      <label>{safeLabel(texts, "settings-font-family", "Font family")}<Input value={font.family} onChange={(event) => browserOnly.setFontSettings(event.target.value, font.size)} /></label>
      <label>{safeLabel(texts, "settings-font-size", "Font size")}<Input type="number" min={8} max={40} value={font.size} onChange={(event) => browserOnly.setFontSettings(font.family, Number(event.target.value))} /></label>
    </section>}
    <section className="settings-appearance-group">
      <div className="settings-appearance-row"><div><b>{texts.label("settings-theme")}</b><small>{texts.help("settings-theme")}</small></div>{segmented("theme-mode", currentMode, ["system", "light", "dark"])}</div>
      <div className="settings-appearance-row"><div><b>{safeLabel(texts, "settings-tui-same-as-app", "Terminal UI uses the application scheme")}</b><small>{safeLabel(texts, "settings-tui-same-as-app-help", "Use the selected application scheme for the terminal UI.")}</small></div><input type="checkbox" checked={source === "app"} disabled={disabled("tui-scheme-source")} onChange={(event) => update("tui-scheme-source", event.target.checked ? "app" : "terminal")} aria-label={safeLabel(texts, "settings-tui-same-as-app", "Terminal UI uses the application scheme")} /></div>
    </section>
    <section className="settings-appearance-group"><header><h3>{safeLabel(texts, "settings-dark-scheme", "Dark color scheme")}</h3><span>{dark.length}</span></header><div className="theme-scheme-grid">{dark.map((scheme) => <SchemeCard key={scheme.id} scheme={scheme} selected={darkScheme === scheme.id} disabled={disabled("dark-scheme")} onSelect={() => update("dark-scheme", scheme.id)} texts={texts} />)}</div></section>
    <section className="settings-appearance-group"><header><h3>{safeLabel(texts, "settings-light-scheme", "Light color scheme")}</h3><span>{light.length}</span></header><div className="theme-scheme-grid">{light.map((scheme) => <SchemeCard key={scheme.id} scheme={scheme} selected={lightScheme === scheme.id} disabled={disabled("light-scheme")} onSelect={() => update("light-scheme", scheme.id)} texts={texts} />)}</div></section>
    <section className="settings-appearance-group settings-tui-options"><header><h3>{safeLabel(texts, "settings-section-terminal-ui", "Terminal UI")}</h3></header>
      <label>{safeLabel(texts, "settings-tui-scheme-source", "Terminal UI color source")}<select value={source} disabled={disabled("tui-scheme-source")} onChange={(event) => update("tui-scheme-source", event.target.value)}><option value="terminal">{optionLabel(texts, "tui-scheme-source", "terminal")}</option><option value="builtin">{optionLabel(texts, "tui-scheme-source", "builtin")}</option><option value="app">{optionLabel(texts, "tui-scheme-source", "app")}</option></select></label>
      <label>{safeLabel(texts, "settings-tui-scheme", "Terminal UI scheme")}<select value={tuiScheme} disabled={disabled("tui-scheme")} onChange={(event) => update("tui-scheme", event.target.value)}>{schemes.filter((scheme) => scheme.mode === (currentMode === "light" ? "light" : "dark")).map((scheme) => <option key={scheme.id} value={scheme.id}>{schemeLabel(texts, scheme)}</option>)}</select></label>
      <label>{safeLabel(texts, "settings-tui-color-depth", "Terminal color depth")}<select value={colorDepth} disabled={disabled("tui-color-depth")} onChange={(event) => update("tui-color-depth", event.target.value)}><option value="auto">{optionLabel(texts, "tui-color-depth", "auto")}</option><option value="truecolor">{optionLabel(texts, "tui-color-depth", "truecolor")}</option><option value="256">{optionLabel(texts, "tui-color-depth", "256")}</option><option value="16">{optionLabel(texts, "tui-color-depth", "16")}</option></select></label>
    </section>
  </div>;
}

export function SettingsPanel({ settings, open, onClose, restoreFocus }: {
  settings: SettingsEditor;
  open: boolean;
  onClose: () => void;
  restoreFocus: (event: Event) => void;
}) {
  const texts = useUiTexts();
  const [response, setResponse] = useState<SettingsEditorResponseDto>();
  const [section, setSection] = useState<Section>("general");
  const [busy, setBusy] = useState(false);
  const [notice, setNotice] = useState<string>();
  const [preview, setPreview] = useState<string>();
  const [query, setQuery] = useState("");
  const browserOnly = "browserOnly" in settings ? settings as BrowserOnlySettings : undefined;
  const [passphrase, setPassphrase] = useState("");
  const [vaultNotice, setVaultNotice] = useState<string>();
  useEffect(() => {
    if (!open) return;
    let active = true;
    queueMicrotask(() => {
      if (!active) return;
      setBusy(true);
      settings.detail().then((next) => { setResponse(next); publishThemeSettings(next.settings); setNotice(undefined); }, () => setNotice(texts.label("settings-invalid")))
        .finally(() => setBusy(false));
    });
    return () => { active = false; };
  }, [open, settings, texts]);
  const run = (action: (revision: string) => Promise<SettingsEditorResponseDto>) => {
    if (!response) return;
    setBusy(true);
    action(response.revision).then((next) => {
      setResponse(next);
      publishThemeSettings(next.settings);
      if (next.preview !== null) setPreview(next.preview);
    }, () => setNotice(texts.label("settings-conflict"))).finally(() => setBusy(false));
  };
  const setValue = (args: SettingsSetArgs) => {
    setBusy(true);
    settings.set(args).then((next) => { setResponse(next); publishThemeSettings(next.settings); }, () => setNotice(texts.label("settings-invalid"))).finally(() => setBusy(false));
  };
  const revert = (key: SettingsKey) => {
    if (!response) return;
    setBusy(true);
    settings.revert({ revision: response.revision, key }).then((next) => { setResponse(next); publishThemeSettings(next.settings); }, () => setNotice(texts.label("settings-conflict"))).finally(() => setBusy(false));
  };
  const visible = useMemo(() => {
    const list = response ? fields[section] : [];
    const filter = query.trim().toLowerCase();
    return list.filter((key) => filter === "" || safeLabel(texts, `settings-${key === "theme-mode" ? "theme" : key === "backup-before-first-write" ? "backup-before-write" : key}`, key).toLowerCase().includes(filter));
  }, [query, response, section, texts]);
  return <Dialog open={open} onOpenChange={(next) => { if (!next) onClose(); }}>
    <DialogContent className="workspace-overlay settings-panel" overlayClassName="workspace-dialog-scrim" onCloseAutoFocus={restoreFocus}>
      <DialogHeader><DialogTitle>{texts.label("settings-title")}</DialogTitle><DialogDescription>{texts.help("settings-title")}</DialogDescription></DialogHeader>
      {browserOnly && <section className="settings-vault" aria-label={safeLabel(texts, "settings-browser-vault", "Browser storage")}>
        <Input type="password" value={passphrase} onChange={(event) => setPassphrase(event.target.value)} placeholder={texts.label("browser-vault-passphrase")} aria-label={texts.label("browser-vault-passphrase")} />
        <Button type="button" size="sm" onClick={() => void browserOnly.persist(passphrase).then(() => setVaultNotice(texts.label("browser-vault-persisted")), () => setVaultNotice(texts.label("browser-vault-unavailable")))} disabled={!passphrase}>{texts.label("browser-vault-persist")}</Button>
        <Button type="button" size="sm" variant="outline" onClick={() => void browserOnly.unlock(passphrase).then(() => setVaultNotice(texts.label("browser-vault-unlocked")), () => setVaultNotice(texts.label("settings-invalid")))} disabled={!passphrase}>{texts.label("browser-vault-unlock")}</Button>
        <Button type="button" size="sm" variant="outline" onClick={() => { browserOnly.lock(); setVaultNotice(texts.label("browser-vault-locked")); }}>{texts.label("browser-vault-lock")}</Button>
        <Button type="button" size="sm" variant="destructive" onClick={() => { if (window.confirm(texts.help("browser-vault-delete"))) void browserOnly.deleteVault().then(() => setVaultNotice(texts.label("browser-vault-deleted"))); }}>{texts.label("browser-vault-delete")}</Button>
        <Button type="button" size="sm" variant="outline" onClick={() => {
          const blob = new Blob([browserOnly.exportSettings("yaml")], { type: "text/yaml" });
          const url = URL.createObjectURL(blob);
          const link = window.document.createElement("a");
          link.href = url;
          link.download = "kubesmith-settings.yaml";
          link.click();
          URL.revokeObjectURL(url);
        }}>{texts.label("browser-vault-export")}</Button>
        <label className="settings-import-button">
          <span>{texts.label("browser-vault-import")}</span>
          <input type="file" accept=".yaml,.yml,.toml" onChange={(event) => {
            const file = event.target.files?.[0];
            event.target.value = "";
            if (!file) return;
            const format = file.name.endsWith(".toml") ? "toml" : "yaml";
            void file.text().then((text) => browserOnly.importSettings(text, format)).then(() => setVaultNotice(texts.label("browser-vault-unlocked")), () => setVaultNotice(texts.label("settings-invalid")));
          }} />
        </label>
        {vaultNotice && <small role="status">{vaultNotice}</small>}
      </section>}
      {!response ? <p role="status">{busy ? texts.label("settings-pending") : notice}</p> : <>
        <Input type="search" value={query} onChange={(event) => setQuery(event.target.value)} placeholder={texts.label("command-search")} aria-label={texts.label("command-search")} />
        <Tabs value={section} onValueChange={(value) => setSection(value as Section)} orientation="vertical" className="settings-tabs">
          <TabsList aria-label={texts.label("settings-title")}>
            {(Object.keys(fields) as Section[]).map((name) => <TabsTrigger key={name} value={name} onClick={() => setSection(name)}>{safeLabel(texts, `settings-section-${name}`, name)}</TabsTrigger>)}
          </TabsList>
          <div className="settings-fields"><TabsContent value={section} forceMount>
            {section === "appearance" ? <AppearanceSection response={response} busy={busy} onSet={setValue} texts={texts} browserOnly={browserOnly} /> : visible?.map((key) => <SettingField key={`${key}-${response.revision}`} response={response} keyName={key} busy={busy} onSet={setValue} onRevert={revert} />)}
          </TabsContent></div>
        </Tabs>
        {notice && <p className="workspace-attention" role="alert">{notice}</p>}
        <div className="settings-actions">
          <Button type="button" variant="outline" onClick={() => run((revision) => settings.preview({ revision }))} disabled={busy}>{texts.label("settings-preview")}</Button>
          <Button type="button" variant="outline" onClick={() => run((revision) => settings.reload({ revision }))} disabled={busy}>{texts.label("settings-reload")}</Button>
          <Button type="button" variant="ghost" onClick={() => run((revision) => settings.cancel({ revision }))} disabled={busy}>{texts.label("settings-cancel")}</Button>
          <Button type="button" onClick={() => run((revision) => settings.apply({ revision }))} disabled={busy}>{texts.label("settings-apply")}</Button>
        </div>
      </>}
    </DialogContent>
    <Dialog open={preview !== undefined} onOpenChange={(next) => { if (!next) setPreview(undefined); }}>
      <DialogContent><DialogHeader><DialogTitle>{texts.label("settings-preview")}</DialogTitle></DialogHeader><pre className="settings-preview">{preview}</pre><DialogClose asChild><Button type="button" variant="outline">{texts.label("action-close")}</Button></DialogClose></DialogContent>
    </Dialog>
  </Dialog>;
}
