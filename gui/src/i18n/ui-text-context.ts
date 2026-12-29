import { createContext, use } from "react";
import { createUiTexts } from "@/i18n/ui-texts";

export const UiTextContext = createContext(createUiTexts());

export function useUiTexts() {
  return use(UiTextContext);
}
