import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { App } from "@/app/App";
import { createUiTexts } from "@/i18n/ui-texts";
import { TransportProvider } from "@/transport";
import { createBrowserOnlyTransport } from "@/transport/browser-only";

const yaml = "apiVersion: v1\nkind: Config\nusers:\n- name: demo\n  user:\n    token: fictional-secret\n";
const name = "demo.yaml";
const download = { name: "Download with secrets" };

async function openFile() {
  const transport = createBrowserOnlyTransport();
  const files = transport.localFiles!;
  await files.open(new File([yaml], name));
  const createObjectURL = vi.fn<(blob: Blob) => string>(() => "blob:temporary");
  const revokeObjectURL = vi.fn();
  vi.stubGlobal("URL", class extends URL {
    static createObjectURL = createObjectURL;
    static revokeObjectURL = revokeObjectURL;
  });
  const click = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
  render(<TransportProvider transport={transport}><App /></TransportProvider>);
  const button = await screen.findByRole("button", download);
  button.focus();
  fireEvent.click(button);
  const dialog = await screen.findByRole("dialog", { name: "Download demo.yaml" });
  return { files, dialog, click, createObjectURL, revokeObjectURL };
}

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

it("warns before it offers the complete browser-only file with secrets", async () => {
  const { dialog, click, createObjectURL, revokeObjectURL } = await openFile();
  expect(dialog).toHaveAccessibleDescription(/tokens, passwords and private keys in plain text/);
  expect(within(dialog).getByRole("alert")).toHaveTextContent("Keep this copy private");
  expect(dialog).not.toHaveTextContent("fictional-secret");
  expect(within(dialog).getByRole("button", { name: "Cancel" })).toHaveFocus();
  expect(createObjectURL).not.toHaveBeenCalled();
  fireEvent.click(within(dialog).getByRole("button", download));
  expect(click).toHaveBeenCalledOnce();
  expect(click.mock.contexts[0]).toMatchObject({ download: name });
  expect(await createObjectURL.mock.calls[0][0].text()).toBe(yaml);
  expect(revokeObjectURL).toHaveBeenCalledWith("blob:temporary");
  expect(dialog).not.toBeInTheDocument();
});

it.each(["Cancel", "Escape", "replace", "edit"])("discards the browser-only download on %s", async (action) => {
  const { files, dialog, createObjectURL, click } = await openFile();
  if (action === "Cancel") fireEvent.click(within(dialog).getByRole("button", { name: action }));
  if (action === "Escape") fireEvent.keyDown(window, { key: action });
  if (action === "replace") await act(async () => { await files.open(new File([yaml], name)); });
  if (action === "edit") act(() => { files.update(yaml + "clusters: []\n", 1); });
  expect(dialog).not.toBeInTheDocument();
  expect(createObjectURL).not.toHaveBeenCalled();
  expect(click).not.toHaveBeenCalled();
});

it.each([
  ["ru-RU", "ru"], ["de-DE", "de"], ["es-MX", "es"], ["zh-CN", "zh"], ["fr-FR", "en"],
])("uses %s for the warning unless the browser settings specify a language", async (locale, expected) => {
  vi.spyOn(navigator, "language", "get").mockReturnValue(locale);
  const transport = createBrowserOnlyTransport();
  await transport.localFiles!.open(new File([yaml], name));
  render(<TransportProvider transport={transport}><App /></TransportProvider>);
  const texts = createUiTexts(expected);
  const button = await screen.findByRole("button", { name: texts.label("browser-download-with-secrets") });
  fireEvent.click(button);
  expect(screen.getByRole("dialog")).toHaveAccessibleDescription(texts.label("browser-download-warning"));
  fireEvent.keyDown(window, { key: "Escape" });
  const override = expected === "es" ? "de" : "es";
  await act(async () => {
    await transport.settings!.set({ revision: "0", key: "language", value: { kind: "language", value: override } });
  });
  expect(button).toHaveAccessibleName(createUiTexts(override).label("browser-download-with-secrets"));
});
