import { useCallback, useEffect, useState } from "react";

import type { ThemeMode, ThemePalette, ThemeType, UseThemeFn } from "@/shared";
import { createLogger } from "@/lib/logger";

const log = createLogger("Theme");

function systemTheme(): ThemeType {
  return window.matchMedia("(prefers-color-scheme: dark)").matches
    ? "dark"
    : "light";
}

function storedMode(key: string): ThemeMode {
  const stored = localStorage.getItem(key);
  return stored === "light" || stored === "dark" || stored === "system"
    ? stored
    : "system";
}

function storedPalette(key: string): ThemePalette {
  const stored = localStorage.getItem(key);
  return stored === "ember" || stored === "jade" || stored === "aurora"
    ? stored
    : "neutral";
}

export const useTheme: UseThemeFn = ({
  localStorageKey = "theme-mode",
  paletteStorageKey = "theme-palette",
}) => {
  const [mode, setMode] = useState<ThemeMode>(() =>
    storedMode(localStorageKey)
  );
  const [palette, setPaletteState] = useState<ThemePalette>(() =>
    storedPalette(paletteStorageKey)
  );
  const [system, setSystem] = useState<ThemeType>(systemTheme);
  const theme = mode === "system" ? system : mode;

  useEffect(() => {
    const root = document.documentElement;
    root.classList.toggle("dark", theme === "dark");
    root.dataset.palette = palette;
    root.style.colorScheme = theme;
    log.debug("theme applied to DOM", { mode, theme, palette });
  }, [mode, theme, palette]);

  useEffect(() => {
    const media = window.matchMedia("(prefers-color-scheme: dark)");
    const onThemeChange = (event: MediaQueryListEvent) => {
      setSystem(event.matches ? "dark" : "light");
    };
    media.addEventListener("change", onThemeChange);
    return () => media.removeEventListener("change", onThemeChange);
  }, []);

  const setThemeMode = useCallback(
    (nextMode: ThemeMode) => {
      log.info("setThemeMode", nextMode);
      setMode(nextMode);
      localStorage.setItem(localStorageKey, nextMode);
    },
    [localStorageKey]
  );

  const setPalette = useCallback(
    (nextPalette: ThemePalette) => {
      log.info("setPalette", nextPalette);
      setPaletteState(nextPalette);
      localStorage.setItem(paletteStorageKey, nextPalette);
    },
    [paletteStorageKey]
  );

  return { theme, mode, palette, setThemeMode, setPalette };
};
