export type LyricAlignment = "left" | "center" | "right";

export interface LyricStyleSettings {
  alignment: LyricAlignment;
  fontSize: number;
  rowSpacing: number;
  wordByWord: boolean;
  activeCharacterScale: boolean;
}

export const DEFAULT_LYRIC_STYLE_SETTINGS: LyricStyleSettings = {
  alignment: "center",
  fontSize: 32,
  rowSpacing: 12,
  wordByWord: true,
  activeCharacterScale: true,
};

function clamp(value: unknown, fallback: number, min: number, max: number) {
  return typeof value === "number" && Number.isFinite(value)
    ? Math.min(max, Math.max(min, value))
    : fallback;
}

export function normalizeLyricStyleSettings(
  value: Partial<LyricStyleSettings> | null | undefined
): LyricStyleSettings {
  const alignment =
    value?.alignment === "left" ||
    value?.alignment === "right" ||
    value?.alignment === "center"
      ? value.alignment
      : DEFAULT_LYRIC_STYLE_SETTINGS.alignment;
  return {
    alignment,
    fontSize: clamp(
      value?.fontSize,
      DEFAULT_LYRIC_STYLE_SETTINGS.fontSize,
      22,
      44
    ),
    rowSpacing: clamp(
      value?.rowSpacing,
      DEFAULT_LYRIC_STYLE_SETTINGS.rowSpacing,
      4,
      32
    ),
    wordByWord:
      typeof value?.wordByWord === "boolean"
        ? value.wordByWord
        : DEFAULT_LYRIC_STYLE_SETTINGS.wordByWord,
    activeCharacterScale:
      typeof value?.activeCharacterScale === "boolean"
        ? value.activeCharacterScale
        : DEFAULT_LYRIC_STYLE_SETTINGS.activeCharacterScale,
  };
}
