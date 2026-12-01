import { createContext, useContext } from "react";

export type SettingsTab =
  | "search"
  | "general"
  | "appearance"
  | "playback"
  | "downloads"
  | "system"
  | "accounts"
  | "diagnostics"
  | "data";

export interface SettingsDialogContextValue {
  openSettings: (initialTab?: SettingsTab) => void;
  openAbout: () => void;
}

export const SettingsDialogContext = createContext<SettingsDialogContextValue>({
  openSettings: () => {},
  openAbout: () => {},
});

export function useSettingsDialog() {
  return useContext(SettingsDialogContext);
}
