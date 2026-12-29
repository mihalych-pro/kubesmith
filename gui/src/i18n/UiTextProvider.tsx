import { useMemo, type ReactNode } from "react";
import { UiTextContext } from "@/i18n/ui-text-context";
import { createUiTexts, type UiTextCatalog } from "@/i18n/ui-texts";

interface UiTextProviderProps {
  language?: string | null;
  catalog?: UiTextCatalog;
  children: ReactNode;
}

export function UiTextProvider({ language, catalog, children }: UiTextProviderProps) {
  const texts = useMemo(() => createUiTexts(language, catalog), [language, catalog]);
  return <UiTextContext value={texts}>{children}</UiTextContext>;
}
