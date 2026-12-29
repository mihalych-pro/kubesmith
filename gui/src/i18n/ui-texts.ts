import generatedTexts from "@/generated/ui-texts.json";

type UiLanguage = keyof typeof generatedTexts;
export type UiTextKey = keyof typeof generatedTexts.en;

interface UiTextEntry {
  label: string;
  help: string;
}

type UiTextArguments = Readonly<Record<string, string | number>>;
type UiTextEntries = Readonly<Partial<Record<UiTextKey, Partial<UiTextEntry>>>>;

export type UiTextCatalog = { en: Readonly<Record<UiTextKey, UiTextEntry>> } & Partial<
  Record<Exclude<UiLanguage, "en">, UiTextEntries>
>;

/** Returns label and help lookups for the requested language. */
export function createUiTexts(language?: string | null, catalog: UiTextCatalog = generatedTexts) {
  const resolved = language && Object.hasOwn(generatedTexts, language)
    ? (language as UiLanguage)
    : "en";

  function text(key: UiTextKey, field: keyof UiTextEntry, args: UiTextArguments = {}): string {
    const { label, help } = catalog[resolved]?.[key] ?? {};
    const entry = label?.trim() && help?.trim() ? { label, help } : catalog.en[key];

    // Replace placeholders in the template only. Keep the inserted values literal.
    return entry[field].replace(/\{([a-z0-9-]+)\}/g, (token: string, name: string) =>
      Object.hasOwn(args, name) ? String(args[name]) : token,
    );
  }

  return {
    language: resolved,
    label: (key: UiTextKey, args?: UiTextArguments) => text(key, "label", args),
    help: (key: UiTextKey, args?: UiTextArguments) => text(key, "help", args),
  };
}
