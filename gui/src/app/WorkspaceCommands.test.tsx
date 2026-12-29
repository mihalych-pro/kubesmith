import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { App } from "@/app/App";
import { diskFile, records, snapshot } from "@/test/workspace-fixtures";
import { TransportProvider, type Transport } from "@/transport";

async function renderShell(host: NonNullable<Transport["host"]> = "browser", platform = "Linux x86_64") {
  vi.spyOn(window.navigator, "platform", "get").mockReturnValue(platform);
  const publication = snapshot(records(diskFile("1", "fixture.yaml")));
  const workspaceSnapshot = vi.fn<Transport["workspaceSnapshot"]>().mockResolvedValue(publication);
  const workspaceChanges = vi.fn<Transport["workspaceChanges"]>().mockResolvedValue({
    workspaceId: publication.workspaceId,
    cursor: publication.cursor,
    resyncRequired: false,
    batches: [],
  });
  const transport: Transport = {
    host,
    appInfo: () => Promise.resolve({ name: "Kubesmith", version: "0.0.0-test" }),
    workspaceSnapshot,
    workspaceChanges,
  };
  render(<TransportProvider transport={transport}><App /></TransportProvider>);
  await screen.findByRole("button", { name: "fixture.yaml" });
  return { workspaceSnapshot, workspaceChanges };
}

const fileSearch = () => screen.getByRole<HTMLInputElement>("searchbox", { name: "Search files" });
const commandSearch = () => screen.getByRole<HTMLInputElement>("combobox", { name: "Search commands" });

function focus(element: HTMLElement) {
  act(() => element.focus());
}

function key(target: HTMLElement, key: string, init?: KeyboardEventInit) {
  return fireEvent.keyDown(target, { key, ...init });
}

afterEach(() => vi.restoreAllMocks());

it("filters localized navigation by its label and keeps file selection after keyboard or pointer execution", async () => {
  const transport = await renderShell();
  const file = await screen.findByRole("button", { name: "fixture.yaml" });
  focus(file);
  key(file, "k", { ctrlKey: true });
  const dialog = screen.getByRole("dialog", { name: "Command palette" });
  const input = commandSearch();
  expect(input).toHaveFocus();
  expect(within(dialog).getAllByRole("option")).toHaveLength(7);
  fireEvent.change(input, { target: { value: "tab-users" } });
  expect(within(dialog).getByText("No matching commands")).toBeVisible();
  fireEvent.change(input, { target: { value: "Users" } });
  expect(within(dialog).getAllByRole("option")).toHaveLength(1);
  key(input, "Enter");
  await waitFor(() => expect(file).toHaveFocus());
  expect(screen.getByRole("tab", { name: "Users" })).toHaveAttribute("aria-selected", "true");
  expect(file).toHaveAttribute("aria-pressed", "true");
  expect(screen.queryByRole("dialog")).toBeNull();

  key(file, "k", { ctrlKey: true });
  fireEvent.change(commandSearch(), { target: { value: "Contexts" } });
  fireEvent.click(screen.getByRole("option", { name: "Contexts" }));
  expect(screen.getByRole("tab", { name: "Contexts" })).toHaveAttribute("aria-selected", "true");
  expect(transport.workspaceSnapshot).toHaveBeenCalledTimes(1);
  expect(transport.workspaceChanges).not.toHaveBeenCalled();
});

it("keeps ordinary and composing input, and keeps one palette for chord repeats and refocus", async () => {
  await renderShell("desktop", "MacIntel");
  const input = fileSearch();
  focus(input);
  fireEvent.change(input, { target: { value: "literal  text" } });
  expect(key(input, "k", { ctrlKey: true })).toBe(true);
  expect(key(input, "c", { metaKey: true })).toBe(true);
  fireEvent.compositionStart(input);
  expect(key(input, "k", { metaKey: true })).toBe(true);
  fireEvent.compositionEnd(input);
  expect(key(input, "k", { metaKey: true, isComposing: true })).toBe(true);
  expect(key(input, "k", { metaKey: true, repeat: true })).toBe(false);
  expect(screen.queryByRole("dialog")).toBeNull();

  key(input, "k", { metaKey: true });
  const command = commandSearch();
  expect(screen.getByText("⌘K")).toBeVisible();
  fireEvent.change(command, { target: { value: "Users" } });
  expect(key(command, "a", { metaKey: true })).toBe(true);
  expect(key(command, "c", { metaKey: true })).toBe(true);
  key(command, "Enter", { isComposing: true });
  expect(screen.getByRole("dialog")).toBeInTheDocument();
  const close = screen.getByRole("button", { name: "Close" });
  focus(close);
  key(close, "k", { metaKey: true, repeat: true });
  expect(close).toHaveFocus();
  key(close, "k", { metaKey: true });
  expect(command).toHaveFocus();
  expect(command).toHaveValue("Users");
  expect(screen.getAllByRole("dialog")).toHaveLength(1);
  key(command, "Escape", { repeat: true });
  expect(screen.getByRole("dialog")).toBeVisible();
  key(command, "Escape");
  await waitFor(() => expect(input).toHaveFocus());
  expect(input).toHaveValue("literal  text");
});

it.each([
  { host: "browser", actions: ["Open file", "Paste YAML", "New kubeconfig"] },
  { host: "desktop", actions: ["Open file", "Open folder", "Paste YAML", "New kubeconfig"] },
] as const)("shows $host Add entries as focusable stubs", async ({ host, actions }) => {
  const transport = await renderShell(host);
  const trigger = screen.getByRole("button", { name: "Add" });
  focus(trigger);
  key(trigger, "Enter");
  const menu = screen.getByRole("menu", { name: "Add" });
  expect(within(menu).getAllByRole("menuitem").map((item) => item.getAttribute("aria-label"))).toEqual(actions);
  for (const action of actions) {
    const item = within(menu).getByRole("menuitem", { name: action });
    expect(item).toHaveAttribute("aria-disabled", "true");
    expect(item).toHaveAccessibleDescription();
    focus(item);
    key(item, "Enter");
    fireEvent.click(item);
    expect(menu).toBeVisible();
    expect(item).toHaveFocus();
  }
  key(menu, "Escape");
  await waitFor(() => expect(trigger).toHaveFocus());
  expect(transport.workspaceSnapshot).toHaveBeenCalledTimes(1);
  expect(transport.workspaceChanges).not.toHaveBeenCalled();
});

it("replaces the Add menu with the palette and returns to the shortcut invoker", async () => {
  await renderShell();
  const search = fileSearch();
  focus(search);
  key(search, "o", { ctrlKey: true });
  const menu = screen.getByRole("menu", { name: "Add" });
  key(menu, "k", { ctrlKey: true });
  expect(screen.queryByRole("menu")).toBeNull();
  const command = commandSearch();
  expect(command).toHaveFocus();
  key(command, "Escape");
  await waitFor(() => expect(search).toHaveFocus());
  expect(screen.queryByRole("dialog")).toBeNull();

  key(search, "o", { ctrlKey: true });
  key(screen.getByRole("menu", { name: "Add" }), ",", { ctrlKey: true });
  const settings = screen.getByRole("button", { name: "Settings" });
  await waitFor(() => expect(settings).toHaveFocus());
  expect(screen.queryByRole("menu")).toBeNull();
  key(settings, "Escape");
  await waitFor(() => expect(search).toHaveFocus());
});

it("uses the search fallback from body and runs Focus file search from a dialog without a trigger", async () => {
  await renderShell();
  key(window.document.body, "k", { ctrlKey: true });
  key(commandSearch(), "Escape");
  await waitFor(() => expect(fileSearch()).toHaveFocus());

  const tab = screen.getByRole("tab", { name: "Servers" });
  focus(tab);
  key(tab, "k", { ctrlKey: true });
  const input = commandSearch();
  fireEvent.change(input, { target: { value: "Focus file" } });
  key(input, "Enter");
  await waitFor(() => expect(fileSearch()).toHaveFocus());
});

it("explains settings from a chord or pointer and dismisses help without a settings operation", async () => {
  const transport = await renderShell();
  const search = fileSearch();
  const settings = screen.getByRole("button", { name: "Settings" });
  focus(search);
  key(search, ",", { ctrlKey: true });
  const tip = await screen.findByRole("tooltip");
  expect(tip).toHaveTextContent("Settings are unavailable in this view.");
  expect(settings).toHaveFocus();
  key(settings, "Escape");
  await waitFor(() => expect(search).toHaveFocus());

  fireEvent.click(settings);
  await waitFor(() => expect(screen.getAllByRole("tooltip").some((tip) =>
    tip.textContent?.includes("Settings are unavailable in this view."),
  )).toBe(true));
  expect(transport.workspaceSnapshot).toHaveBeenCalledTimes(1);
  expect(transport.workspaceChanges).not.toHaveBeenCalled();
});
