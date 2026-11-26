import { invoke } from "@tauri-apps/api/core";

import type { GlobalShortcutSettings } from "@/shared/system";

export function getGlobalShortcutSettings() {
  return invoke<GlobalShortcutSettings>("get_global_shortcut_settings");
}

export function setGlobalShortcutSettings(settings: GlobalShortcutSettings) {
  return invoke<GlobalShortcutSettings>("set_global_shortcut_settings", {
    settings,
  });
}
