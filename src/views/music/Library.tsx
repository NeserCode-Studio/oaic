import { useEffect, useState } from "react";
import { Heart, History, RefreshCw } from "lucide-react";

import { CoverImage } from "@/components/music/CoverImage";
import { ProviderLogo } from "@/components/music/ProviderLogo";
import { formatDuration } from "@/components/music/search-model";
import { useTrackActivation } from "@/components/music/use-track-activation";
import {
  LibraryError,
  LibraryPagination,
  LibrarySnapshotNotice,
  LibrarySourceSelector,
} from "@/components/music/UserLibraryControls";
import { SearchRowsSkeleton } from "@/components/music/VirtualSearchResults";
import { Tooltip } from "@/components/framework/Tooltip";
import { TrackContextMenu } from "@/components/music/TrackContextMenu";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { useI18n } from "@/composables";
import {
  asAppError,
  getFavoriteTracks,
  getPlayHistory,
} from "@/lib/music-api";
import type {
  AppError,
  LibrarySnapshot,
  MusicSource,
  Page,
  PlayHistoryEntry,
  Track,
} from "@/shared/music";
import { MusicEmptyState, MusicPage } from "./MusicPage";

const PAGE_SIZE = 20;
type LibraryView = "favorites" | "history";

function LibraryTrackRow({
  track,
  playCount,
  playedAtMs,
}: {
  track: Track;
  playCount?: number;
  playedAtMs?: number | null;
}) {
  const { t } = useI18n();
  const activation = useTrackActivation(track);
  const artists = track.artists.map((artist) => artist.name).join(", ");
  return (
    <TrackContextMenu track={track}>
      <button
        type="button"
        data-track-context-menu-surface
        title={track.title}
        aria-label={`${track.title} - ${
          artists || t(`Music.source.${track.id.source}`)
        }`}
        className="hover:bg-accent/55 focus-visible:ring-ring my-1 flex h-16 w-full min-w-0 items-center gap-3 rounded-md px-3 text-left transition-colors focus-visible:ring-2 focus-visible:outline-none focus-visible:ring-inset"
        onClick={activation.onClick}
        onDoubleClick={activation.onDoubleClick}
      >
        <CoverImage
          source={track.id.source}
          url={track.album?.coverUrl ?? null}
          kind="track"
          className="size-10 rounded-md"
        />
        <div className="min-w-0 flex-1">
          <div className="flex min-w-0 items-center gap-2">
            <span className="min-w-0 truncate text-sm font-medium">
              {track.title}
            </span>
            {!["available", "unknown"].includes(track.availability) ? (
              <Badge variant="outline" className="shrink-0 px-1.5 text-[10px]">
                {t(`Music.availability.${track.availability}`)}
              </Badge>
            ) : null}
          </div>
          <p
            className="text-muted-foreground mt-1 truncate text-xs"
            title={artists}
          >
            {artists || t(`Music.source.${track.id.source}`)}
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-3 text-right">
          {playCount != null ? (
            <div className="hidden sm:block">
              <p className="text-xs tabular-nums">
                {t("Music.library.playCount").replace(
                  "{count}",
                  String(playCount)
                )}
              </p>
              {playedAtMs != null ? (
                <p className="text-muted-foreground mt-1 text-[11px]">
                  {new Date(playedAtMs).toLocaleDateString()}
                </p>
              ) : null}
            </div>
          ) : null}
          <span className="text-muted-foreground text-xs tabular-nums">
            {formatDuration(track.durationMs)}
          </span>
          <ProviderLogo source={track.id.source} className="size-4" />
        </div>
      </button>
    </TrackContextMenu>
  );
}

export default function MusicLibrary() {
  const { t } = useI18n();
  const [source, setSource] = useState<MusicSource>("netease");
  const [view, setView] = useState<LibraryView>("favorites");
  const [pages, setPages] = useState<Record<LibraryView, number>>({
    favorites: 1,
    history: 1,
  });
  const [reload, setReload] = useState(0);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<AppError | null>(null);
  const [favorites, setFavorites] = useState<LibrarySnapshot<
    Page<Track>
  > | null>(null);
  const [history, setHistory] = useState<LibrarySnapshot<
    Page<PlayHistoryEntry>
  > | null>(null);
  const page = pages[view];

  useEffect(() => {
    let active = true;
    setLoading(true);
    setError(null);
    setFavorites(null);
    setHistory(null);
    const request = { page, limit: PAGE_SIZE };
    const load = async () => {
      try {
        if (view === "favorites") {
          const nextFavorites = await getFavoriteTracks(source, request);
          if (!active) return;
          setFavorites(nextFavorites);
        } else {
          const nextHistory = await getPlayHistory(source, request);
          if (!active) return;
          setHistory(nextHistory);
        }
      } catch (reason) {
        if (active) setError(asAppError(reason));
      } finally {
        if (active) setLoading(false);
      }
    };
    void load();
    return () => {
      active = false;
    };
  }, [page, reload, source, view]);

  const current = view === "favorites" ? favorites : history;

  return (
    <MusicPage
      title={t("Music.nav.library")}
      actions={
        <div className="flex items-center gap-2">
          <ToggleGroup
            type="single"
            value={view}
            onValueChange={(value) => {
              if (value === "favorites" || value === "history") setView(value);
            }}
            aria-label={t("Music.nav.library")}
            variant="outline"
          >
            <Tooltip content={t("Music.library.favorites")}>
              <ToggleGroupItem
                value="favorites"
                aria-label={t("Music.library.favorites")}
                className="size-9 p-2"
              >
                <Heart />
              </ToggleGroupItem>
            </Tooltip>
            <Tooltip content={t("Music.library.history")}>
              <ToggleGroupItem
                value="history"
                aria-label={t("Music.library.history")}
                className="size-9 p-2"
              >
                <History />
              </ToggleGroupItem>
            </Tooltip>
          </ToggleGroup>
          <LibrarySourceSelector
            source={source}
            onChange={(nextSource) => {
              setSource(nextSource);
              setPages({ favorites: 1, history: 1 });
            }}
          />
          <Button
            variant="ghost"
            size="icon"
            aria-label={t("Music.library.refresh")}
            title={t("Music.library.refresh")}
            disabled={loading}
            onClick={() => setReload((value) => value + 1)}
          >
            <RefreshCw className={loading ? "animate-spin" : undefined} />
          </Button>
        </div>
      }
    >
      {current?.stale ? (
        <LibrarySnapshotNotice
          stale={current.stale}
          syncedAtMs={current.syncedAtMs}
        />
      ) : null}

      <div aria-busy={loading}>
        {loading ? <SearchRowsSkeleton /> : null}
        {!loading && error ? (
          <LibraryError
            error={error}
            source={source}
            onRetry={() => setReload((value) => value + 1)}
          />
        ) : null}
        {!loading && !error && view === "favorites" && favorites ? (
          favorites.data.items.length ? (
            <div role="list">
              {favorites.data.items.map((track) => (
                <div role="listitem" key={track.id.nativeId}>
                  <LibraryTrackRow track={track} />
                </div>
              ))}
            </div>
          ) : (
            <MusicEmptyState icon={Heart} title={t("Music.library.empty")} />
          )
        ) : null}
        {!loading && !error && view === "history" && history ? (
          history.data.items.length ? (
            <div role="list">
              {history.data.items.map((entry) => (
                <div role="listitem" key={entry.track.id.nativeId}>
                  <LibraryTrackRow
                    track={entry.track}
                    playCount={entry.playCount}
                    playedAtMs={entry.playedAtMs}
                  />
                </div>
              ))}
            </div>
          ) : (
            <MusicEmptyState
              icon={History}
              title={t("Music.library.historyEmpty")}
            />
          )
        ) : null}
      </div>

      {!loading && !error && current ? (
        <LibraryPagination
          page={page}
          hasMore={current.data.hasMore}
          onChange={(nextPage) =>
            setPages((value) => ({ ...value, [view]: nextPage }))
          }
        />
      ) : null}
    </MusicPage>
  );
}
