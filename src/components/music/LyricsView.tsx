import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { useLocalStorageState } from "ahooks";
import {
  AlertCircle,
  CaseSensitive,
  FileMusic,
  Languages,
  LoaderCircle,
  Minus,
  Plus,
  RotateCcw,
  SlidersHorizontal,
} from "lucide-react";
import { Link } from "react-router";

import { Tooltip } from "@/components/framework/Tooltip";
import { LyricStyleHoverCard } from "@/components/music/LyricStyleSettings";
import { detailPath } from "@/components/music/search-model";
import { Button } from "@/components/ui/button";
import {
  HoverCard,
  HoverCardContent,
  HoverCardTrigger,
} from "@/components/ui/hover-card";
import { ScrollArea } from "@/components/ui/scroll-area";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { useI18n } from "@/composables";
import { asAppError, getLyrics, seekPlayback } from "@/lib/music-api";
import {
  DEFAULT_LYRIC_STYLE_SETTINGS,
  normalizeLyricStyleSettings,
  type LyricStyleSettings,
} from "@/lib/lyric-style";
import {
  runPlaybackCommand,
  usePlayback,
  usePlaybackProgressValue,
} from "@/lib/playback-store";
import { cn } from "@/lib/utils";
import {
  type AppError,
  type LyricLine,
  type LyricWord,
  type Lyrics,
  type SourceTrackId,
} from "@/shared/music";

const OFFSET_LIMIT_MS = 5_000;
const OFFSET_STEP_MS = 100;
const FOLLOW_SUSPEND_MS = 4_000;
const DEFAULT_CHARACTER_DURATION_MS = 450;
const TIMED_TEXT_MATCH_WINDOW_MS = 500;
const IN_APP_LYRICS_MIN_CHARACTERS = 2;
const IN_APP_LYRICS_HORIZONTAL_PADDING = 40;
const IN_APP_LYRICS_SCROLL_START_HOLD_RATIO = 0.18;
const IN_APP_LYRICS_SCROLL_END_HOLD_RATIO = 0.12;
const IN_APP_LYRICS_SCROLL_MIN_START_HOLD_MS = 600;
const IN_APP_LYRICS_SCROLL_MAX_START_HOLD_MS = 1_800;
const IN_APP_LYRICS_SCROLL_MIN_END_HOLD_MS = 400;
const IN_APP_LYRICS_SCROLL_MAX_END_HOLD_MS = 1_200;
const IN_APP_LYRICS_SCROLL_MAX_EDGE_HOLD_RATIO = 0.55;
const IN_APP_LYRICS_POSITION_BACKWARD_SNAP_MS = 500;
const IN_APP_LYRICS_POSITION_FORWARD_SNAP_MS = 5_000;
const IN_APP_LYRICS_POSITION_MAX_CORRECTION_RATE = 0.75;
const INTERLUDE_DOT_FONT_SCALE = 0.82;
const INTERLUDE_COUNTDOWN_MS = 3_000;

function inAppLyricsMinWidth(fontSize: number) {
  return (
    Math.ceil(fontSize * IN_APP_LYRICS_MIN_CHARACTERS) +
    IN_APP_LYRICS_HORIZONTAL_PADDING
  );
}

interface LyricsState {
  key: string;
  lyrics: Lyrics | null;
  error: AppError | null;
  loading: boolean;
}

interface DisplayLine extends LyricLine {
  translation: string | null;
  romanization: string | null;
}

interface TimedCharacter {
  text: string;
  positionMs: number;
}

interface TimedTextEntry {
  text: string;
  positionMs: number;
}

function trackKey(id: SourceTrackId) {
  return `${id.source}:${id.nativeId}`;
}

function timedText(lines: LyricLine[]) {
  const result = new Map<number, string>();
  for (const line of lines) {
    if (line.positionMs === null) continue;
    const previous = result.get(line.positionMs);
    result.set(
      line.positionMs,
      previous ? `${previous}\n${line.text}` : line.text
    );
  }
  return Array.from(result, ([positionMs, text]) => ({
    text,
    positionMs,
  })).sort((left, right) => left.positionMs - right.positionMs);
}

function nearbyTimedText(entries: TimedTextEntry[], positionMs: number) {
  let low = 0;
  let high = entries.length;
  while (low < high) {
    const middle = Math.floor((low + high) / 2);
    if (entries[middle].positionMs < positionMs) low = middle + 1;
    else high = middle;
  }

  const candidates = [entries[low - 1], entries[low]].filter(
    (entry): entry is TimedTextEntry => entry !== undefined
  );
  const nearest = candidates.reduce<TimedTextEntry | null>((best, entry) => {
    if (!best) return entry;
    return Math.abs(entry.positionMs - positionMs) <
      Math.abs(best.positionMs - positionMs)
      ? entry
      : best;
  }, null);

  return nearest &&
    Math.abs(nearest.positionMs - positionMs) <= TIMED_TEXT_MATCH_WINDOW_MS
    ? nearest.text
    : null;
}

function displayLines(lyrics: Lyrics | null): DisplayLine[] {
  if (!lyrics) return [];
  const translations = timedText(lyrics.translation);
  const romanizations = timedText(lyrics.romanization);
  return lyrics.original
    .map((line) => ({
      ...line,
      translation:
        line.positionMs === null
          ? null
          : nearbyTimedText(translations, line.positionMs),
      romanization:
        line.positionMs === null
          ? null
          : nearbyTimedText(romanizations, line.positionMs),
    }))
    .sort((left, right) => {
      if (left.positionMs === null) return right.positionMs === null ? 0 : -1;
      if (right.positionMs === null) return 1;
      return left.positionMs - right.positionMs;
    });
}

function activeLineIndex(
  lines: DisplayLine[],
  positionMs: number | null,
  offsetMs: number
) {
  if (positionMs === null) return -1;
  const adjustedPosition = positionMs + offsetMs;
  let low = 0;
  let high = lines.length;
  while (low < high) {
    const middle = Math.floor((low + high) / 2);
    const linePosition = lines[middle].positionMs;
    if (linePosition !== null && linePosition <= adjustedPosition) {
      low = middle + 1;
    } else {
      high = middle;
    }
  }
  const index = low - 1;
  return index >= 0 && lines[index].positionMs !== null ? index : -1;
}

function lineEndMs(line: DisplayLine, next: DisplayLine | undefined) {
  if (line.positionMs === null) return null;
  if (line.durationMs !== null && line.durationMs > 0) {
    return line.positionMs + line.durationMs;
  }
  if (next?.positionMs != null && next.positionMs > line.positionMs) {
    return next.positionMs;
  }
  return null;
}

function inAppLyricsScrollProgress(
  positionMs: number,
  startMs: number,
  endMs: number
) {
  const durationMs = endMs - startMs;
  if (durationMs <= 0) return 0;

  let startHoldMs = Math.min(
    IN_APP_LYRICS_SCROLL_MAX_START_HOLD_MS,
    Math.max(
      IN_APP_LYRICS_SCROLL_MIN_START_HOLD_MS,
      durationMs * IN_APP_LYRICS_SCROLL_START_HOLD_RATIO
    )
  );
  let endHoldMs = Math.min(
    IN_APP_LYRICS_SCROLL_MAX_END_HOLD_MS,
    Math.max(
      IN_APP_LYRICS_SCROLL_MIN_END_HOLD_MS,
      durationMs * IN_APP_LYRICS_SCROLL_END_HOLD_RATIO
    )
  );

  const edgeHoldTotalMs = startHoldMs + endHoldMs;
  const maxEdgeHoldTotalMs =
    durationMs * IN_APP_LYRICS_SCROLL_MAX_EDGE_HOLD_RATIO;
  if (edgeHoldTotalMs > maxEdgeHoldTotalMs) {
    const scale = maxEdgeHoldTotalMs / edgeHoldTotalMs;
    startHoldMs *= scale;
    endHoldMs *= scale;
  }

  const travelStartMs = startMs + startHoldMs;
  const travelEndMs = endMs - endHoldMs;
  if (travelEndMs <= travelStartMs) return 100;

  return Math.max(
    0,
    Math.min(
      100,
      ((positionMs - travelStartMs) / (travelEndMs - travelStartMs)) * 100
    )
  );
}

function timedCharacters(words: LyricWord[], lineEnd: number | null) {
  const characters: TimedCharacter[] = [];
  for (const [wordIndex, word] of words.entries()) {
    const glyphs = Array.from(word.text);
    if (glyphs.length === 0) continue;
    const end =
      word.durationMs != null
        ? word.positionMs + word.durationMs
        : (words[wordIndex + 1]?.positionMs ??
          lineEnd ??
          word.positionMs + DEFAULT_CHARACTER_DURATION_MS);
    const duration = Math.max(1, end - word.positionMs);
    const characterDuration = duration / glyphs.length;
    for (const [characterIndex, text] of glyphs.entries()) {
      characters.push({
        text,
        positionMs: word.positionMs + characterDuration * characterIndex,
      });
    }
  }
  return characters;
}

function characterPlaybackProgress(
  characters: TimedCharacter[],
  adjustedPositionMs: number
) {
  let low = 0;
  let high = characters.length;
  while (low < high) {
    const middle = Math.floor((low + high) / 2);
    if (characters[middle].positionMs <= adjustedPositionMs) low = middle + 1;
    else high = middle;
  }
  const index = low - 1;
  return index;
}

function formatOffset(offsetMs: number) {
  return `${offsetMs >= 0 ? "+" : ""}${(offsetMs / 1_000).toFixed(1)} s`;
}

function CharacterHighlightText({
  trackId,
  line,
  next,
  offsetMs,
  scaleActiveCharacter,
}: {
  trackId: SourceTrackId;
  line: DisplayLine;
  next: DisplayLine | undefined;
  offsetMs: number;
  scaleActiveCharacter: boolean;
}) {
  const lineEnd = lineEndMs(line, next);
  const characters = useMemo(
    () => timedCharacters(line.words, lineEnd),
    [line.words, lineEnd]
  );
  const characterIndex = usePlaybackProgressValue((progress, playback) => {
    if (
      playback.track === null ||
      trackKey(playback.track) !== trackKey(trackId) ||
      progress.stateVersion !== playback.stateVersion
    ) {
      return -1;
    }
    return characterPlaybackProgress(
      characters,
      progress.positionMs + offsetMs
    );
  });

  return (
    <>
      {characters.map((character, index) => {
        const highlighted = index <= characterIndex;
        const active = highlighted && index === characterIndex;
        return (
          <span
            key={`${character.positionMs}-${index}`}
            className="inline-block whitespace-pre-wrap transition-[color,transform] duration-150 ease-out motion-reduce:transition-none"
            style={{
              color: highlighted
                ? "var(--primary)"
                : "color-mix(in oklab, var(--foreground) 28%, transparent)",
              transform:
                scaleActiveCharacter && active ? "scale(1.08)" : "scale(1)",
            }}
          >
            {character.text}
          </span>
        );
      })}
    </>
  );
}

function isInterludeHintLine(line: DisplayLine) {
  const dots = line.text.trim().split(/\s+/);
  return dots.length === 3 && dots.every((dot) => dot === "●");
}

function InterludeHintText({
  trackId,
  line,
  next,
  offsetMs,
  active,
}: {
  trackId: SourceTrackId;
  line: DisplayLine;
  next: DisplayLine | undefined;
  offsetMs: number;
  active: boolean;
}) {
  const { t } = useI18n();
  const filledDots = usePlaybackProgressValue((progress, playback) => {
    if (
      !active ||
      playback.track === null ||
      trackKey(playback.track) !== trackKey(trackId) ||
      progress.stateVersion !== playback.stateVersion
    ) {
      return 0;
    }
    const start = line.positionMs;
    const end = lineEndMs(line, next);
    if (start === null || end === null || end <= start) return 0;
    const remainingMs = end - (progress.positionMs + offsetMs);
    if (remainingMs > INTERLUDE_COUNTDOWN_MS) return 0;
    return Math.max(0, Math.min(3, 4 - Math.ceil(remainingMs / 1_000)));
  });

  return (
    <span
      role="img"
      aria-label={t("Music.lyrics.interlude")}
      className="inline whitespace-pre"
      style={{ fontSize: `${INTERLUDE_DOT_FONT_SCALE}em` }}
    >
      {[0, 1, 2].map((index) => (
        <span
          key={index}
          aria-hidden="true"
          className="transition-colors duration-200 motion-reduce:transition-none"
          style={{
            color:
              index < filledDots
                ? "var(--primary)"
                : "color-mix(in oklab, var(--foreground) 28%, transparent)",
          }}
        >
          {index < 2 ? "● " : "●"}
        </span>
      ))}
    </span>
  );
}

function LyricSegments({ segments }: { segments: LyricLine["segments"] }) {
  return (
    <>
      {segments.map((segment, index) => {
        const link = segment.link;
        if (!link) {
          return (
            <span
              key={`${index}-${segment.text}`}
              className="whitespace-pre-wrap"
            >
              {segment.text}
            </span>
          );
        }
        return (
          <Link
            key={`${index}-${segment.text}`}
            to={detailPath(link.kind, link.id)}
            className="decoration-primary/50 hover:decoration-primary focus-visible:ring-ring rounded-sm underline decoration-1 underline-offset-4 transition-colors focus-visible:ring-2 focus-visible:outline-none"
          >
            {segment.text}
          </Link>
        );
      })}
    </>
  );
}

function InAppLyricScroller({
  active,
  alignment,
  children,
  fontSize,
  line,
  lineHeight,
  lineKey,
  next,
  playing,
  reducedMotion,
  stateVersion,
  trackId,
  wordHighlighted,
}: {
  active: boolean;
  alignment: LyricStyleSettings["alignment"];
  children: ReactNode;
  fontSize: number;
  line: DisplayLine;
  lineHeight: number;
  lineKey: string;
  next: DisplayLine | undefined;
  playing: boolean;
  reducedMotion: boolean;
  stateVersion: number;
  trackId: SourceTrackId;
  wordHighlighted: boolean;
}) {
  const viewportRef = useRef<HTMLDivElement>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const fadeLeftRef = useRef<HTMLDivElement>(null);
  const fadeRightRef = useRef<HTMLDivElement>(null);
  const [scrollRange, setScrollRange] = useState(0);
  const startMs = line.positionMs;
  const endMs = lineEndMs(line, next);
  const sourcePositionMs = usePlaybackProgressValue((progress, playback) => {
    if (
      playback.track === null ||
      trackKey(playback.track) !== trackKey(trackId) ||
      progress.stateVersion !== playback.stateVersion
    ) {
      return null;
    }
    return progress.positionMs;
  });
  const anchor = useRef({
    positionMs: sourcePositionMs ?? startMs ?? 0,
    startedAt: performance.now(),
  });
  const displayPosition = useRef(sourcePositionMs ?? startMs ?? 0);
  const previousSourcePosition = useRef(sourcePositionMs);
  const previousPlaying = useRef(playing);
  const previousStateVersion = useRef(stateVersion);
  const lastOffset = useRef(-1);
  const lastFadeState = useRef({ left: false, right: false });

  const applyPosition = useCallback(
    (positionMs: number) => {
      const content = contentRef.current;
      if (!content) return;
      const progress =
        reducedMotion ||
        !active ||
        startMs === null ||
        endMs === null ||
        endMs <= startMs
          ? 0
          : inAppLyricsScrollProgress(positionMs, startMs, endMs);
      const offset = (scrollRange * progress) / 100;
      if (Math.abs(offset - lastOffset.current) >= 0.01) {
        content.style.transform = `translateX(-${offset.toFixed(2)}px)`;
        lastOffset.current = offset;
      }

      const fadeLeft = scrollRange > 1 && offset > 1;
      const fadeRight = scrollRange > 1 && offset < scrollRange - 1;
      if (lastFadeState.current.left !== fadeLeft) {
        fadeLeftRef.current?.style.setProperty("opacity", fadeLeft ? "1" : "0");
        lastFadeState.current.left = fadeLeft;
      }
      if (lastFadeState.current.right !== fadeRight) {
        fadeRightRef.current?.style.setProperty(
          "opacity",
          fadeRight ? "1" : "0"
        );
        lastFadeState.current.right = fadeRight;
      }
    },
    [active, endMs, reducedMotion, scrollRange, startMs]
  );

  useLayoutEffect(() => {
    const viewport = viewportRef.current;
    const content = contentRef.current;
    if (!viewport || !content) {
      setScrollRange(0);
      return;
    }
    const updateRange = () => {
      const contentWidth = Math.max(content.scrollWidth, viewport.scrollWidth);
      const range = Math.max(0, contentWidth - viewport.clientWidth);
      setScrollRange((current) => (current === range ? current : range));
    };
    updateRange();
    const observer = new ResizeObserver(updateRange);
    observer.observe(viewport);
    observer.observe(content);
    return () => observer.disconnect();
  }, [fontSize, lineKey]);

  useLayoutEffect(() => {
    const sourcePosition = sourcePositionMs ?? startMs ?? 0;
    const now = performance.now();
    const sourceDelta =
      sourcePosition - (previousSourcePosition.current ?? sourcePosition);
    const shouldSnap =
      sourcePositionMs === null ||
      !playing ||
      !previousPlaying.current ||
      stateVersion !== previousStateVersion.current ||
      sourceDelta < -IN_APP_LYRICS_POSITION_BACKWARD_SNAP_MS ||
      sourceDelta > IN_APP_LYRICS_POSITION_FORWARD_SNAP_MS;
    anchor.current = {
      positionMs: sourcePosition,
      startedAt: now,
    };
    previousSourcePosition.current = sourcePositionMs;
    previousPlaying.current = playing;
    previousStateVersion.current = stateVersion;
    if (shouldSnap) {
      displayPosition.current = sourcePosition;
      applyPosition(sourcePosition);
    }
  }, [applyPosition, playing, sourcePositionMs, startMs, stateVersion]);

  useLayoutEffect(() => {
    if (!playing || !active || reducedMotion || scrollRange <= 1) return;
    let frame = 0;
    let previousFrameAt = performance.now();
    const update = (now: number) => {
      const current = anchor.current;
      const idealPosition =
        current.positionMs + Math.max(0, now - current.startedAt);
      const frameElapsed = Math.min(50, Math.max(0, now - previousFrameAt));
      previousFrameAt = now;
      const correction = Math.max(
        -frameElapsed * IN_APP_LYRICS_POSITION_MAX_CORRECTION_RATE,
        Math.min(
          frameElapsed * IN_APP_LYRICS_POSITION_MAX_CORRECTION_RATE,
          idealPosition - displayPosition.current
        )
      );
      displayPosition.current += frameElapsed + correction;
      applyPosition(displayPosition.current);
      frame = requestAnimationFrame(update);
    };
    frame = requestAnimationFrame(update);
    return () => cancelAnimationFrame(frame);
  }, [active, applyPosition, playing, reducedMotion, scrollRange]);

  return (
    <div
      ref={viewportRef}
      className="relative isolate overflow-hidden"
      style={{ height: lineHeight }}
    >
      <div ref={contentRef}>
        <p
          className={cn(
            "w-max whitespace-nowrap",
            active ? "font-semibold" : "font-medium"
          )}
          style={{
            color: !active
              ? "color-mix(in oklab, var(--foreground) 55%, transparent)"
              : !wordHighlighted
                ? "var(--primary)"
                : undefined,
            fontSize,
            lineHeight: `${lineHeight}px`,
            textAlign: alignment,
          }}
        >
          {children}
        </p>
      </div>
      <div
        ref={fadeLeftRef}
        aria-hidden="true"
        className="from-background pointer-events-none absolute inset-y-0 left-0 z-10 w-6 bg-gradient-to-r to-transparent opacity-0"
      />
      <div
        ref={fadeRightRef}
        aria-hidden="true"
        className="from-background pointer-events-none absolute inset-y-0 right-0 z-10 w-6 bg-gradient-to-l to-transparent opacity-0"
      />
    </div>
  );
}

export function InAppLyrics({ className }: { className?: string }) {
  const { t } = useI18n();
  const snapshot = usePlayback();
  const measureRef = useRef<HTMLSpanElement>(null);
  const [panelWidth, setPanelWidth] = useState(() =>
    inAppLyricsMinWidth(DEFAULT_LYRIC_STYLE_SETTINGS.fontSize)
  );
  const [reducedMotion, setReducedMotion] = useState(
    () => window.matchMedia("(prefers-reduced-motion: reduce)").matches
  );
  const [storedStyleSettings] = useLocalStorageState<LyricStyleSettings>(
    "lyrics-style-v1",
    {
      defaultValue: DEFAULT_LYRIC_STYLE_SETTINGS,
      listenStorageChange: true,
    }
  );
  const trackId =
    (snapshot.queue.currentIndex === null
      ? null
      : snapshot.queue.items[snapshot.queue.currentIndex]?.track.id) ??
    snapshot.playback.track;
  const key = trackId ? trackKey(trackId) : null;
  const [state, setState] = useState<LyricsState | null>(null);

  useEffect(() => {
    if (!trackId || !key) {
      setState(null);
      return;
    }
    let active = true;
    setState({ key, lyrics: null, error: null, loading: true });
    void getLyrics({
      source: trackId.source,
      nativeId: trackId.nativeId,
    })
      .then((lyrics) => {
        if (active) setState({ key, lyrics, error: null, loading: false });
      })
      .catch((reason) => {
        if (active) {
          setState({
            key,
            lyrics: null,
            error: asAppError(reason),
            loading: false,
          });
        }
      });
    return () => {
      active = false;
    };
  }, [key, trackId]);

  useEffect(() => {
    const media = window.matchMedia("(prefers-reduced-motion: reduce)");
    const update = () => setReducedMotion(media.matches);
    update();
    media.addEventListener("change", update);
    return () => media.removeEventListener("change", update);
  }, []);

  const current = state?.key === key ? state : null;
  const lyrics = current?.lyrics ?? null;
  const lines = useMemo(() => displayLines(lyrics), [lyrics]);
  const lyricLines = useMemo(() => {
    const actualLyrics = lines.filter((line) => line.segments.length === 0);
    return actualLyrics.length > 0 ? actualLyrics : lines;
  }, [lines]);
  const styleSettings = useMemo(
    () => normalizeLyricStyleSettings(storedStyleSettings),
    [storedStyleSettings]
  );
  const wordLyricsAvailable = useMemo(
    () => lyricLines.some((line) => line.words.length > 0),
    [lyricLines]
  );
  const showWordByWord = styleSettings.wordByWord && wordLyricsAvailable;
  const activeIndex = usePlaybackProgressValue((progress, playback) => {
    if (
      !trackId ||
      playback.track === null ||
      trackKey(playback.track) !== trackKey(trackId) ||
      progress.stateVersion !== playback.stateVersion
    ) {
      return -1;
    }
    return activeLineIndex(lyricLines, progress.positionMs, 0);
  });
  const lineIndex = activeIndex >= 0 ? activeIndex : 0;
  const line = lyricLines[lineIndex];
  const lineRenderKey = `${line?.positionMs ?? "static"}-${lineIndex}`;
  const lineIsActive = activeIndex >= 0;
  const lineText = line?.text ?? "";
  const measuredFontSize =
    line && isInterludeHintLine(line)
      ? styleSettings.fontSize * INTERLUDE_DOT_FONT_SCALE
      : styleSettings.fontSize;
  const statusText = current?.loading
    ? t("Music.lyrics.loading")
    : current?.error
      ? t("Music.lyrics.failed")
      : t("Music.lyrics.empty");
  const lineHeight = Math.round(styleSettings.fontSize * 1.34);

  useLayoutEffect(() => {
    const node = measureRef.current;
    if (!node) return;
    const updateWidth = () => {
      setPanelWidth(
        Math.max(
          inAppLyricsMinWidth(styleSettings.fontSize),
          Math.ceil(node.getBoundingClientRect().width)
        )
      );
    };
    updateWidth();
    const observer = new ResizeObserver(updateWidth);
    observer.observe(node);
    return () => observer.disconnect();
  }, [lineIsActive, lineText, statusText, styleSettings.fontSize]);

  if (!trackId) return null;

  const characterHighlighted =
    line !== undefined &&
    activeIndex >= 0 &&
    showWordByWord &&
    line.words.length > 0;
  const mainText =
    characterHighlighted && line ? (
      <CharacterHighlightText
        trackId={trackId}
        line={line}
        next={lyricLines[lineIndex + 1]}
        offsetMs={0}
        scaleActiveCharacter={styleSettings.activeCharacterScale}
      />
    ) : line && isInterludeHintLine(line) ? (
      <InterludeHintText
        trackId={trackId}
        line={line}
        next={lyricLines[lineIndex + 1]}
        offsetMs={0}
        active={lineIsActive}
      />
    ) : line?.segments.length ? (
      <LyricSegments segments={line.segments} />
    ) : (
      line?.text
    );

  return (
    <section
      className={cn("pointer-events-auto w-fit", className)}
      role="status"
      aria-live="polite"
      aria-atomic="true"
    >
      <span
        ref={measureRef}
        aria-hidden="true"
        className={cn(
          "pointer-events-none invisible absolute top-0 left-0 inline-block w-max px-5 whitespace-pre",
          lineIsActive ? "font-semibold" : "font-medium"
        )}
        style={{ fontSize: measuredFontSize }}
      >
        {lineText || statusText}
      </span>
      <div
        className="bg-background text-foreground border-border max-w-[min(34rem,calc(100vw-2rem))] overflow-hidden rounded-xl border px-5 py-3"
        style={{ width: panelWidth }}
      >
        <div
          className="w-max"
          style={{
            maxWidth: "calc(min(34rem, calc(100vw - 2rem)) - 2.5rem)",
          }}
        >
          {current?.loading ? (
            <div className="text-muted-foreground flex items-center gap-2 text-sm">
              <LoaderCircle className="size-4 animate-spin" />
              {t("Music.lyrics.loading")}
            </div>
          ) : line ? (
            <InAppLyricScroller
              key={lineRenderKey}
              active={lineIsActive}
              alignment={styleSettings.alignment}
              fontSize={styleSettings.fontSize}
              line={line}
              lineHeight={lineHeight}
              lineKey={lineRenderKey}
              next={lyricLines[lineIndex + 1]}
              playing={snapshot.playback.state === "playing"}
              reducedMotion={reducedMotion}
              stateVersion={snapshot.playback.stateVersion}
              trackId={trackId}
              wordHighlighted={characterHighlighted}
            >
              {mainText}
            </InAppLyricScroller>
          ) : (
            <p className="text-muted-foreground text-sm">
              {current?.error
                ? t("Music.lyrics.failed")
                : t("Music.lyrics.empty")}
            </p>
          )}
        </div>
      </div>
    </section>
  );
}

export function LyricsView({
  trackId,
  immersive = false,
  className,
}: {
  trackId: SourceTrackId;
  immersive?: boolean;
  className?: string;
}) {
  const { t } = useI18n();
  const [storedStyleSettings, setStoredStyleSettings] =
    useLocalStorageState<LyricStyleSettings>("lyrics-style-v1", {
      defaultValue: DEFAULT_LYRIC_STYLE_SETTINGS,
      listenStorageChange: true,
    });
  const key = trackKey(trackId);
  const [revision, setRevision] = useState(0);
  const [state, setState] = useState<LyricsState | null>(null);
  const [layers, setLayers] = useState<string[]>(["translation"]);
  const [offsetMs, setOffsetMs] = useState(0);
  const viewportRef = useRef<HTMLDivElement>(null);
  const contentRef = useRef<HTMLDivElement>(null);
  const rowRefs = useRef(new Map<number, HTMLDivElement>());
  const followPausedUntil = useRef(0);
  const resumeTimer = useRef<number | null>(null);
  const initiallyAlignedTrack = useRef<string | null>(null);
  const activeIndexRef = useRef(-1);

  useEffect(() => {
    setOffsetMs(0);
    followPausedUntil.current = 0;
    if (resumeTimer.current !== null) {
      window.clearTimeout(resumeTimer.current);
      resumeTimer.current = null;
    }
  }, [key]);

  useEffect(
    () => () => {
      if (resumeTimer.current !== null) {
        window.clearTimeout(resumeTimer.current);
      }
    },
    []
  );

  useEffect(() => {
    let active = true;
    setState({ key, lyrics: null, error: null, loading: true });
    void getLyrics({
      source: trackId.source,
      nativeId: trackId.nativeId,
    })
      .then((lyrics) => {
        if (active) setState({ key, lyrics, error: null, loading: false });
      })
      .catch((reason) => {
        if (active) {
          setState({
            key,
            lyrics: null,
            error: asAppError(reason),
            loading: false,
          });
        }
      });
    return () => {
      active = false;
    };
  }, [key, revision, trackId.nativeId, trackId.source]);

  const current = state?.key === key ? state : null;
  const lyrics = current?.lyrics ?? null;
  const lines = useMemo(() => displayLines(lyrics), [lyrics]);
  const styleSettings = useMemo(
    () => normalizeLyricStyleSettings(storedStyleSettings),
    [storedStyleSettings]
  );
  const wordLyricsAvailable = useMemo(
    () => lines.some((line) => line.words.length > 0),
    [lines]
  );
  const showWordByWord = styleSettings.wordByWord && wordLyricsAvailable;
  const showTranslation = layers.includes("translation");
  const showRomanization = layers.includes("romanization");
  const activeIndex = usePlaybackProgressValue((progress, playback) => {
    if (
      playback.track === null ||
      trackKey(playback.track) !== key ||
      progress.stateVersion !== playback.stateVersion
    ) {
      return -1;
    }
    return activeLineIndex(lines, progress.positionMs, offsetMs);
  });

  useLayoutEffect(() => {
    activeIndexRef.current = activeIndex;
  }, [activeIndex]);

  const setRowRef = useCallback(
    (index: number, node: HTMLDivElement | null) => {
      if (node) rowRefs.current.set(index, node);
      else rowRefs.current.delete(index);
    },
    []
  );

  const centerLine = useCallback((index: number, behavior: ScrollBehavior) => {
    const viewport = viewportRef.current;
    const row = rowRefs.current.get(index);
    if (!viewport || !row || index < 0) return;
    const maxScroll = Math.max(
      0,
      viewport.scrollHeight - viewport.clientHeight
    );
    const nextScroll = Math.min(
      maxScroll,
      Math.max(
        0,
        row.offsetTop - (viewport.clientHeight - row.offsetHeight) / 2
      )
    );
    if (Math.abs(viewport.scrollTop - nextScroll) < 1) return;
    viewport.scrollTo({ top: nextScroll, behavior });
  }, []);

  const clearFollowPause = useCallback(() => {
    followPausedUntil.current = 0;
    if (resumeTimer.current !== null) {
      window.clearTimeout(resumeTimer.current);
      resumeTimer.current = null;
    }
  }, []);

  const resumeFollow = useCallback(() => {
    clearFollowPause();
    const index = activeIndexRef.current;
    if (index < 0) return;
    const reducedMotion = window.matchMedia(
      "(prefers-reduced-motion: reduce)"
    ).matches;
    centerLine(index, reducedMotion ? "auto" : "smooth");
  }, [centerLine, clearFollowPause]);

  useLayoutEffect(() => {
    if (activeIndex < 0 || lines.length === 0) return;
    const initial = initiallyAlignedTrack.current !== key;
    if (!initial && Date.now() < followPausedUntil.current) return;
    const reducedMotion = window.matchMedia(
      "(prefers-reduced-motion: reduce)"
    ).matches;
    const behavior = initial || reducedMotion ? "auto" : "smooth";
    let frame = 0;
    frame = requestAnimationFrame(() => {
      centerLine(activeIndex, behavior);
      if (initial) initiallyAlignedTrack.current = key;
    });
    return () => cancelAnimationFrame(frame);
  }, [activeIndex, centerLine, key, lines.length]);

  useLayoutEffect(() => {
    const viewport = viewportRef.current;
    const content = contentRef.current;
    if (!viewport || !content) return;
    let frame = 0;
    let settleTimer = 0;
    const observer = new ResizeObserver(() => {
      const index = activeIndexRef.current;
      if (index < 0 || Date.now() < followPausedUntil.current) return;
      cancelAnimationFrame(frame);
      window.clearTimeout(settleTimer);
      frame = requestAnimationFrame(() => {
        centerLine(index, "auto");
        settleTimer = window.setTimeout(() => centerLine(index, "auto"), 120);
      });
    });
    observer.observe(viewport);
    observer.observe(content);
    return () => {
      observer.disconnect();
      cancelAnimationFrame(frame);
      window.clearTimeout(settleTimer);
    };
  }, [centerLine, lines.length]);

  const suspendFollow = useCallback(() => {
    followPausedUntil.current = Date.now() + FOLLOW_SUSPEND_MS;
    if (resumeTimer.current !== null) {
      window.clearTimeout(resumeTimer.current);
    }
    resumeTimer.current = window.setTimeout(() => {
      resumeTimer.current = null;
      resumeFollow();
    }, FOLLOW_SUSPEND_MS);
  }, [resumeFollow]);

  const changeOffset = (next: number) => {
    clearFollowPause();
    setOffsetMs(Math.max(-OFFSET_LIMIT_MS, Math.min(OFFSET_LIMIT_MS, next)));
  };

  const seekToLine = (line: DisplayLine) => {
    if (line.positionMs === null) return;
    clearFollowPause();
    const target = Math.max(0, line.positionMs - offsetMs);
    void runPlaybackCommand(() => seekPlayback(target));
  };

  const activeFontSize = styleSettings.fontSize;
  const activeLineHeight = Math.round(activeFontSize * 1.34);
  const nearFontSize = Math.round(activeFontSize * 0.64);
  const nearLineHeight = Math.round(nearFontSize * 1.5);
  const farFontSize = Math.max(14, Math.round(activeFontSize * 0.57));
  const farLineHeight = Math.round(farFontSize * 1.5);
  const translationFontSize = Math.max(12, Math.round(activeFontSize * 0.4));
  const romanizationFontSize = Math.max(10, Math.round(activeFontSize * 0.34));

  return (
    <section
      className={cn(
        "relative flex min-w-0 flex-col",
        immersive && "h-full min-h-0",
        className
      )}
      aria-busy={current?.loading ?? true}
    >
      <div className="relative z-20 flex h-10 shrink-0 items-center justify-end gap-1">
        <ToggleGroup
          type="multiple"
          size="sm"
          value={layers}
          onValueChange={setLayers}
          aria-label={t("Music.lyrics.layers")}
          className="bg-background/20 rounded-full p-0.5 backdrop-blur-md"
        >
          <Tooltip content={t("Music.lyrics.translation")}>
            <ToggleGroupItem
              value="translation"
              disabled={!lyrics || lyrics.translation.length === 0}
              aria-label={t("Music.lyrics.translation")}
              className="text-foreground/55 data-[state=on]:bg-background/40 data-[state=on]:text-foreground size-8 rounded-full px-0 first:rounded-full last:rounded-full"
            >
              <Languages className="size-4" />
            </ToggleGroupItem>
          </Tooltip>
          <Tooltip content={t("Music.lyrics.romanization")}>
            <ToggleGroupItem
              value="romanization"
              disabled={!lyrics || lyrics.romanization.length === 0}
              aria-label={t("Music.lyrics.romanization")}
              className="text-foreground/55 data-[state=on]:bg-background/40 data-[state=on]:text-foreground size-8 rounded-full px-0 first:rounded-full last:rounded-full"
            >
              <CaseSensitive className="size-4" />
            </ToggleGroupItem>
          </Tooltip>
        </ToggleGroup>

        <LyricStyleHoverCard
          value={styleSettings}
          onChange={setStoredStyleSettings}
          wordLyricsAvailable={wordLyricsAvailable}
        />

        <HoverCard openDelay={120} closeDelay={280}>
          <HoverCardTrigger asChild>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="bg-background/20 text-foreground/55 hover:bg-background/35 hover:text-foreground size-8 rounded-full backdrop-blur-md"
              aria-label={t("Music.lyrics.settings")}
              title={t("Music.lyrics.settings")}
            >
              <SlidersHorizontal className="size-4" />
            </Button>
          </HoverCardTrigger>
          <HoverCardContent
            align="end"
            sideOffset={8}
            className="bg-popover/95 w-72 border-0 p-4 shadow-2xl backdrop-blur-xl"
          >
            <div className="flex items-center justify-between gap-4">
              <span className="text-sm font-medium">
                {t("Music.lyrics.offset")}
              </span>
              <output className="text-muted-foreground text-xs tabular-nums">
                {formatOffset(offsetMs)}
              </output>
            </div>
            <div className="mt-3 flex items-center justify-end gap-1">
              <Tooltip content={t("Music.lyrics.decreaseOffset")}>
                <Button
                  type="button"
                  variant="outline"
                  size="icon"
                  className="size-8"
                  aria-label={t("Music.lyrics.decreaseOffset")}
                  disabled={!lyrics || offsetMs <= -OFFSET_LIMIT_MS}
                  onClick={() => changeOffset(offsetMs - OFFSET_STEP_MS)}
                >
                  <Minus />
                </Button>
              </Tooltip>
              <Tooltip content={t("Music.lyrics.increaseOffset")}>
                <Button
                  type="button"
                  variant="outline"
                  size="icon"
                  className="size-8"
                  aria-label={t("Music.lyrics.increaseOffset")}
                  disabled={!lyrics || offsetMs >= OFFSET_LIMIT_MS}
                  onClick={() => changeOffset(offsetMs + OFFSET_STEP_MS)}
                >
                  <Plus />
                </Button>
              </Tooltip>
              <Tooltip content={t("Music.lyrics.resetOffset")}>
                <Button
                  type="button"
                  variant="ghost"
                  size="icon"
                  className="size-8"
                  aria-label={t("Music.lyrics.resetOffset")}
                  disabled={!lyrics || offsetMs === 0}
                  onClick={() => changeOffset(0)}
                >
                  <RotateCcw />
                </Button>
              </Tooltip>
            </div>
          </HoverCardContent>
        </HoverCard>
      </div>

      {current?.error ? (
        <div
          className="bg-destructive/10 flex items-center gap-3 rounded-lg px-4 py-3 text-sm"
          role="alert"
        >
          <AlertCircle className="text-destructive size-4 shrink-0" />
          <span className="min-w-0 flex-1">{t("Music.lyrics.failed")}</span>
          <code className="text-muted-foreground hidden text-[10px] min-[900px]:inline">
            {current.error.code}
          </code>
          <Button
            type="button"
            variant="outline"
            size="sm"
            onClick={() => setRevision((value) => value + 1)}
          >
            {t("Music.search.retry")}
          </Button>
        </div>
      ) : null}

      {!lyrics && (current?.loading ?? true) ? (
        <div
          className="bg-muted/30 text-muted-foreground flex min-h-40 flex-1 items-center justify-center gap-2 rounded-lg text-sm"
          role="status"
        >
          <LoaderCircle className="size-4 animate-spin" />
          {t("Music.lyrics.loading")}
        </div>
      ) : null}

      {!lyrics && current && !current.loading && !current.error ? (
        <div className="bg-muted/30 text-muted-foreground flex min-h-40 flex-1 flex-col items-center justify-center gap-3 rounded-lg">
          <FileMusic className="size-7" />
          <p className="text-sm">{t("Music.lyrics.empty")}</p>
        </div>
      ) : null}

      {lyrics && lines.length === 0 ? (
        <div className="bg-muted/30 text-muted-foreground flex min-h-40 flex-1 flex-col items-center justify-center gap-3 rounded-lg">
          <FileMusic className="size-7" />
          <p className="text-sm">{t("Music.lyrics.empty")}</p>
        </div>
      ) : null}

      {lines.length > 0 ? (
        <ScrollArea
          className={cn(
            "min-h-0 flex-1",
            immersive ? "lyrics-stage" : "bg-muted/20 h-[26rem] rounded-lg"
          )}
          viewportRef={viewportRef}
          onWheelCapture={suspendFollow}
          onTouchStartCapture={suspendFollow}
          onPointerDownCapture={suspendFollow}
        >
          <div
            ref={contentRef}
            className={cn(
              "relative mx-auto w-full max-w-4xl",
              immersive ? "pt-[38vh] pb-[42vh]" : "py-8"
            )}
            role="list"
            aria-label={t("Music.lyrics.title")}
          >
            {lines.map((line, index) => {
              const active = index === activeIndex;
              const distance = Math.abs(index - activeIndex);
              const lineStateClass = active
                ? "text-primary"
                : distance <= 1
                  ? "text-foreground/55 hover:text-foreground/85 opacity-90"
                  : distance === 2
                    ? "text-foreground/40 hover:text-foreground/70 opacity-80"
                    : "text-foreground/25 hover:text-foreground/60 opacity-70";
              const mainText =
                active && showWordByWord && line.words.length > 0 ? (
                  <CharacterHighlightText
                    trackId={trackId}
                    line={line}
                    next={lines[index + 1]}
                    offsetMs={offsetMs}
                    scaleActiveCharacter={styleSettings.activeCharacterScale}
                  />
                ) : isInterludeHintLine(line) ? (
                  <InterludeHintText
                    trackId={trackId}
                    line={line}
                    next={lines[index + 1]}
                    offsetMs={offsetMs}
                    active={active}
                  />
                ) : line.segments.length > 0 ? (
                  <LyricSegments segments={line.segments} />
                ) : (
                  line.text
                );
              const lineBody = (
                <>
                  <p
                    className={cn(
                      "break-words whitespace-pre-wrap",
                      active ? "font-semibold" : "font-medium"
                    )}
                    style={{
                      fontSize: active
                        ? activeFontSize
                        : distance <= 1
                          ? nearFontSize
                          : farFontSize,
                      lineHeight: `${active ? activeLineHeight : distance <= 1 ? nearLineHeight : farLineHeight}px`,
                    }}
                  >
                    {mainText}
                  </p>
                  {showTranslation && line.translation ? (
                    <p
                      className={cn(
                        "mt-1 break-words whitespace-pre-wrap",
                        active
                          ? "text-foreground/80"
                          : "text-muted-foreground/70"
                      )}
                      style={{
                        fontSize: translationFontSize,
                        lineHeight: `${Math.round(translationFontSize * 1.45)}px`,
                      }}
                    >
                      {line.translation}
                    </p>
                  ) : null}
                  {showRomanization && line.romanization ? (
                    <p
                      className={cn(
                        "mt-0.5 break-words whitespace-pre-wrap",
                        active
                          ? "text-foreground/65"
                          : "text-muted-foreground/60"
                      )}
                      style={{
                        fontSize: romanizationFontSize,
                        lineHeight: `${Math.round(romanizationFontSize * 1.5)}px`,
                      }}
                    >
                      {line.romanization}
                    </p>
                  ) : null}
                </>
              );

              return (
                <div
                  key={`${line.positionMs ?? "static"}-${index}`}
                  ref={(node) => setRowRef(index, node)}
                  className="w-full px-3 min-[1100px]:px-5"
                  style={{
                    paddingTop: styleSettings.rowSpacing,
                    paddingBottom: styleSettings.rowSpacing,
                  }}
                  role="listitem"
                >
                  {line.segments.some((segment) => segment.link) ? (
                    <div
                      aria-current={active ? "true" : undefined}
                      className={cn(
                        "relative w-full rounded-md px-3 py-2 transition-[color,opacity,text-shadow] duration-300 ease-[cubic-bezier(0.22,1,0.36,1)]",
                        lineStateClass
                      )}
                      style={{ textAlign: styleSettings.alignment }}
                    >
                      {lineBody}
                    </div>
                  ) : (
                    <button
                      type="button"
                      disabled={line.positionMs === null}
                      aria-current={active ? "true" : undefined}
                      className={cn(
                        "focus-visible:ring-ring relative w-full rounded-md px-3 py-2 transition-[color,opacity,text-shadow] duration-300 ease-[cubic-bezier(0.22,1,0.36,1)] focus-visible:ring-2 focus-visible:outline-none disabled:cursor-default",
                        lineStateClass
                      )}
                      style={{ textAlign: styleSettings.alignment }}
                      onClick={() => seekToLine(line)}
                    >
                      {lineBody}
                    </button>
                  )}
                </div>
              );
            })}
          </div>
        </ScrollArea>
      ) : null}
    </section>
  );
}
