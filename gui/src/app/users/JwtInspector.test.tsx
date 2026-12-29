import { useRef, useState } from "react";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { useWorkspaceOverlays } from "@/app/use-workspace-overlays";
import { TooltipProvider } from "@/components/ui/tooltip";
import { UiTextProvider } from "@/i18n/UiTextProvider";
import { createUiTexts } from "@/i18n/ui-texts";
import { JwtInspector, type JwtInspectorProps, type JwtSummary } from "./JwtInspector";

const summary: JwtSummary = {
  status: "expires-soon",
  header: { alg: "RS256", typ: "JWT", kid: "<span>fictional</span>" },
  times: { iat: { kind: "unreadable" }, exp: { kind: "at", value: "2027-01-03 12:00 UTC" },
    nbf: { kind: "absent" } },
};
const payload = {
  claims: [
    { name: "sub", value: "fictional" },
    { name: "<b>extra</b>", value: "<img src=fictional>" },
    { name: "sub", value: "other" },
  ],
  formattedJson: '{\n  "sub": "fictional",\n  "<b>extra</b>": "<img src=fictional>",\n  "sub": "other"\n}',
};

const button = (name: string) => screen.getByRole("button", { name });

function setup(language = "en") {
  const copy = vi.fn();
  const request = vi.fn();
  const hide = vi.fn();
  const save = vi.fn();
  function View(props: Partial<JwtInspectorProps>) {
    const commands = useWorkspaceOverlays(false, useRef(null), save);
    const [open, setOpen] = useState(false);
    const [shown, setShown] = useState(false);
    return <UiTextProvider language={language}>
      <TooltipProvider>
        <button onClick={() => setOpen(true)}>Inspect</button>
        {open && <JwtInspector summary={summary} payload={shown ? payload : undefined}
          onOpen={commands.showFileDialog} onCloseAutoFocus={commands.hideFileDialog}
          onClose={() => { setOpen(false); setShown(false); }}
          onShowPayload={() => { request(); setShown(true); }}
          onHidePayload={() => { hide(); setShown(false); }}
          onCopy={copy} {...props} />}
      </TooltipProvider>
    </UiTextProvider>;
  }
  const view = render(<View />);
  const trigger = button("Inspect");
  trigger.focus();
  fireEvent.click(trigger);
  return { copy, request, hide, save, trigger, update: (props: Partial<JwtInspectorProps>) => view.rerender(<View {...props} />) };
}

it("shows only the summary until disclosure and copies the original formatted payload on request", () => {
  const { request, copy, hide } = setup();
  expect(screen.getByRole("dialog", { name: "JWT inspector" })).toHaveAccessibleDescription("Signature not verified");
  expect(button("Close")).toHaveFocus();
  for (const value of ["Expires soon", "RS256", "JWT", "<span>fictional</span>", "2027-01-03 12:00 UTC",
    "Unreadable time", "No time specified", "Payload can contain private data"]) {
    expect(screen.getByText(value)).toBeVisible();
  }
  expect(request).not.toHaveBeenCalled();
  expect(screen.queryByText("fictional")).toBeNull();
  expect(screen.queryByText("Copy JSON")).toBeNull();
  fireEvent.click(button("Show payload"));
  expect(request).toHaveBeenCalledTimes(1);
  expect(screen.getByText("Claims")).toHaveFocus();
  expect(screen.getAllByRole("term").slice(-3).map((term) => term.textContent)).toEqual(["sub", "<b>extra</b>", "sub"]);
  expect(screen.getAllByRole("definition").slice(-3).map((value) => value.textContent)).toEqual(
    payload.claims.map((claim) => claim.value));
  expect(screen.queryByRole("img")).toBeNull();
  fireEvent.click(button("Payload JSON"));
  expect(screen.getByText((_, element) => element?.textContent === payload.formattedJson)).toBeVisible();
  expect(screen.getByText("Signature not verified")).toBeVisible();
  expect(copy).not.toHaveBeenCalled();
  fireEvent.click(button("Copy JSON"));
  expect(copy).toHaveBeenCalledExactlyOnceWith(payload.formattedJson);
  fireEvent.click(button("Hide payload"));
  expect(hide).toHaveBeenCalledOnce();
  expect(button("Show payload")).toHaveFocus();
  expect(document.body).not.toHaveTextContent("other");
  fireEvent.click(button("Show payload"));
  expect(screen.getByText("other")).toBeVisible();
});

it("keeps the warning and close action available during a request or refusal", async () => {
  const { trigger, request, update } = setup();
  update({ pending: true });
  expect(screen.getByRole("status")).toHaveTextContent("Working");
  expect(button("Show payload")).toBeDisabled();
  fireEvent.click(button("Show payload"));
  expect(request).not.toHaveBeenCalled();
  update({ summary: undefined, payload, notice: "user-jwt-invalid" });
  expect(screen.getByRole("alert")).toHaveTextContent("Cannot decode token");
  expect(screen.getByText("Signature not verified")).toBeVisible();
  expect(document.body).not.toHaveTextContent("other");
  fireEvent.click(button("Close"));
  await waitFor(() => expect(trigger).toHaveFocus());
});

it("restores focus on Escape and opens a fresh view without a previous disclosure", async () => {
  const { trigger, save } = setup();
  fireEvent.click(button("Show payload"));
  fireEvent.keyDown(document, { key: "s", ctrlKey: true });
  expect(save).not.toHaveBeenCalled();
  fireEvent.keyDown(document, { key: "Escape", repeat: true });
  expect(screen.getByText("other")).toBeVisible();
  fireEvent.keyDown(document, { key: "Escape" });
  await waitFor(() => expect(trigger).toHaveFocus());
  expect(screen.queryByRole("dialog")).toBeNull();
  fireEvent.keyDown(document, { key: "s", ctrlKey: true });
  expect(save).toHaveBeenCalledOnce();
  fireEvent.click(trigger);
  expect(document.body).not.toHaveTextContent("other");
});

it("remasks on the original deadline despite new callbacks and discards an invalidated result", async () => {
  vi.useFakeTimers();
  try {
    const { update, hide } = setup();
    fireEvent.click(button("Show payload"));
    await act(() => vi.advanceTimersByTime(29_000));
    update({ notice: "user-copy-failed" });
    expect(screen.getByRole("alert")).toHaveTextContent("Cannot copy");
    expect(screen.getByText("other")).toBeVisible();
    await act(() => vi.advanceTimersByTime(1_000));
    expect(hide).toHaveBeenCalledOnce();
    expect(document.body).not.toHaveTextContent("other");
    fireEvent.click(button("Show payload"));
    update({ summary: undefined });
    expect(document.body).not.toHaveTextContent("other");
    await act(() => vi.advanceTimersByTime(30_000));
    expect(hide).toHaveBeenCalledOnce();
  } finally {
    vi.useRealTimers();
  }
});

it.each(["en", "ru", "de", "es", "zh"])("explains known claims in %s without guessing unknown ones", async (language) => {
  setup(language);
  const texts = createUiTexts(language);
  fireEvent.click(button(texts.label("user-jwt-show-payload")));
  const [known, unknown] = screen.getAllByRole("term").slice(-3);
  fireEvent.focus(unknown);
  expect(screen.queryByRole("tooltip")).toBeNull();
  fireEvent.focus(known);
  const tooltip = await screen.findByRole("tooltip");
  expect(tooltip).toHaveTextContent(texts.label("jwt-claim.sub"));
  expect(tooltip).toHaveTextContent(texts.help("jwt-claim.sub"));
});
