import { describe, expect, it } from "vitest";
import { createBrowserSettingsEditor } from "./browser-settings";

describe("browser-only settings", () => {
  it("keeps language and theme in the shared settings DTO", async () => {
    const editor = createBrowserSettingsEditor();
    await editor.set({ revision: "0", key: "language", value: { kind: "language", value: "ru" } });
    await editor.set({ revision: "1", key: "theme-mode", value: { kind: "theme", value: "dark" } });
    const response = await editor.detail();
    expect(response.settings.language.value).toBe("ru");
    expect(response.settings.theme.value).toBe("dark");
  });

  it("imports and exports YAML settings", async () => {
    const editor = createBrowserSettingsEditor();
    await editor.importSettings("language: de\ntheme: light\n", "yaml");
    expect((await editor.detail()).settings.language.value).toBe("de");
    expect(editor.exportSettings("toml")).toContain("language = \"de\"");
  });
});
