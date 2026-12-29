import { render, screen } from "@testing-library/react";
import generatedTexts from "@/generated/ui-texts.json";
import { UiTextProvider } from "@/i18n/UiTextProvider";
import { useUiTexts } from "@/i18n/ui-text-context";
import { createUiTexts, type UiTextCatalog } from "@/i18n/ui-texts";

const name = '<mark>集群 {count} $&</mark>';
const path = "/fictional/配置/{name}.yaml";

function TextConsumer() {
  const texts = useUiTexts();
  return (
    <section lang={texts.language}>
      <button aria-describedby="open-help">{texts.label("action-open-file")}</button>
      <p id="open-help">{texts.help("action-open-file")}</p>
      <p>{texts.label("current-context", { name, count: 99 })}</p>
      <p>{path}</p>
    </section>
  );
}

it.each([
  {
    language: "en",
    label: "Open file",
    help: "Opening a file is unavailable in this view.",
    current: "Current context:",
    join: " ",
  },
  {
    language: "ru",
    label: "Открыть файл",
    help: "Открытие файла недоступно в этом представлении.",
    current: "Текущий контекст:",
    join: " ",
  },
  {
    language: "es",
    label: "Abrir archivo",
    help: "No se pueden abrir archivos desde esta vista.",
    current: "Contexto actual:",
    join: " ",
  },
  {
    language: "de",
    label: "Datei öffnen",
    help: "In dieser Ansicht können keine Dateien geöffnet werden.",
    current: "Aktueller Kontext:",
    join: " ",
  },
  {
    language: "zh",
    label: "打开文件",
    help: "此视图无法打开文件。",
    current: "当前上下文：",
    join: "",
  },
])("renders shared labels, help and literal values in $language", ({ language, label, help, current, join }) => {
  render(
    <UiTextProvider language={language}>
      <TextConsumer />
    </UiTextProvider>,
  );

  const button = screen.getByRole("button", { name: label });
  expect(button).toHaveAccessibleDescription(help);
  expect(button.closest("section")).toHaveAttribute("lang", language);
  expect(screen.getByText(`${current}${join}${name}`).childElementCount).toBe(0);
  expect(screen.getByText(path)).toBeInTheDocument();
});

it.each([undefined, null, "", "system", "fr", "constructor"])(
  "uses English for the unresolved language %s",
  (language) => {
    const texts = createUiTexts(language);

    expect(texts.language).toBe("en");
    expect(texts.label("action-open-file")).toBe("Open file");
  },
);

it("uses English without a provider", () => {
  render(<TextConsumer />);

  expect(screen.getByRole("button", { name: "Open file" })).toHaveAccessibleDescription(
    "Opening a file is unavailable in this view.",
  );
});

it.each([undefined, { label: "Beispieldatei" }, { label: "Beispieldatei", help: " \n " }])(
  "falls back to the whole English entry for a missing or incomplete German entry",
  (entry) => {
    const catalog: UiTextCatalog = {
      en: generatedTexts.en,
      de: entry ? { "action-open-file": entry } : {},
    };

    render(
      <UiTextProvider language="de" catalog={catalog}>
        <TextConsumer />
      </UiTextProvider>,
    );

    expect(screen.getByRole("button", { name: "Open file" })).toHaveAccessibleDescription(
      "Opening a file is unavailable in this view.",
    );
    expect(screen.getByText(`Current context: ${name}`)).toBeInTheDocument();
  },
);

it("matches core named tokens and substitutes each template occurrence once", () => {
  const texts = createUiTexts("en", {
    en: {
      ...generatedTexts.en,
      "current-context": {
        label: "{{name}} {name} {count-2} {count-2} {file} {missing} {UPPER} {under_score} {}",
        help: "{constructor} {empty}",
      },
    },
  });

  expect(texts.label("current-context", { name, "count-2": 0, file: path })).toBe(
    `{${name}} ${name} 0 0 ${path} {missing} {UPPER} {under_score} {}`,
  );
  expect(texts.help("current-context", { empty: "" })).toBe("{constructor} ");
});
