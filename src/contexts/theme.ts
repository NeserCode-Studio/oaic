import { createContext, useContext } from "react";
import type { UseThemeFnReturn } from "@/shared";

export interface ThemeContextValue {
  theme: UseThemeFnReturn["theme"];
  mode: UseThemeFnReturn["mode"];
  palette: UseThemeFnReturn["palette"];
  setThemeMode: UseThemeFnReturn["setThemeMode"];
  setPalette: UseThemeFnReturn["setPalette"];
}

export const ThemeContext = createContext<ThemeContextValue>({
  theme: "light",
  mode: "system",
  palette: "neutral",
  setThemeMode: () => {},
  setPalette: () => {},
});

export function useThemeContext() {
  return useContext(ThemeContext);
}
