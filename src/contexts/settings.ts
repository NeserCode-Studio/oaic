import { createContext, useContext } from "react";

export type SettingsTab = "search" | "general" | "diagnostics";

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
