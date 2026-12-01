import { invoke } from "@tauri-apps/api/core";

import {
  getRuntimeLogSettings,
  setRuntimeLogLevel,
} from "@/lib/diagnostics-api";
import {
  DEFAULT_LYRIC_STYLE_SETTINGS,
  normalizeLyricStyleSettings,
  type LyricStyleSettings,
} from "@/lib/lyric-style";
import {
  getAudioEffectSettings,
  getDownloadSettings,
  setAudioEffectSettings,
  setDownloadDirectory,
  setDownloadSpeedLimit,
} from "@/lib/music-api";
import {
  getGlobalShortcutSettings,
  setGlobalShortcutSettings,
} from "@/lib/system-api";
import type {
  AudioEffectSettings,
  GlobalShortcutSettings,
  LogLevel,
  LogSettings,
  ThemeMode,
  ThemePalette,
} from "@/shared";

const MAX_SETTINGS_FILE_BYTES = 1024 * 1024;
const MIN_DOWNLOAD_SPEED = 1024 * 1024;
const MAX_DOWNLOAD_SPEED = 100 * 1024 * 1024;
const SHORTCUT_MAX_LENGTH = 64;

interface LocalPreferences {
  themeMode: ThemeMode;
  themePalette: ThemePalette;
  language: "zh-CN" | "en-US";
  autoComplete: boolean;
  alwaysOnTop: boolean;
  lyricsStyle: LyricStyleSettings;
  inAppLyricsVisible: boolean;
  playerSpectrumVisible: boolean;
}

interface BackendSettings {
  downloads: {
    directory: string;
    speedLimitBytesPerSecond: number;
  };
  audioEffects: AudioEffectSettings;
  globalShortcuts: GlobalShortcutSettings;
  logging: LogSettings;
}

export interface AppSettingsSnapshot {
  kind: "oaic-settings";
  version: 1;
  exportedAt: string;
  preferences: LocalPreferences;
  backend: BackendSettings;
}

const LOCAL_STORAGE_KEYS = {
  themeMode: "theme-mode",
  themePalette: "theme-palette",
  language: "app-language",
  autoComplete: "use-auto-complete",
  alwaysOnTop: "app-always-on-top",
  lyricsStyle: "lyrics-style-v1",
  inAppLyricsVisible: "in-app-lyrics-visible-v1",
  playerSpectrumVisible: "player-spectrum-visible-v1",
  logLevel: "app-log-level",
} as const;

export class SettingsTransferError extends Error {
  constructor(readonly code: string) {
    super(code);
    this.name = "SettingsTransferError";
  }
}

function parseStoredValue(raw: string | null, fallback: unknown) {
  if (raw === null) return fallback;
  try {
    return JSON.parse(raw) as unknown;
  } catch {
    return fallback;
  }
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isFiniteNumberInRange(
  value: unknown,
  minimum: number,
  maximum: number
): value is number {
  return (
    typeof value === "number" &&
    Number.isFinite(value) &&
    value >= minimum &&
    value <= maximum
  );
}

function isNullableShortcut(value: unknown): value is string | null {
  return (
    value === null ||
    (typeof value === "string" && value.length <= SHORTCUT_MAX_LENGTH)
  );
}

function parseLyricStyle(value: unknown): LyricStyleSettings | null {
  if (!isRecord(value)) return null;
  const alignment =
    value.alignment === "left" ||
    value.alignment === "right" ||
    value.alignment === "center"
      ? value.alignment
      : null;
  if (
    alignment === null ||
    !isFiniteNumberInRange(value.fontSize, 22, 44) ||
    !isFiniteNumberInRange(value.rowSpacing, 4, 32) ||
    typeof value.wordByWord !== "boolean" ||
    typeof value.activeCharacterScale !== "boolean"
  ) {
    return null;
  }
  return {
    alignment,
    fontSize: value.fontSize,
    rowSpacing: value.rowSpacing,
    wordByWord: value.wordByWord,
    activeCharacterScale: value.activeCharacterScale,
  };
}

function parseLocalPreferences(value: unknown): LocalPreferences | null {
  if (!isRecord(value)) return null;
  const themeMode =
    value.themeMode === "system" ||
    value.themeMode === "light" ||
    value.themeMode === "dark"
      ? value.themeMode
      : null;
  const themePalette =
    value.themePalette === "neutral" ||
    value.themePalette === "ember" ||
    value.themePalette === "jade" ||
    value.themePalette === "aurora"
      ? value.themePalette
      : null;
  const language =
    value.language === "zh-CN" || value.language === "en-US"
      ? value.language
      : null;
  const lyricsStyle = parseLyricStyle(value.lyricsStyle);
  if (
    themeMode === null ||
    themePalette === null ||
    language === null ||
    typeof value.autoComplete !== "boolean" ||
    typeof value.alwaysOnTop !== "boolean" ||
    lyricsStyle === null ||
    typeof value.inAppLyricsVisible !== "boolean" ||
    typeof value.playerSpectrumVisible !== "boolean"
  ) {
    return null;
  }
  return {
    themeMode,
    themePalette,
    language,
    autoComplete: value.autoComplete,
    alwaysOnTop: value.alwaysOnTop,
    lyricsStyle,
    inAppLyricsVisible: value.inAppLyricsVisible,
    playerSpectrumVisible: value.playerSpectrumVisible,
  };
}

function parseAudioEffects(value: unknown): AudioEffectSettings | null {
  if (
    !isRecord(value) ||
    typeof value.normalizationEnabled !== "boolean" ||
    typeof value.replayGainEnabled !== "boolean" ||
    typeof value.equalizerEnabled !== "boolean" ||
    !isFiniteNumberInRange(value.bassGainDb, -12, 12) ||
    !isFiniteNumberInRange(value.midGainDb, -12, 12) ||
    !isFiniteNumberInRange(value.trebleGainDb, -12, 12) ||
    typeof value.fadeEnabled !== "boolean" ||
    !Number.isInteger(value.fadeDurationMs) ||
    !isFiniteNumberInRange(value.fadeDurationMs, 0, 10_000) ||
    typeof value.gaplessEnabled !== "boolean"
  ) {
    return null;
  }
  return {
    normalizationEnabled: value.normalizationEnabled,
    replayGainEnabled: value.replayGainEnabled,
    equalizerEnabled: value.equalizerEnabled,
    bassGainDb: value.bassGainDb,
    midGainDb: value.midGainDb,
    trebleGainDb: value.trebleGainDb,
    fadeEnabled: value.fadeEnabled,
    fadeDurationMs: value.fadeDurationMs,
    gaplessEnabled: value.gaplessEnabled,
  };
}

function parseGlobalShortcuts(value: unknown): GlobalShortcutSettings | null {
  if (
    !isRecord(value) ||
    typeof value.enabled !== "boolean" ||
    !isNullableShortcut(value.playPause) ||
    !isNullableShortcut(value.next) ||
    !isNullableShortcut(value.previous)
  ) {
    return null;
  }
  return {
    enabled: value.enabled,
    playPause: value.playPause,
    next: value.next,
    previous: value.previous,
  };
}

function parseBackendSettings(value: unknown): BackendSettings | null {
  if (!isRecord(value) || !isRecord(value.downloads)) return null;
  const directory = value.downloads.directory;
  const speedLimit = value.downloads.speedLimitBytesPerSecond;
  const audioEffects = parseAudioEffects(value.audioEffects);
  const globalShortcuts = parseGlobalShortcuts(value.globalShortcuts);
  const logging = value.logging;
  const logLevel =
    isRecord(logging) &&
    (logging.level === "debug" ||
      logging.level === "info" ||
      logging.level === "warn" ||
      logging.level === "error")
      ? logging.level
      : null;
  if (
    typeof directory !== "string" ||
    directory.length === 0 ||
    directory.length > 32_767 ||
    typeof speedLimit !== "number" ||
    !Number.isInteger(speedLimit) ||
    !(
      speedLimit === 0 ||
      (speedLimit >= MIN_DOWNLOAD_SPEED && speedLimit <= MAX_DOWNLOAD_SPEED)
    ) ||
    audioEffects === null ||
    globalShortcuts === null ||
    logLevel === null
  ) {
    return null;
  }
  return {
    downloads: {
      directory,
      speedLimitBytesPerSecond: speedLimit,
    },
    audioEffects,
    globalShortcuts,
    logging: { level: logLevel },
  };
}

function parseSettingsSnapshot(value: unknown): AppSettingsSnapshot | null {
  if (
    !isRecord(value) ||
    value.kind !== "oaic-settings" ||
    value.version !== 1 ||
    typeof value.exportedAt !== "string"
  ) {
    return null;
  }
  const preferences = parseLocalPreferences(value.preferences);
  const backend = parseBackendSettings(value.backend);
  if (preferences === null || backend === null) return null;
  return {
    kind: "oaic-settings",
    version: 1,
    exportedAt: value.exportedAt,
    preferences,
    backend,
  };
}

function readLocalPreferences(): LocalPreferences {
  const themeMode = localStorage.getItem(LOCAL_STORAGE_KEYS.themeMode);
  const themePalette = localStorage.getItem(LOCAL_STORAGE_KEYS.themePalette);
  const language = localStorage.getItem(LOCAL_STORAGE_KEYS.language);
  const autoComplete = parseStoredValue(
    localStorage.getItem(LOCAL_STORAGE_KEYS.autoComplete),
    true
  );
  const alwaysOnTop = parseStoredValue(
    localStorage.getItem(LOCAL_STORAGE_KEYS.alwaysOnTop),
    false
  );
  const lyricsStyle = parseStoredValue(
    localStorage.getItem(LOCAL_STORAGE_KEYS.lyricsStyle),
    DEFAULT_LYRIC_STYLE_SETTINGS
  );
  const inAppLyricsVisible = parseStoredValue(
    localStorage.getItem(LOCAL_STORAGE_KEYS.inAppLyricsVisible),
    false
  );
  const playerSpectrumVisible = parseStoredValue(
    localStorage.getItem(LOCAL_STORAGE_KEYS.playerSpectrumVisible),
    true
  );

  return {
    themeMode:
      themeMode === "light" || themeMode === "dark" || themeMode === "system"
        ? themeMode
        : "system",
    themePalette:
      themePalette === "ember" ||
      themePalette === "jade" ||
      themePalette === "aurora"
        ? themePalette
        : "neutral",
    language: language === "en-US" ? "en-US" : "zh-CN",
    autoComplete: typeof autoComplete === "boolean" ? autoComplete : true,
    alwaysOnTop: typeof alwaysOnTop === "boolean" ? alwaysOnTop : false,
    lyricsStyle: normalizeLyricStyleSettings(
      typeof lyricsStyle === "object" && lyricsStyle !== null
        ? (lyricsStyle as Partial<LyricStyleSettings>)
        : null
    ),
    inAppLyricsVisible:
      typeof inAppLyricsVisible === "boolean" ? inAppLyricsVisible : false,
    playerSpectrumVisible:
      typeof playerSpectrumVisible === "boolean" ? playerSpectrumVisible : true,
  };
}

async function readBackendSettings(): Promise<BackendSettings> {
  const [downloads, audioEffects, globalShortcuts, logging] = await Promise.all(
    [
      getDownloadSettings(),
      getAudioEffectSettings(),
      getGlobalShortcutSettings(),
      getRuntimeLogSettings(),
    ]
  );
  return {
    downloads: {
      directory: downloads.directory,
      speedLimitBytesPerSecond: downloads.speedLimitBytesPerSecond,
    },
    audioEffects,
    globalShortcuts,
    logging,
  };
}

export async function createAppSettingsSnapshot(): Promise<AppSettingsSnapshot> {
  return {
    kind: "oaic-settings",
    version: 1,
    exportedAt: new Date().toISOString(),
    preferences: readLocalPreferences(),
    backend: await readBackendSettings(),
  };
}

export async function exportAppSettingsFile() {
  const snapshot = await createAppSettingsSnapshot();
  return invoke<string | null>("export_settings_json", {
    content: JSON.stringify(snapshot, null, 2),
  });
}

function writeLocalPreferences(
  preferences: LocalPreferences,
  logLevel: LogLevel
) {
  const entries: [string, string][] = [
    [LOCAL_STORAGE_KEYS.themeMode, preferences.themeMode],
    [LOCAL_STORAGE_KEYS.themePalette, preferences.themePalette],
    [LOCAL_STORAGE_KEYS.language, preferences.language],
    [LOCAL_STORAGE_KEYS.autoComplete, JSON.stringify(preferences.autoComplete)],
    [LOCAL_STORAGE_KEYS.alwaysOnTop, JSON.stringify(preferences.alwaysOnTop)],
    [LOCAL_STORAGE_KEYS.lyricsStyle, JSON.stringify(preferences.lyricsStyle)],
    [
      LOCAL_STORAGE_KEYS.inAppLyricsVisible,
      JSON.stringify(preferences.inAppLyricsVisible),
    ],
    [
      LOCAL_STORAGE_KEYS.playerSpectrumVisible,
      JSON.stringify(preferences.playerSpectrumVisible),
    ],
    [LOCAL_STORAGE_KEYS.logLevel, logLevel],
  ];
  const previous = new Map(
    entries.map(([key]) => [key, localStorage.getItem(key)])
  );

  try {
    for (const [key, value] of entries) localStorage.setItem(key, value);
  } catch {
    for (const [key, value] of previous) {
      try {
        if (value === null) localStorage.removeItem(key);
        else localStorage.setItem(key, value);
      } catch {
        // Best-effort rollback; the caller still reports the import failure.
      }
    }
    throw new SettingsTransferError("settings_import_local_storage_failed");
  }
}

async function restoreBackendSettings(
  previous: BackendSettings,
  applied: {
    directory: boolean;
    speed: boolean;
    audioEffects: boolean;
    globalShortcuts: boolean;
    logging: boolean;
  }
) {
  const restorations: Promise<unknown>[] = [];
  if (applied.directory) {
    restorations.push(setDownloadDirectory(previous.downloads.directory));
  }
  if (applied.speed) {
    restorations.push(
      setDownloadSpeedLimit(previous.downloads.speedLimitBytesPerSecond)
    );
  }
  if (applied.audioEffects) {
    restorations.push(setAudioEffectSettings(previous.audioEffects));
  }
  if (applied.globalShortcuts) {
    restorations.push(setGlobalShortcutSettings(previous.globalShortcuts));
  }
  if (applied.logging) {
    restorations.push(setRuntimeLogLevel(previous.logging.level));
  }
  await Promise.allSettled(restorations);
}

export async function importAppSettingsFile(content: string) {
  if (new TextEncoder().encode(content).length > MAX_SETTINGS_FILE_BYTES) {
    throw new SettingsTransferError("settings_import_too_large");
  }
  let parsedJson: unknown;
  try {
    parsedJson = JSON.parse(content) as unknown;
  } catch {
    throw new SettingsTransferError("settings_import_json_invalid");
  }
  const next = parseSettingsSnapshot(parsedJson);
  if (next === null) {
    throw new SettingsTransferError("settings_import_invalid");
  }

  const previous = await readBackendSettings();
  const applied = {
    directory: false,
    speed: false,
    audioEffects: false,
    globalShortcuts: false,
    logging: false,
  };

  try {
    await setDownloadDirectory(next.backend.downloads.directory);
    applied.directory = true;
    await setDownloadSpeedLimit(
      next.backend.downloads.speedLimitBytesPerSecond
    );
    applied.speed = true;
    await setAudioEffectSettings(next.backend.audioEffects);
    applied.audioEffects = true;
    await setGlobalShortcutSettings(next.backend.globalShortcuts);
    applied.globalShortcuts = true;
    await setRuntimeLogLevel(next.backend.logging.level);
    applied.logging = true;
    writeLocalPreferences(next.preferences, next.backend.logging.level);
  } catch (reason) {
    await restoreBackendSettings(previous, applied);
    if (reason instanceof SettingsTransferError) throw reason;
    throw reason;
  }
}

export function settingsTransferErrorCode(reason: unknown) {
  if (reason instanceof SettingsTransferError) return reason.code;
  if (
    typeof reason === "object" &&
    reason !== null &&
    "code" in reason &&
    typeof reason.code === "string"
  ) {
    return reason.code;
  }
  return "settings_transfer_failed";
}
