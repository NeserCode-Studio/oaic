import { PropsWithChildren } from "react";

export interface I18nTranslateOptions {
  lang?: string;
  key?: string;
}

export type ThemeType = "light" | "dark";
export type ThemeMode = "system" | ThemeType;
export type ThemePalette = "neutral" | "ember" | "jade" | "aurora";
export const THEME_EVENT = "oaic:theme-changed";

export interface ThemeEvent {
  mode: ThemeMode;
  palette: ThemePalette;
}

export interface UseThemeFnReturn {
  theme: ThemeType;
  mode: ThemeMode;
  palette: ThemePalette;
  setThemeMode: (mode: ThemeMode) => void;
  setPalette: (palette: ThemePalette) => void;
}
export type UseThemeFn = (options: {
  localStorageKey?: string;
  paletteStorageKey?: string;
}) => UseThemeFnReturn;

export type TitlebarOperationType =
  "minimize" | "close" | "theme" | "always-on-top";

export type TooltipProps = PropsWithChildren<{
  content: string;
}>;
