import { useRef, useState } from "react";
import { WorkspaceHelp } from "@/app/WorkspaceHelp";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { useUiTexts } from "@/i18n/ui-text-context";
import type { UiTextKey } from "@/i18n/ui-texts";
import type { SettingsEditor } from "@/transport/settings-commands";

export type BrowserOnlySettings = SettingsEditor & {
  readonly browserOnly: true;
  hasSavedVault(): Promise<boolean>;
  persist(passphrase: string): Promise<void>;
  unlock(passphrase: string): Promise<void>;
  exportSettings(format: "yaml" | "toml"): string;
  importSettings(text: string, format: "yaml" | "toml"): Promise<void>;
  lock(): void;
  deleteVault(): Promise<void>;
  fontSettings(): { family: string; size: number };
  setFontSettings(family: string, size: number): void;
};

export function BrowserFont({ settings, busy }: { settings: BrowserOnlySettings; busy: boolean }) {
  const texts = useUiTexts();
  const [font, setFont] = useState(() => settings.fontSettings());
  const [size, setSize] = useState(String(font.size));
  return <section className="settings-appearance-group">
    <header><h3>{texts.label("browser-font")}</h3></header>
    <label>{texts.label("browser-font-family")}
      <WorkspaceHelp content={texts.help("browser-font-family")}>
        <Input disabled={busy} value={font.family} onChange={(event) => {
          const family = event.target.value;
          setFont({ ...font, family });
          if (family.trim()) settings.setFontSettings(family, font.size);
        }} onBlur={() => setFont(settings.fontSettings())} />
      </WorkspaceHelp>
    </label>
    <label>{texts.label("browser-font-size")}
      <WorkspaceHelp content={texts.help("browser-font-size")}>
        <Input disabled={busy} type="number" min={8} max={40} value={size} onChange={(event) => {
          setSize(event.target.value);
          if (!event.target.value || !event.target.validity.valid) return;
          const size = event.target.valueAsNumber;
          settings.setFontSettings(font.family.trim() ? font.family : settings.fontSettings().family, size);
          setFont(settings.fontSettings());
        }} onBlur={() => setSize(String(settings.fontSettings().size))} />
      </WorkspaceHelp>
    </label>
  </section>;
}

function failure(error: unknown): UiTextKey {
  if (error && typeof error === "object" && "code" in error) {
    switch (error.code) {
      case "occupied": return "browser-vault-occupied";
      case "quota": return "browser-vault-quota";
      case "invalid":
      case "locked": return "browser-vault-invalid";
    }
  }
  return "browser-vault-unavailable";
}

export function BrowserStorageSettings({ settings, busy, pendingChanges, setBusy, refresh }: {
  settings: BrowserOnlySettings;
  busy: boolean;
  pendingChanges: boolean;
  setBusy: (busy: boolean) => void;
  refresh: () => Promise<void>;
}) {
  const texts = useUiTexts();
  const [passphrase, setPassphrase] = useState("");
  const [notice, setNotice] = useState<{ key: UiTextKey; error: boolean }>();
  const input = useRef<HTMLInputElement>(null);
  const blocked = busy || pendingChanges;

  async function run(key: UiTextKey, action: () => Promise<void>, restore = false) {
    setBusy(true);
    setNotice(undefined);
    try {
      if (key === "browser-vault-persisted" && await settings.hasSavedVault() &&
          !window.confirm(texts.help("browser-vault-replace"))) return;
      await action();
      if (restore) await refresh();
      setNotice({ key, error: false });
    } catch (error) {
      setNotice({ key: key === "browser-vault-imported" ? "settings-invalid" : failure(error), error: true });
    } finally {
      setBusy(false);
    }
  }

  function exportFile() {
    try {
      const blob = new Blob([settings.exportSettings("yaml")], { type: "text/yaml" });
      const url = URL.createObjectURL(blob);
      try {
        const link = document.createElement("a");
        link.href = url;
        link.download = "kubesmith-settings.yaml";
        link.click();
      } finally {
        URL.revokeObjectURL(url);
      }
    } catch {
      setNotice({ key: "settings-invalid", error: true });
    }
  }

  return <section className="settings-vault" aria-label={texts.label("browser-vault-title")}>
    <strong>{texts.label("browser-vault-title")}</strong>
    <small>{texts.help("browser-vault-persist")}</small>
    <WorkspaceHelp content={texts.help("browser-vault-passphrase")}>
      <Input type="password" autoComplete="off" disabled={busy} value={passphrase}
        onChange={(event) => setPassphrase(event.target.value)}
        placeholder={texts.label("browser-vault-passphrase")} aria-label={texts.label("browser-vault-passphrase")} />
    </WorkspaceHelp>
    <WorkspaceHelp content={texts.help("browser-vault-persist")}>
      <Button type="button" size="sm" disabled={blocked || !passphrase}
        onClick={() => void run("browser-vault-persisted", () => settings.persist(passphrase))}>
        {texts.label("browser-vault-persist")}
      </Button>
    </WorkspaceHelp>
    <WorkspaceHelp content={texts.help("browser-vault-unlock")}>
      <Button type="button" size="sm" variant="outline" disabled={blocked || !passphrase}
        onClick={() => void run("browser-vault-unlocked", () => settings.unlock(passphrase), true)}>
        {texts.label("browser-vault-unlock")}
      </Button>
    </WorkspaceHelp>
    <WorkspaceHelp content={texts.help("browser-vault-lock")}>
      <Button type="button" size="sm" variant="outline" disabled={busy} onClick={() => {
        settings.lock();
        setPassphrase("");
        setNotice({ key: "browser-vault-locked", error: false });
      }}>{texts.label("browser-vault-lock")}</Button>
    </WorkspaceHelp>
    <WorkspaceHelp content={texts.help("browser-vault-delete")}>
      <Button type="button" size="sm" variant="destructive" disabled={busy} onClick={() => {
        if (!window.confirm(texts.help("browser-vault-delete"))) return;
        setPassphrase("");
        void run("browser-vault-deleted", () => settings.deleteVault());
      }}>{texts.label("browser-vault-delete")}</Button>
    </WorkspaceHelp>
    <WorkspaceHelp content={texts.help("browser-vault-export")}>
      <Button type="button" size="sm" variant="outline" disabled={blocked} onClick={exportFile}>
        {texts.label("browser-vault-export")}
      </Button>
    </WorkspaceHelp>
    <WorkspaceHelp content={texts.help("browser-vault-import")}>
      <Button type="button" size="sm" variant="outline" disabled={blocked} onClick={() => input.current?.click()}>
        {texts.label("browser-vault-import")}
      </Button>
    </WorkspaceHelp>
    <input ref={input} hidden type="file" accept=".yaml,.yml,.toml" disabled={blocked} onChange={(event) => {
      const file = event.target.files?.[0];
      event.target.value = "";
      if (!file) return;
      const format = file.name.toLowerCase().endsWith(".toml") ? "toml" : "yaml";
      void run("browser-vault-imported", async () => settings.importSettings(await file.text(), format), true);
    }} />
    {notice && <small role={notice.error ? "alert" : "status"}>
      {texts.label(notice.key)} · {texts.help(notice.key)}
    </small>}
  </section>;
}
