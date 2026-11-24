import { useEffect, useMemo, useRef, useState } from "react";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  AlertCircle,
  FileMusic,
  LoaderCircle,
  Minus,
  Plus,
  RotateCcw,
} from "lucide-react";

import { Tooltip } from "@/components/framework/Tooltip";
import { Button } from "@/components/ui/button";
import { ScrollArea } from "@/components/ui/scroll-area";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { useI18n } from "@/composables";
import { asAppError, getLyrics } from "@/lib/music-api";
import { cn } from "@/lib/utils";
import {
  MUSIC_EVENTS,
  type AppError,
  type LyricLine,
  type Lyrics,
  type PlaybackProgressEvent,
  type PlaybackStateEvent,
  type SourceTrackId,
  type VersionedEvent,
} from "@/shared/music";

const OFFSET_LIMIT_MS = 5_000;
const OFFSET_STEP_MS = 100;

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
  return result;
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
          : (translations.get(line.positionMs) ?? null),
      romanization:
        line.positionMs === null
          ? null
          : (romanizations.get(line.positionMs) ?? null),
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

function usePlaybackPosition(id: SourceTrackId) {
  const [positionMs, setPositionMs] = useState<number | null>(null);
  const key = trackKey(id);

  useEffect(() => {
    let active = true;
    let followsTrack = false;
    let lastVersion = 0;
    const unlisteners: UnlistenFn[] = [];
    setPositionMs(null);

    const register = <T,>(
      eventName: string,
      handler: (event: { payload: VersionedEvent<T> }) => void
    ) => {
      void listen<VersionedEvent<T>>(eventName, handler)
        .then((unlisten) => {
          if (active) unlisteners.push(unlisten);
          else unlisten();
        })
        .catch(() => {
          // Lyrics remain readable when playback events are unavailable.
        });
    };

    register<PlaybackStateEvent>(MUSIC_EVENTS.playbackState, (event) => {
      if (event.payload.version <= lastVersion) return;
      lastVersion = event.payload.version;
      const current = event.payload.payload.track;
      const nextFollowsTrack = current !== null && trackKey(current) === key;
      if (nextFollowsTrack && !followsTrack) setPositionMs(0);
      if (!nextFollowsTrack) setPositionMs(null);
      followsTrack = nextFollowsTrack;
    });
    register<PlaybackProgressEvent>(MUSIC_EVENTS.playbackProgress, (event) => {
      if (!followsTrack || event.payload.version <= lastVersion) return;
      lastVersion = event.payload.version;
      setPositionMs(event.payload.payload.positionMs);
    });

    return () => {
      active = false;
      for (const unlisten of unlisteners) unlisten();
    };
  }, [key]);

  return positionMs;
}

function formatOffset(offsetMs: number) {
  return `${offsetMs >= 0 ? "+" : ""}${(offsetMs / 1_000).toFixed(1)} s`;
}

export function LyricsView({ trackId }: { trackId: SourceTrackId }) {
  const { t } = useI18n();
  const key = trackKey(trackId);
  const [revision, setRevision] = useState(0);
  const [state, setState] = useState<LyricsState | null>(null);
  const [layers, setLayers] = useState<string[]>(["translation"]);
  const [offsetMs, setOffsetMs] = useState(0);
  const viewportRef = useRef<HTMLDivElement>(null);
  const positionMs = usePlaybackPosition(trackId);

  useEffect(() => {
    setOffsetMs(0);
  }, [key]);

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
  const showTranslation = layers.includes("translation");
  const showRomanization = layers.includes("romanization");
  const activeIndex = activeLineIndex(lines, positionMs, offsetMs);
  const virtualizer = useVirtualizer({
    count: lines.length,
    getScrollElement: () => viewportRef.current,
    estimateSize: () => (showTranslation || showRomanization ? 88 : 56),
    overscan: 8,
  });

  useEffect(() => {
    virtualizer.measure();
  }, [showRomanization, showTranslation, virtualizer]);

  useEffect(() => {
    if (activeIndex < 0) return;
    const reducedMotion = window.matchMedia(
      "(prefers-reduced-motion: reduce)"
    ).matches;
    virtualizer.scrollToIndex(activeIndex, {
      align: "center",
      behavior: reducedMotion ? "auto" : "smooth",
    });
  }, [activeIndex, virtualizer]);

  const changeOffset = (next: number) => {
    setOffsetMs(Math.max(-OFFSET_LIMIT_MS, Math.min(OFFSET_LIMIT_MS, next)));
  };

  return (
    <section
      className="flex min-w-0 flex-col gap-4"
      aria-busy={current?.loading ?? true}
    >
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h2 className="text-sm font-medium">{t("Music.lyrics.title")}</h2>
        <ToggleGroup
          type="multiple"
          variant="outline"
          size="sm"
          value={layers}
          onValueChange={setLayers}
          aria-label={t("Music.lyrics.layers")}
        >
          <ToggleGroupItem
            value="translation"
            disabled={!lyrics || lyrics.translation.length === 0}
            aria-label={t("Music.lyrics.translation")}
          >
            {t("Music.lyrics.translation")}
          </ToggleGroupItem>
          <ToggleGroupItem
            value="romanization"
            disabled={!lyrics || lyrics.romanization.length === 0}
            aria-label={t("Music.lyrics.romanization")}
          >
            {t("Music.lyrics.romanization")}
          </ToggleGroupItem>
        </ToggleGroup>
      </div>

      <div className="flex flex-wrap items-center gap-2">
        <span className="text-muted-foreground mr-auto text-xs">
          {t("Music.lyrics.offset")}
        </span>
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
        <output className="w-20 text-center text-xs tabular-nums">
          {formatOffset(offsetMs)}
        </output>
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

      {current?.error ? (
        <div
          className="border-destructive/30 bg-destructive/5 flex items-center gap-3 border-y px-3 py-3 text-sm"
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
          className="text-muted-foreground flex h-64 items-center justify-center gap-2 border-y text-sm"
          role="status"
        >
          <LoaderCircle className="size-4 animate-spin" />
          {t("Music.lyrics.loading")}
        </div>
      ) : null}

      {!lyrics && current && !current.loading && !current.error ? (
        <div className="text-muted-foreground flex h-64 flex-col items-center justify-center gap-3 border-y">
          <FileMusic className="size-7" />
          <p className="text-sm">{t("Music.lyrics.empty")}</p>
        </div>
      ) : null}

      {lyrics && lines.length === 0 ? (
        <div className="text-muted-foreground flex h-64 flex-col items-center justify-center gap-3 border-y">
          <FileMusic className="size-7" />
          <p className="text-sm">{t("Music.lyrics.empty")}</p>
        </div>
      ) : null}

      {lines.length > 0 ? (
        <ScrollArea
          className="h-[26rem] rounded-md border"
          viewportRef={viewportRef}
        >
          <div
            className="relative mx-auto w-full max-w-3xl"
            style={{ height: virtualizer.getTotalSize() }}
            role="list"
            aria-label={t("Music.lyrics.title")}
          >
            {virtualizer.getVirtualItems().map((virtualRow) => {
              const line = lines[virtualRow.index];
              const active = virtualRow.index === activeIndex;
              return (
                <div
                  key={virtualRow.key}
                  data-index={virtualRow.index}
                  ref={virtualizer.measureElement}
                  className="absolute top-0 left-0 w-full px-3 py-1"
                  style={{ transform: `translateY(${virtualRow.start}px)` }}
                  role="listitem"
                  aria-current={active ? "true" : undefined}
                >
                  <div
                    className={cn(
                      "text-muted-foreground rounded-md px-4 py-2.5",
                      active && "bg-accent text-accent-foreground"
                    )}
                  >
                    <p
                      className={cn(
                        "text-sm leading-6 break-words whitespace-pre-wrap",
                        active && "font-medium"
                      )}
                    >
                      {line.text}
                    </p>
                    {showTranslation && line.translation ? (
                      <p className="text-muted-foreground mt-1 text-xs leading-5 break-words whitespace-pre-wrap">
                        {line.translation}
                      </p>
                    ) : null}
                    {showRomanization && line.romanization ? (
                      <p className="text-muted-foreground mt-1 text-xs leading-5 break-words whitespace-pre-wrap">
                        {line.romanization}
                      </p>
                    ) : null}
                  </div>
                </div>
              );
            })}
          </div>
        </ScrollArea>
      ) : null}
    </section>
  );
}
