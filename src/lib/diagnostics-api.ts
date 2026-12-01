import { invoke } from "@tauri-apps/api/core";

import type { LogLevel, LogSettings } from "@/shared";

export function getRuntimeLogSettings() {
  return invoke<LogSettings>("get_log_settings");
}

export function setRuntimeLogLevel(level: LogLevel) {
  return invoke<LogSettings>("set_runtime_log_level", { level });
}
