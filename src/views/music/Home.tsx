import { useEffect, useMemo, useState } from "react";
import { Link, useSearchParams } from "react-router";
import {
  AlertCircle,
  Bookmark,
  ChevronLeft,
  ChevronRight,
  Clock3,
  Info,
  Play,
  Search,
} from "lucide-react";

import { useI18n } from "@/composables";
import {
  useMusicSearch,
  type SearchSource,
} from "@/composables/useMusicSearch";
import { RecommendationsView } from "@/components/music/RecommendationsView";
import { useProviderCapabilities } from "@/components/music/use-provider-capabilities";
import SearchControls from "@/components/music/SearchControls";
import { CoverImage } from "@/components/music/CoverImage";
import {
  SearchRowsSkeleton,
  VirtualSearchResults,
} from "@/components/music/VirtualSearchResults";
import {
  detailPath,
  flattenSearchResults,
} from "@/components/music/search-model";
import { useTrackActivation } from "@/components/music/use-track-activation";
import { MusicEmptyState, MusicPage } from "./MusicPage";
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { Button } from "@/components/ui/button";
import { Tooltip } from "@/components/framework/Tooltip";
import {
  asAppError,
  listLocalCollectionFavorites,
  listRecentPlays,
  playNow,
} from "@/lib/music-api";
import { runPlaybackCommand } from "@/lib/playback-store";
import {
  MUSIC_UI_EVENTS,
  type AppError,
  type LocalCollectionFavorite,
  type PlayHistoryEntry,
  type SearchKind,
} from "@/shared/music";

const searchKinds: SearchKind[] = ["track", "artist", "album", "playlist"];
const searchSources: SearchSource[] = ["all", "netease", "qq"];
const RECENT_PLAYS_LIMIT = 24;

function searchKind(value: string | null): SearchKind {
  return searchKinds.find((kind) => kind === value) ?? "track";
}

function searchSource(value: string | null): SearchSource {
  return searchSources.find((source) => source === value) ?? "all";
}

function searchPage(value: string | null) {
  const page = Number(value);
  return Number.isSafeInteger(page) && page > 0 ? page : 1;
}

function errorText(error: AppError, t: ReturnType<typeof useI18n>["t"]) {
  const key =
    error.kind === "timeout"
      ? "Music.search.error.timeout"
      : error.kind === "rate_limited"
        ? "Music.search.error.rateLimited"
        : error.kind === "unauthorized" || error.kind === "session_expired"
          ? "Music.search.error.account"
          : "Music.search.error.unavailable";
  return t(key);
}

function localCollectionKey(favorite: LocalCollectionFavorite) {
  const id = favorite.kind === "album" ? favorite.album.id : favorite.artist.id;
  return `${favorite.kind}:${id.source}:${id.nativeId}`;
}

function LocalCollectionFavoriteItem({
  favorite,
}: {
  favorite: LocalCollectionFavorite;
}) {
  const { t } = useI18n();
  const kind = favorite.kind;
  const id = kind === "album" ? favorite.album.id : favorite.artist.id;
  const name = kind === "album" ? favorite.album.name : favorite.artist.name;
  const coverUrl =
    kind === "album" ? favorite.album.coverUrl : favorite.artist.avatarUrl;

  return (
    <Link
      to={detailPath(kind, id)}
      title={name}
      className="bg-muted/25 hover:bg-muted/45 focus-visible:ring-ring flex h-14 min-w-0 items-center gap-3 overflow-hidden rounded-md px-2 transition-colors focus-visible:ring-2 focus-visible:outline-none motion-reduce:transition-none"
    >
      <CoverImage
        source={id.source}
        url={coverUrl}
        kind={kind}
        className={`size-10 ${
          kind === "artist" ? "rounded-full" : "rounded-md"
        }`}
      />
      <span className="min-w-0 flex-1">
        <span className="block truncate text-xs font-semibold">{name}</span>
        <span className="text-muted-foreground mt-0.5 block text-[11px]">
          {t(`Music.search.kind.${kind}`)}
        </span>
      </span>
    </Link>
  );
}

function LocalCollectionFavorites() {
  const { t } = useI18n();
  const [favorites, setFavorites] = useState<LocalCollectionFavorite[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<AppError | null>(null);
  const [revision, setRevision] = useState(0);

  useEffect(() => {
    const refresh = () => setRevision((value) => value + 1);
    window.addEventListener(
      MUSIC_UI_EVENTS.collectionFavoritesChanged,
      refresh
    );
    return () => {
      window.removeEventListener(
        MUSIC_UI_EVENTS.collectionFavoritesChanged,
        refresh
      );
    };
  }, []);

  useEffect(() => {
    let active = true;
    setLoading(true);
    setError(null);
    void listLocalCollectionFavorites()
      .then((items) => {
        if (active) setFavorites(items);
      })
      .catch((reason) => {
        if (active) setError(asAppError(reason));
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [revision]);

  if (loading) {
    return (
      <div
        className="grid grid-cols-[repeat(auto-fill,minmax(11rem,1fr))] gap-2"
        aria-busy="true"
      >
        {Array.from({ length: 4 }, (_, index) => (
          <div
            key={index}
            className="bg-muted/30 h-14 animate-pulse rounded-md"
          >
            <span className="sr-only">{t("Music.detail.loading")}</span>
          </div>
        ))}
      </div>
    );
  }

  if (error) {
    return (
      <div className="bg-destructive/10 flex items-center gap-3 rounded-lg px-4 py-3 text-sm">
        <AlertCircle className="text-destructive size-4 shrink-0" />
        <span className="min-w-0 flex-1">
          {t("Music.home.localCollectionsFailed")}
        </span>
        <code className="text-muted-foreground text-[10px]">{error.code}</code>
        <Button
          type="button"
          variant="outline"
          size="sm"
          onClick={() => setRevision((value) => value + 1)}
        >
          {t("Music.search.retry")}
        </Button>
      </div>
    );
  }

  if (favorites.length === 0) {
    return (
      <div className="bg-muted/20 text-muted-foreground flex min-h-14 items-center gap-3 rounded-md px-4 text-sm">
        <Bookmark className="size-4 shrink-0" />
        <span>{t("Music.home.localCollectionsEmpty")}</span>
      </div>
    );
  }

  return (
    <div className="grid grid-cols-[repeat(auto-fill,minmax(11rem,1fr))] gap-2">
      {favorites.map((favorite) => (
        <LocalCollectionFavoriteItem
          key={localCollectionKey(favorite)}
          favorite={favorite}
        />
      ))}
    </div>
  );
}

function RecentPlayItem({ entry }: { entry: PlayHistoryEntry }) {
  const { t } = useI18n();
  const activation = useTrackActivation(entry.track);

  return (
    <div
      role="listitem"
      className="group bg-muted/35 relative flex h-12 max-w-[min(100%,17rem)] min-w-32 items-center overflow-hidden rounded-md transition-colors motion-reduce:transition-none"
    >
      <CoverImage
        source={entry.track.id.source}
        url={entry.track.album?.coverUrl ?? null}
        kind="track"
        className="absolute inset-0 size-full rounded-none opacity-55 transition-opacity group-focus-within:opacity-75 group-hover:opacity-75 motion-reduce:transition-none"
      />
      <span
        aria-hidden="true"
        className="from-background/95 via-background/80 to-background/35 absolute inset-0 bg-gradient-to-r transition-opacity group-hover:opacity-0 motion-reduce:transition-none"
      />
      <button
        type="button"
        title={entry.track.title}
        className="focus-visible:ring-ring relative z-10 flex h-full min-w-0 items-center px-3 py-1.5 text-left transition-opacity group-hover:opacity-0 focus-visible:ring-2 focus-visible:outline-none focus-visible:ring-inset motion-reduce:transition-none"
        onClick={activation.onClick}
        onDoubleClick={activation.onDoubleClick}
      >
        <span className="max-w-[12rem] min-w-0">
          <span className="block truncate text-xs font-semibold">
            {entry.track.title}
          </span>
          <span className="text-muted-foreground mt-0.5 block truncate text-[11px]">
            {entry.track.artists.map((artist) => artist.name).join(", ")}
          </span>
        </span>
      </button>
      <Tooltip content={t("Music.player.play")}>
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className="bg-background/35 hover:bg-background/55 focus-visible:ring-ring pointer-events-none absolute inset-0 z-20 m-auto size-9 rounded-full opacity-0 transition-opacity group-hover:pointer-events-auto group-hover:opacity-100 focus-visible:pointer-events-auto focus-visible:opacity-100 focus-visible:ring-2 focus-visible:outline-none motion-reduce:transition-none"
          aria-label={`${t("Music.player.play")}: ${entry.track.title}`}
          onClick={() => void runPlaybackCommand(() => playNow(entry.track))}
        >
          <Play className="size-5" />
        </Button>
      </Tooltip>
    </div>
  );
}

function RecentPlays() {
  const { t } = useI18n();
  const [entries, setEntries] = useState<PlayHistoryEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<AppError | null>(null);
  const [revision, setRevision] = useState(0);

  useEffect(() => {
    const refresh = () => setRevision((value) => value + 1);
    window.addEventListener(MUSIC_UI_EVENTS.recentPlayed, refresh);
    return () => {
      window.removeEventListener(MUSIC_UI_EVENTS.recentPlayed, refresh);
    };
  }, []);

  useEffect(() => {
    let active = true;
    setLoading(true);
    setError(null);
    void listRecentPlays(RECENT_PLAYS_LIMIT)
      .then((items) => {
        if (active) setEntries(items);
      })
      .catch((reason) => {
        if (active) setError(asAppError(reason));
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [revision]);

  if (loading) {
    return (
      <div className="flex flex-wrap gap-2" aria-busy="true">
        {Array.from({ length: 8 }, (_, index) => (
          <div
            key={index}
            className={`bg-muted/30 h-12 max-w-full animate-pulse rounded-md ${
              ["w-36", "w-52", "w-44", "w-60"][index % 4]
            }`}
          >
            <span className="sr-only">{t("Music.detail.loading")}</span>
          </div>
        ))}
      </div>
    );
  }

  if (error) {
    return (
      <div className="bg-destructive/10 flex items-center gap-3 rounded-lg px-4 py-3 text-sm">
        <AlertCircle className="text-destructive size-4 shrink-0" />
        <span className="min-w-0 flex-1">{t("Music.home.recentFailed")}</span>
        <code className="text-muted-foreground text-[10px]">{error.code}</code>
        <Button
          type="button"
          variant="outline"
          size="sm"
          onClick={() => setRevision((value) => value + 1)}
        >
          {t("Music.search.retry")}
        </Button>
      </div>
    );
  }

  if (entries.length === 0) {
    return <MusicEmptyState icon={Clock3} title={t("Music.home.empty")} />;
  }

  return (
    <div className="flex flex-wrap gap-2" role="list">
      {entries.map((entry) => (
        <RecentPlayItem
          key={`${entry.track.id.source}:${entry.track.id.nativeId}`}
          entry={entry}
        />
      ))}
    </div>
  );
}

export default function MusicHome() {
  const { t } = useI18n();
  const [searchParams, setSearchParams] = useSearchParams();
  const query = searchParams.get("q") ?? "";
  const source = searchSource(searchParams.get("source"));
  const kind = searchKind(searchParams.get("type"));
  const page = searchPage(searchParams.get("page"));
  const { result, error, loading, retry } = useMusicSearch({
    query,
    kind,
    source,
    page,
  });
  const { descriptors, supportsAny } = useProviderCapabilities();
  const recommendationSource = descriptors?.find((descriptor) =>
    descriptor.capabilities.operations.includes("recommendations")
  )?.source;
  const rows = useMemo(
    () =>
      result?.outcomes.flatMap((outcome) =>
        flattenSearchResults(outcome.results, kind)
      ) ?? [],
    [result, kind]
  );
  const failures = result?.outcomes.filter((outcome) => outcome.error) ?? [];
  const capabilityNotices = failures.filter(
    (outcome) => outcome.error?.code === "provider_capability_unsupported"
  );
  const providerFailures = failures.filter(
    (outcome) => outcome.error?.code !== "provider_capability_unsupported"
  );
  const canShowEmpty =
    result?.outcomes.some(
      (outcome) =>
        outcome.results ||
        (outcome.error &&
          outcome.error.code !== "provider_capability_unsupported")
    ) ?? false;
  const hasMore =
    result?.outcomes.some((outcome) => outcome.results?.page.hasMore) ?? false;
  const searching = query.trim().length > 0;

  const updateSearch = (updates: Record<string, string | null>) => {
    const next = new URLSearchParams(searchParams);
    for (const [key, value] of Object.entries(updates)) {
      if (value === null) {
        next.delete(key);
      } else {
        next.set(key, value);
      }
    }
    setSearchParams(next, { replace: true });
  };
  const changeQuery = (nextQuery: string) => {
    updateSearch({ q: nextQuery || null, page: null });
  };
  const changeKind = (nextKind: string) => {
    updateSearch({
      type: nextKind === "track" ? null : nextKind,
      page: null,
    });
  };
  const changeSource = (nextSource: SearchSource) => {
    updateSearch({
      source: nextSource === "all" ? null : nextSource,
      page: null,
    });
  };
  const changePage = (nextPage: number) =>
    updateSearch({ page: nextPage === 1 ? null : String(nextPage) });

  return (
    <MusicPage
      title={t("Music.nav.home")}
      actions={
        <SearchControls
          query={query}
          onQueryChange={changeQuery}
          source={source}
          onSourceChange={changeSource}
          loading={loading}
        />
      }
    >
      {searching ? (
        <section className="flex flex-col gap-4" aria-busy={loading}>
          <div className="flex flex-wrap items-center justify-between gap-3">
            <Tabs value={kind} onValueChange={changeKind}>
              <TabsList aria-label={t("Music.search.type")}>
                {searchKinds.map((searchKind) => (
                  <TabsTrigger key={searchKind} value={searchKind}>
                    {t(`Music.search.kind.${searchKind}`)}
                  </TabsTrigger>
                ))}
              </TabsList>
            </Tabs>
            <div className="flex items-center gap-2">
              <span className="text-muted-foreground text-xs tabular-nums">
                {t("Music.search.page").replace("{page}", String(page))}
              </span>
              <Tooltip content={t("Music.search.previousPage")}>
                <Button
                  type="button"
                  variant="outline"
                  size="icon"
                  className="size-8"
                  aria-label={t("Music.search.previousPage")}
                  disabled={page <= 1 || loading}
                  onClick={() => changePage(Math.max(1, page - 1))}
                >
                  <ChevronLeft />
                </Button>
              </Tooltip>
              <Tooltip content={t("Music.search.nextPage")}>
                <Button
                  type="button"
                  variant="outline"
                  size="icon"
                  className="size-8"
                  aria-label={t("Music.search.nextPage")}
                  disabled={!hasMore || loading}
                  onClick={() => changePage(page + 1)}
                >
                  <ChevronRight />
                </Button>
              </Tooltip>
            </div>
          </div>

          {error ? (
            <div className="bg-destructive/10 flex items-center gap-3 rounded-lg px-4 py-3 text-sm">
              <AlertCircle className="text-destructive size-4 shrink-0" />
              <span className="min-w-0 flex-1">{errorText(error, t)}</span>
              <Button type="button" variant="outline" size="sm" onClick={retry}>
                {t("Music.search.retry")}
              </Button>
            </div>
          ) : null}

          {capabilityNotices.length > 0 ? (
            <div
              className="bg-muted/25 space-y-1 rounded-lg py-2"
              role="status"
            >
              {capabilityNotices.map((outcome) => (
                <div
                  key={outcome.source}
                  className="text-muted-foreground flex items-center gap-2 px-3 py-1 text-xs"
                >
                  <Info className="size-3.5 shrink-0" />
                  <span>
                    {t("Music.search.capabilityUnsupported")
                      .replace("{source}", t(`Music.source.${outcome.source}`))
                      .replace("{kind}", t(`Music.search.kind.${kind}`))}
                  </span>
                </div>
              ))}
            </div>
          ) : null}

          {providerFailures.length > 0 ? (
            <div
              className="bg-muted/25 space-y-1 rounded-lg py-2"
              role="status"
            >
              {providerFailures.map((outcome) => (
                <div
                  key={outcome.source}
                  className="text-muted-foreground flex items-center gap-2 px-3 py-1 text-xs"
                >
                  <AlertCircle className="text-warning size-3.5 shrink-0" />
                  <span>
                    {t(`Music.source.${outcome.source}`)}:{" "}
                    {errorText(outcome.error!, t)}
                  </span>
                  <code className="text-[10px]">{outcome.error!.code}</code>
                </div>
              ))}
            </div>
          ) : null}

          {loading && rows.length === 0 ? (
            <SearchRowsSkeleton />
          ) : rows.length > 0 ? (
            <VirtualSearchResults rows={rows} />
          ) : !loading && canShowEmpty ? (
            <MusicEmptyState icon={Search} title={t("Music.search.empty")} />
          ) : null}
        </section>
      ) : (
        <>
          {supportsAny("recommendations") && recommendationSource ? (
            <RecommendationsView source={recommendationSource} />
          ) : null}
          <section className="flex flex-col gap-3">
            <h2 className="text-sm font-medium">
              {t("Music.home.localCollections")}
            </h2>
            <LocalCollectionFavorites />
          </section>
          <section className="flex flex-col gap-3">
            <h2 className="text-sm font-medium">{t("Music.home.recent")}</h2>
            <RecentPlays />
          </section>
        </>
      )}
    </MusicPage>
  );
}
