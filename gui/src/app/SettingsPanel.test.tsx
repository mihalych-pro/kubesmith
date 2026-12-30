import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { TooltipProvider } from "@/components/ui/tooltip";
import { SettingsPanel } from "@/app/SettingsPanel";
import { UiTextProvider } from "@/i18n/UiTextProvider";
import type { SettingsEditorResponseDto } from "@bindings/SettingsEditorResponseDto";
import type { LanguageDto } from "@bindings/LanguageDto";
import type { SettingsEditor } from "@/transport/settings-commands";

const response: SettingsEditorResponseDto = {
  revision: "4",
  settings: {
    language: { value: "en", origin: { kind: "user-file" }, overridden: false },
    theme: { value: "system", origin: { kind: "built-in" }, overridden: false },
    darkScheme: { value: "kubesmith-dark", origin: { kind: "built-in" }, overridden: false },
    lightScheme: { value: "kubesmith-light", origin: { kind: "built-in" }, overridden: false },
    tuiSchemeSource: { value: "terminal", origin: { kind: "built-in" }, overridden: false },
    tuiScheme: { value: "kubesmith-dark", origin: { kind: "built-in" }, overridden: false },
    tuiColorDepth: { value: "auto", origin: { kind: "built-in" }, overridden: false },
    schemes: [],
    sourceFiles: { value: ["/tmp/one  two.yaml"], origin: { kind: "user-file" }, overridden: false },
    sourceFolders: { value: [], origin: { kind: "user-file" }, overridden: false },
    recentSources: { value: [], origin: { kind: "user-file" }, overridden: false },
    maxDepth: { value: 4, origin: { kind: "built-in" }, overridden: false },
    ignore: { value: [], origin: { kind: "built-in" }, overridden: false },
    backupPatterns: { value: [], origin: { kind: "built-in" }, overridden: false },
    backup: { value: false, origin: { kind: "built-in" }, overridden: false },
    readOnly: { value: false, origin: { kind: "built-in" }, overridden: false },
    secretArgPatterns: { value: { patterns: ["--token  value"], builtIn: false }, origin: { kind: "user-file" }, overridden: false },
    secretEnvPatterns: { value: { patterns: ["TOKEN"], builtIn: true }, origin: { kind: "built-in" }, overridden: false },
    problems: [],
  },
  changes: [],
  preview: null,
};

function renderPanel(settings: Partial<SettingsEditor> = {}, detailResponse: SettingsEditorResponseDto = response, language: LanguageDto = "en") {
  const detail = vi.fn().mockResolvedValue(detailResponse);
  const set = vi.fn().mockResolvedValue(response);
  const reset = vi.fn().mockResolvedValue(response);
  const revert = vi.fn().mockResolvedValue(response);
  const preview = vi.fn().mockResolvedValue({ ...response, preview: "language = 'en'" });
  const apply = vi.fn().mockResolvedValue(response);
  const cancel = vi.fn().mockResolvedValue(response);
  const reload = vi.fn().mockResolvedValue(response);
  const api: SettingsEditor = {
    detail, set, reset, revert, preview, apply, cancel, reload,
    ...settings,
  };
  render(<UiTextProvider language={language}><TooltipProvider><SettingsPanel settings={api} open onClose={() => {}} restoreFocus={() => {}} /></TooltipProvider></UiTextProvider>);
  return { set, reload, cancel, apply };
}

it("renders the returned scheme catalog and submits the selected scheme", async () => {
  const custom: SettingsEditorResponseDto = {
    ...response,
    settings: {
      ...response.settings,
      darkScheme: { value: "custom-dark", origin: { kind: "built-in" }, overridden: false },
      lightScheme: { value: "custom-light", origin: { kind: "built-in" }, overridden: false },
      tuiSchemeSource: { value: "terminal", origin: { kind: "built-in" }, overridden: false },
      tuiScheme: { value: "custom-dark", origin: { kind: "built-in" }, overridden: false },
      tuiColorDepth: { value: "auto", origin: { kind: "built-in" }, overridden: false },
      schemes: [{ id: "custom-dark", name: "Custom Dark", source: "termix", mode: "dark", background: "#101010", foreground: "#fefefe", card: "#202020", sidebar: "#151515", primary: "#55aaff", primaryFg: "#101010", mutedFg: "#aaaaaa", border: "#454545", warning: "#ffcc44", destructive: "#ff5566", success: "#44dd88" }, { id: "custom-light", name: "Custom Light", source: "termix", mode: "light", background: "#ffffff", foreground: "#101010", card: "#fafafa", sidebar: "#f1f1f1", primary: "#3355cc", primaryFg: "#ffffff", mutedFg: "#666666", border: "#dddddd", warning: "#aa6600", destructive: "#bb2233", success: "#228844" }],
    },
  };
  const { set } = renderPanel({}, custom);
  await screen.findByRole("button", { name: "Apply" });
  fireEvent.click(screen.getByRole("tab", { name: "Appearance" }));
  const card = await screen.findByRole("button", { name: /Custom Light/ });
  fireEvent.click(card);
  await waitFor(() => expect(set).toHaveBeenCalledWith(expect.objectContaining({
    key: "light-scheme",
    value: { kind: "scheme", value: "custom-light" },
  })));
});

it.each([
  ["en", "System", "Terminal", "Auto", "Apply", "Appearance"],
  ["ru", "Системная", "Терминал", "Авто", "Применить", "Оформление"],
  ["es", "Sistema", "Terminal", "Automático", "Aplicar", "Apariencia"],
  ["de", "System", "Terminal", "Automatisch", "Anwenden", "Erscheinungsbild"],
  ["zh", "系统", "终端", "自动", "应用", "外观"],
] as const)("localizes appearance option values in %s", async (language, theme, source, depth, apply, appearance) => {
  renderPanel({}, response, language);
  await screen.findByRole("button", { name: apply });
  fireEvent.click(screen.getByRole("tab", { name: appearance }));
  expect(screen.getByRole("button", { name: theme })).toBeVisible();
  expect(screen.getByRole("option", { name: source })).toBeVisible();
  expect(screen.getByRole("option", { name: depth })).toBeVisible();
});

it("keeps argument and environment patterns in separate literal fields", async () => {
  const { set } = renderPanel();
  await screen.findByRole("button", { name: "Apply" });
  fireEvent.click(screen.getByRole("tab", { name: "Secrets" }));
  expect(await screen.findByLabelText("Secret argument patterns")).toHaveValue("--token  value");
  expect(screen.getByLabelText("Secret environment patterns")).toHaveValue("TOKEN");
  fireEvent.change(screen.getByLabelText("Secret argument patterns"), { target: { value: "--token  value\n--password" } });
  await waitFor(() => expect(set).toHaveBeenCalledWith(expect.objectContaining({
    key: "secret-arg-patterns",
    value: { kind: "list", value: ["--token  value", "--password"] },
  })));
});

it("offers preview, reload, cancel and apply through the shared revision", async () => {
  const { reload, cancel, apply } = renderPanel();
  await screen.findByRole("button", { name: "Apply" });
  fireEvent.click(screen.getByRole("button", { name: "Preview" }));
  await screen.findByText("language = 'en'");
  fireEvent.click(screen.getByRole("button", { name: "Close" }));
  await screen.findByRole("button", { name: "Reload" });
  fireEvent.click(screen.getByRole("button", { name: "Reload" }));
  await waitFor(() => expect(reload).toHaveBeenCalledWith({ revision: "4" }));
  fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
  await waitFor(() => expect(cancel).toHaveBeenCalledWith({ revision: "4" }));
  fireEvent.click(screen.getByRole("button", { name: "Apply" }));
  await waitFor(() => expect(apply).toHaveBeenCalledWith({ revision: "4" }));
});

it("keeps local files intact on a conflicting unlock and clears the passphrase on lock", async () => {
  const local = {
    browserOnly: true,
    hasSavedVault: vi.fn().mockResolvedValueOnce(false).mockResolvedValue(true),
    persist: vi.fn().mockResolvedValue(undefined),
    unlock: vi.fn().mockRejectedValue({ code: "occupied" }),
    lock: vi.fn(),
    detail: vi.fn().mockResolvedValue(response),
  };
  renderPanel(local);
  const passphrase = await screen.findByLabelText("Vault passphrase");
  fireEvent.change(passphrase, { target: { value: "fictional" } });
  fireEvent.click(screen.getByRole("button", { name: "Save locally" }));
  await screen.findByText(/Saved locally/);
  expect(local.persist).toHaveBeenCalledWith("fictional");
  const approve = vi.spyOn(window, "confirm").mockReturnValue(false);
  fireEvent.click(screen.getByRole("button", { name: "Save locally" }));
  await waitFor(() => expect(approve).toHaveBeenCalledWith(expect.stringContaining("replace all files")));
  expect(local.persist).toHaveBeenCalledOnce();
  approve.mockRestore();
  fireEvent.click(screen.getByRole("button", { name: "Unlock" }));
  expect(await screen.findByRole("alert")).toHaveTextContent("Close the open files first");
  fireEvent.click(screen.getByRole("button", { name: "Lock" }));
  expect(local.lock).toHaveBeenCalledOnce();
  expect(passphrase).toHaveValue("");
  expect(screen.getByRole("button", { name: "Unlock" })).toBeDisabled();
});

it("does not allow local storage actions to overwrite pending settings", async () => {
  const local = {
    browserOnly: true,
    detail: vi.fn().mockResolvedValue({ ...response, changes: [{ key: "language", after: { kind: "language", value: "de" } }] }),
  };
  renderPanel(local);
  fireEvent.change(await screen.findByLabelText("Vault passphrase"), { target: { value: "fictional" } });
  for (const name of ["Save locally", "Unlock", "Import settings", "Export settings"]) {
    expect(screen.getByRole("button", { name })).toBeDisabled();
  }
  expect(screen.getByRole("button", { name: "Apply" })).toBeEnabled();
});
