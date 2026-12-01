import { useEffect, useState, type ReactNode } from "react";
import {
  AlertCircle,
  ArrowLeft,
  CheckCheck,
  ChevronLeft,
  ChevronRight,
  Heart,
  Link2,
  ListChecks,
  ListEnd,
  ListMusic,
  ListPlus,
  ListStart,
  ListX,
  LoaderCircle,
  MoreHorizontal,
  Music2,
  Play,
  RefreshCw,
} from "lucide-react";
import {
  Link,
  useLocation,
  useNavigate,
  useParams,
  useSearchParams,
} from "react-router";

import { CoverImage } from "@/components/music/CoverImage";
import { TrackCommentsView } from "@/components/music/TrackCommentsView";
import { TrackMvView } from "@/components/music/TrackMvView";
import { useProviderCapabilities } from "@/components/music/use-provider-capabilities";
import { SaveToLocalPlaylistDialog } from "@/components/music/LocalPlaylistDialogs";
import { ProviderLogo } from "@/components/music/ProviderLogo";
import { SourceTrackLinksDialog } from "@/components/music/SourceTrackLinksDialog";
import {
  PlaybackErrorNotice,
  TrackAccessNotice,
} from "@/components/music/TrackAccessNotice";
import { useTrackAccess } from "@/components/music/use-track-access";
import { detailPath, trackKey } from "@/components/music/search-model";
import {
  SearchRowsSkeleton,
  VirtualSearchResults,
} from "@/components/music/VirtualSearchResults";
import type { TrackSelectionOptions } from "@/components/music/VirtualSearchResults";
import { Tooltip } from "@/components/framework/Tooltip";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { useI18n, useToast } from "@/composables";
import {
  addTracksToQueue,
  asAppError,
  getAlbum,
  getArtist,
  getLocalCollectionFavorite,
  getPlaylist,
  getQueueSnapshot,
  getTrack,
  playNow,
  setLocalCollectionFavorite,
} from "@/lib/music-api";
import { runPlaybackCommand, usePlayback } from "@/lib/playback-store";
import { MUSIC_UI_EVENTS } from "@/shared/music";
import type {
  AlbumDetail,
  AppError,
  ArtistDetail,
  LocalCollectionItem,
  MusicSource,
  Page,
  PlaylistDetail,
  SearchKind,
  SourceId,
  Track,
} from "@/shared/music";
import { MusicEmptyState, MusicPage } from "./MusicPage";

const DETAIL_PAGE_SIZE = 50;
const DETAIL_CACHE_LIMIT = 16;

type DetailData =
  | { kind: "track"; track: Track }
  | { kind: "artist"; detail: ArtistDetail }
  | { kind: "album"; detail: AlbumDetail }
  | { kind: "playlist"; detail: PlaylistDetail };

interface DetailState {
  key: string;
  data: DetailData | null;
  error: AppError | null;
  loading: boolean;
}

const detailCache = new Map<string, DetailData>();

function cachedDetail(key: string) {
  const value = detailCache.get(key);
  if (value) {
    detailCache.delete(key);
    detailCache.set(key, value);
  }
  return value ?? null;
}

function rememberDetail(key: string, data: DetailData) {
  detailCache.delete(key);
  detailCache.set(key, data);
  if (detailCache.size > DETAIL_CACHE_LIMIT) {
    const oldest = detailCache.keys().next().value;
    if (oldest) detailCache.delete(oldest);
  }
}

async function loadPlaylistCollection(id: SourceId): Promise<DetailData> {
  let page = await getPlaylist(id, {
    page: 1,
    limit: DETAIL_PAGE_SIZE,
  });
  const firstPage = page;
  const tracks = new Map<string, Track>();
  for (const track of page.tracks.items) tracks.set(trackKey(track), track);

  while (page.tracks.hasMore) {
    const nextPageNumber = page.tracks.page + 1;
    const next = await getPlaylist(id, {
      page: nextPageNumber,
      limit: DETAIL_PAGE_SIZE,
    });
    if (
      next.tracks.items.length === 0 ||
      next.tracks.page <= page.tracks.page
    ) {
      break;
    }
    for (const track of next.tracks.items) {
      tracks.set(trackKey(track), track);
    }
    page = next;
  }

  return {
    kind: "playlist",
    detail: {
      playlist: firstPage.playlist,
      tracks: {
        ...firstPage.tracks,
        items: [...tracks.values()],
        page: 1,
        total:
          firstPage.tracks.total ??
          firstPage.playlist.trackCount ??
          tracks.size,
        hasMore: false,
      },
    },
  };
}

function loadDetail(kind: SearchKind, id: SourceId, page: number) {
  const request = { page, limit: DETAIL_PAGE_SIZE };
  switch (kind) {
    case "track":
      return getTrack(id).then((track): DetailData => ({ kind, track }));
    case "artist":
      return getArtist(id, request).then((detail): DetailData => ({
        kind,
        detail,
      }));
    case "album":
      return getAlbum(id, request).then((detail): DetailData => ({
        kind,
        detail,
      }));
    case "playlist":
      return loadPlaylistCollection(id);
  }
}

function useDetail(kind: SearchKind, id: SourceId, page: number) {
  const [revision, setRevision] = useState(0);
  const [state, setState] = useState<DetailState | null>(null);
  const key = `${kind}:${id.source}:${id.nativeId}:${kind === "track" ? 1 : page}`;

  useEffect(() => {
    let active = true;
    const cached = cachedDetail(key);
    setState({ key, data: cached, error: null, loading: true });
    const requestId = { source: id.source, nativeId: id.nativeId };
    void loadDetail(kind, requestId, page)
      .then((data) => {
        if (!active) return;
        rememberDetail(key, data);
        setState({ key, data, error: null, loading: false });
      })
      .catch((reason) => {
        if (!active) return;
        setState({
          key,
          data: cached,
          error: asAppError(reason),
          loading: false,
        });
      });
    return () => {
      active = false;
    };
  }, [id.nativeId, id.source, key, kind, page, revision]);

  const current = state?.key === key ? state : null;
  return {
    data: current?.data ?? cachedDetail(key),
    error: current?.error ?? null,
    loading: current?.loading ?? true,
    retry: () => setRevision((value) => value + 1),
  };
}

function BackButton() {
  const { t } = useI18n();
  const location = useLocation();
  const navigate = useNavigate();
  return (
    <Tooltip content={t("Music.player.back")}>
      <Button
        type="button"
        variant="ghost"
        size="icon"
        className="size-8"
        aria-label={t("Music.player.back")}
        onClick={() => {
          if (location.key === "default") navigate("/");
          else navigate(-1);
        }}
      >
        <ArrowLeft />
      </Button>
    </Tooltip>
  );
}

function DetailError({
  error,
  kind,
  onRetry,
}: {
  error: AppError;
  kind: SearchKind;
  onRetry: () => void;
}) {
  const { t } = useI18n();
  const source = error.provider ? t(`Music.source.${error.provider}`) : "";
  const message =
    error.code === "provider_capability_unsupported" && error.provider
      ? t("Music.detail.capabilityUnsupported")
          .replace("{source}", source)
          .replace("{kind}", t(`Music.search.kind.${kind}`))
      : t("Music.detail.failed");
  return (
    <div
      className="bg-destructive/10 flex items-center gap-3 rounded-lg px-4 py-3 text-sm"
      role="alert"
    >
      <AlertCircle className="text-destructive size-4 shrink-0" />
      <span className="min-w-0 flex-1">{message}</span>
      <code className="text-muted-foreground hidden text-[10px] min-[900px]:inline">
        {error.code}
      </code>
      <Button type="button" variant="outline" size="sm" onClick={onRetry}>
        {t("Music.search.retry")}
      </Button>
    </div>
  );
}

function DetailSummary({
  kind,
  id,
  url,
  children,
  large = false,
}: {
  kind: SearchKind;
  id: SourceId;
  url: string | null;
  children: ReactNode;
  large?: boolean;
}) {
  return (
    <section className="flex min-w-0 flex-wrap items-start gap-5 pb-2">
      <CoverImage
        source={id.source}
        url={url}
        kind={kind}
        className={
          large
            ? "size-36 rounded-md"
            : kind === "artist"
              ? "size-28 rounded-full"
              : "size-28 rounded-md"
        }
      />
      <div className="flex min-w-0 flex-1 basis-60 flex-col gap-3 pt-1">
        {children}
      </div>
    </section>
  );
}

function SourceBadge({ source }: { source: MusicSource }) {
  const { t } = useI18n();
  return (
    <Badge variant="secondary" className="w-fit gap-1.5">
      <ProviderLogo source={source} className="size-3.5" />
      {t(`Music.source.${source}`)}
    </Badge>
  );
}

function TrackDetailView({ track }: { track: Track }) {
  const { t } = useI18n();
  const [playlistOpen, setPlaylistOpen] = useState(false);
  const [matchesOpen, setMatchesOpen] = useState(false);
  const { supports } = useProviderCapabilities();
  const access = useTrackAccess(track);
  const playback = usePlayback();
  const playbackError = playback.error ?? playback.playback.error;
  const trackPlaybackError =
    playback.playback.track?.source === track.id.source &&
    playback.playback.track.nativeId === track.id.nativeId
      ? playbackError
      : null;
  const lossless = track.qualities.some(
    (quality) => quality.level === "lossless" || quality.level === "hi_res"
  );
  const hasQualityInfo = track.qualities.length > 0;
  const vipLabel =
    track.availability === "vip_only"
      ? t("Music.availability.vip_only")
      : track.availability === "unknown"
        ? t("Music.detail.vipUnknown")
        : t("Music.detail.nonVip");
  return (
    <>
      <DetailSummary
        kind="track"
        id={track.id}
        url={track.album?.coverUrl ?? null}
        large
      >
        <div className="text-muted-foreground flex flex-wrap gap-x-2 gap-y-1 text-sm">
          {track.artists.map((artist, index) => (
            <span key={artist.id.nativeId}>
              {index > 0 ? ", " : null}
              <Link
                className="hover:text-foreground focus-visible:ring-ring rounded-sm hover:underline focus-visible:ring-2 focus-visible:outline-none"
                to={detailPath("artist", artist.id)}
              >
                {artist.name}
              </Link>
            </span>
          ))}
        </div>
        {track.album ? (
          <Link
            className="text-muted-foreground hover:text-foreground focus-visible:ring-ring w-fit truncate rounded-sm text-sm hover:underline focus-visible:ring-2 focus-visible:outline-none"
            to={detailPath("album", track.album.id)}
          >
            {track.album.name}
          </Link>
        ) : null}
        <div className="flex flex-wrap items-center gap-2">
          <Badge variant={lossless ? "secondary" : "outline"}>
            {hasQualityInfo
              ? lossless
                ? t("Music.quality.lossless")
                : t("Music.detail.lossy")
              : t("Music.detail.losslessUnknown")}
          </Badge>
          <Badge
            variant={
              track.availability === "vip_only" ? "secondary" : "outline"
            }
          >
            {vipLabel}
          </Badge>
        </div>
        <div className="flex flex-wrap gap-2">
          <Button
            type="button"
            disabled={access?.canAttempt === false}
            onClick={() => void runPlaybackCommand(() => playNow(track))}
          >
            <Play />
            {t("Music.player.play")}
          </Button>
          <Button
            type="button"
            variant="outline"
            onClick={() => setPlaylistOpen(true)}
          >
            <ListPlus />
            {t("Music.localPlaylists.add")}
          </Button>
          <Button
            type="button"
            variant="outline"
            onClick={() => setMatchesOpen(true)}
          >
            <Link2 />
            {t("Music.matches.find")}
          </Button>
        </div>
      </DetailSummary>
      {access ? (
        <TrackAccessNotice
          access={access}
          onFindSources={() => setMatchesOpen(true)}
        />
      ) : null}
      {trackPlaybackError ? (
        <PlaybackErrorNotice
          track={track}
          error={trackPlaybackError}
          onRetry={() => runPlaybackCommand(() => playNow(track))}
          onFindSources={() => setMatchesOpen(true)}
        />
      ) : null}
      <SaveToLocalPlaylistDialog
        open={playlistOpen}
        onOpenChange={setPlaylistOpen}
        tracks={[track]}
      />
      <SourceTrackLinksDialog
        track={track}
        open={matchesOpen}
        onOpenChange={setMatchesOpen}
      />
      <section className="min-w-0" aria-labelledby="track-introduction">
        <h2
          id="track-introduction"
          className="text-base font-semibold tracking-normal"
        >
          {t("Music.detail.introduction")}
        </h2>
        <p className="text-muted-foreground mt-3 max-w-3xl text-sm leading-7 whitespace-pre-wrap">
          {track.introduction ?? t("Music.detail.introductionEmpty")}
        </p>
      </section>
      {supports(track.id.source, "comments") ? (
        <TrackCommentsView
          key={`${track.id.source}:${track.id.nativeId}`}
          trackId={track.id}
        />
      ) : null}
      {supports(track.id.source, "mv") ? (
        <TrackMvView trackId={track.id} />
      ) : null}
    </>
  );
}

function TracksSection({
  tracks,
  loading,
  onPageChange,
  actions,
  selection,
}: {
  tracks: Page<Track>;
  loading: boolean;
  onPageChange: (page: number) => void;
  actions?: ReactNode;
  selection?: TrackSelectionOptions;
}) {
  const { t } = useI18n();
  return (
    <section className="flex flex-col gap-3" aria-busy={loading}>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h2 className="text-sm font-medium">
          {t("Music.search.kind.track")}
          <span className="text-muted-foreground ml-2 text-xs font-normal">
            {t("Music.search.trackCount").replace(
              "{count}",
              String(tracks.total ?? tracks.items.length)
            )}
          </span>
        </h2>
        <div className="flex flex-wrap items-center gap-2">
          {actions}
          <span className="text-muted-foreground text-xs tabular-nums">
            {t("Music.search.page").replace("{page}", String(tracks.page))}
          </span>
          <Tooltip content={t("Music.search.previousPage")}>
            <Button
              type="button"
              variant="outline"
              size="icon"
              className="size-8"
              aria-label={t("Music.search.previousPage")}
              disabled={tracks.page <= 1 || loading}
              onClick={() => onPageChange(tracks.page - 1)}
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
              disabled={!tracks.hasMore || loading}
              onClick={() => onPageChange(tracks.page + 1)}
            >
              <ChevronRight />
            </Button>
          </Tooltip>
        </div>
      </div>
      {tracks.items.length > 0 ? (
        <VirtualSearchResults
          rows={tracks.items.map((item) => ({ kind: "track", item }))}
          selection={selection}
        />
      ) : (
        <MusicEmptyState icon={Music2} title={t("Music.detail.noTracks")} />
      )}
    </section>
  );
}

type QueuePlacement = "next" | "end";

async function queuePlaylistTracks(tracks: Track[], placement: QueuePlacement) {
  if (tracks.length === 0) return;
  if (placement === "end") {
    await addTracksToQueue(tracks);
    return;
  }

  const snapshot = await getQueueSnapshot();
  const start =
    snapshot.currentIndex === null
      ? snapshot.items.length
      : snapshot.currentIndex + 1;
  await addTracksToQueue(tracks, start);
}

async function playTrackCollection(tracks: Track[]) {
  if (tracks.length === 0) return;
  await playNow(tracks[0]);
  if (tracks.length === 1) return;

  const snapshot = await getQueueSnapshot();
  const start =
    snapshot.currentIndex === null
      ? snapshot.items.length
      : snapshot.currentIndex + 1;
  await addTracksToQueue(tracks.slice(1), start);
}

async function loadCompleteCollectionTracks(
  kind: "album" | "artist",
  id: SourceId
) {
  const tracks = new Map<string, Track>();
  let pageNumber = 1;

  while (true) {
    const detail =
      kind === "album"
        ? await getAlbum(id, { page: pageNumber, limit: DETAIL_PAGE_SIZE })
        : await getArtist(id, { page: pageNumber, limit: DETAIL_PAGE_SIZE });
    for (const track of detail.tracks.items) {
      tracks.set(trackKey(track), track);
    }
    if (!detail.tracks.hasMore) break;
    const nextPage = detail.tracks.page + 1;
    if (nextPage <= pageNumber) break;
    pageNumber = nextPage;
  }

  return [...tracks.values()];
}

function CollectionActions({ item }: { item: LocalCollectionItem }) {
  const { t } = useI18n();
  const toast = useToast({ duration: 2500 });
  const [favorite, setFavorite] = useState(false);
  const [favoriteLoading, setFavoriteLoading] = useState(true);
  const [playingAll, setPlayingAll] = useState(false);
  const kind = item.kind;
  const id = item.kind === "album" ? item.album.id : item.artist.id;
  const source = id.source;
  const nativeId = id.nativeId;

  useEffect(() => {
    let active = true;
    setFavorite(false);
    setFavoriteLoading(true);
    void getLocalCollectionFavorite(kind, { source, nativeId })
      .then((value) => {
        if (active) setFavorite(value);
      })
      .catch(() => undefined)
      .finally(() => {
        if (active) setFavoriteLoading(false);
      });
    return () => {
      active = false;
    };
  }, [kind, nativeId, source]);

  const toggleFavorite = async () => {
    if (favoriteLoading) return;
    setFavoriteLoading(true);
    try {
      const next = await setLocalCollectionFavorite(item, !favorite);
      setFavorite(next);
      window.dispatchEvent(
        new Event(MUSIC_UI_EVENTS.collectionFavoritesChanged)
      );
      toast.success(
        next ? "Music.detail.favoriteAdded" : "Music.detail.favoriteRemoved"
      );
    } catch (reason) {
      toast.error("Music.detail.actionFailed", {
        description: asAppError(reason).code,
      });
    } finally {
      setFavoriteLoading(false);
    }
  };

  const playAll = async () => {
    if (playingAll) return;
    setPlayingAll(true);
    try {
      const tracks = await loadCompleteCollectionTracks(kind, id);
      if (tracks.length === 0) {
        toast.error("Music.detail.noTracks");
        return;
      }
      await playTrackCollection(tracks);
      toast.success("Music.detail.playAllStarted");
    } catch (reason) {
      toast.error("Music.detail.actionFailed", {
        description: asAppError(reason).code,
      });
    } finally {
      setPlayingAll(false);
    }
  };

  return (
    <div className="flex flex-wrap gap-2">
      <Button
        type="button"
        size="sm"
        disabled={playingAll}
        aria-busy={playingAll}
        onClick={() => void playAll()}
      >
        {playingAll ? <LoaderCircle className="animate-spin" /> : <Play />}
        {t("Music.detail.playAll")}
      </Button>
      <Button
        type="button"
        size="sm"
        variant={favorite ? "secondary" : "outline"}
        aria-pressed={favorite}
        aria-busy={favoriteLoading}
        disabled={favoriteLoading}
        onClick={() => void toggleFavorite()}
      >
        {favoriteLoading ? (
          <LoaderCircle className="animate-spin" />
        ) : (
          <Heart className={favorite ? "fill-current" : undefined} />
        )}
        {t(favorite ? "Music.detail.favorited" : "Music.detail.favorite")}
      </Button>
    </div>
  );
}

function PlaylistTracksSection({
  playlistId,
  tracks,
  loading,
  onRefresh,
}: {
  playlistId: SourceId;
  tracks: Page<Track>;
  loading: boolean;
  onRefresh: () => void;
}) {
  const { t } = useI18n();
  const toast = useToast({ duration: 2500 });
  const [page, setPage] = useState(1);
  const [selectionMode, setSelectionMode] = useState(false);
  const [selected, setSelected] = useState<Map<string, Track>>(() => new Map());
  const [busy, setBusy] = useState(false);
  const [playlistOpen, setPlaylistOpen] = useState(false);
  const [saveTracks, setSaveTracks] = useState<Track[]>([]);
  const selectedTracks = [...selected.values()];
  const pageSize = tracks.limit > 0 ? tracks.limit : DETAIL_PAGE_SIZE;
  const pageCount = Math.max(1, Math.ceil(tracks.items.length / pageSize));
  const currentPage = Math.min(Math.max(1, page), pageCount);
  const pageStart = (currentPage - 1) * pageSize;
  const pageItems = tracks.items.slice(pageStart, pageStart + pageSize);
  const currentPageTracks: Page<Track> = {
    ...tracks,
    items: pageItems,
    page: currentPage,
    hasMore: currentPage < pageCount,
  };
  const allCurrentSelected =
    currentPageTracks.items.length > 0 &&
    currentPageTracks.items.every((track) => selected.has(trackKey(track)));

  useEffect(() => {
    setSelectionMode(false);
    setSelected(new Map());
    setPage(1);
  }, [playlistId.nativeId, playlistId.source]);

  useEffect(() => {
    setPage((current) => Math.min(current, pageCount));
  }, [pageCount]);

  const toggleTrack = (track: Track) => {
    const key = trackKey(track);
    setSelected((current) => {
      const next = new Map(current);
      if (next.has(key)) next.delete(key);
      else next.set(key, track);
      return next;
    });
  };

  const toggleCurrentPage = () => {
    setSelected((current) => {
      const next = new Map(current);
      for (const track of currentPageTracks.items) {
        const key = trackKey(track);
        if (allCurrentSelected) next.delete(key);
        else next.set(key, track);
      }
      return next;
    });
  };

  const invertCurrentPage = () => {
    setSelected((current) => {
      const next = new Map(current);
      for (const track of currentPageTracks.items) {
        const key = trackKey(track);
        if (next.has(key)) next.delete(key);
        else next.set(key, track);
      }
      return next;
    });
  };

  const execute = async (
    action: () => Promise<void>,
    successMessage: string
  ) => {
    if (busy) return;
    setBusy(true);
    try {
      await action();
      toast.success(successMessage);
      setSelected(new Map());
    } catch (reason) {
      toast.error("Music.playlist.actionFailed", {
        description: asAppError(reason).code,
      });
    } finally {
      setBusy(false);
    }
  };

  const openSaveAll = () => {
    setSaveTracks(tracks.items);
    setPlaylistOpen(true);
  };

  const selectionOptions: TrackSelectionOptions = {
    selectionMode,
    selectedKeys: new Set(selected.keys()),
    onToggleSelection: toggleTrack,
  };
  const headerActions = (
    <>
      <Button
        type="button"
        size="sm"
        disabled={loading || busy || tracks.items.length === 0}
        onClick={() =>
          void execute(async () => {
            await playTrackCollection(tracks.items);
          }, "Music.playlist.started")
        }
      >
        <Play />
        {t("Music.playlist.play")}
      </Button>
      <Button
        type="button"
        size="sm"
        variant={selectionMode ? "secondary" : "outline"}
        aria-pressed={selectionMode}
        disabled={loading || tracks.items.length === 0}
        onClick={() => {
          setSelectionMode((value) => !value);
          setSelected(new Map());
        }}
      >
        <ListChecks />
        {t("Music.playlist.select")}
      </Button>
      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button
            type="button"
            size="icon"
            variant="outline"
            className="size-8"
            aria-label={t("Music.playlist.more")}
            title={t("Music.playlist.more")}
            disabled={loading || busy}
          >
            <MoreHorizontal />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="end">
          <DropdownMenuItem
            disabled={tracks.items.length === 0}
            onSelect={() =>
              void execute(async () => {
                await queuePlaylistTracks(tracks.items, "next");
              }, "Music.playlist.playNextQueued")
            }
          >
            <ListStart />
            {t("Music.playlist.playNext")}
          </DropdownMenuItem>
          <DropdownMenuItem
            disabled={tracks.items.length === 0}
            onSelect={() =>
              void execute(async () => {
                await queuePlaylistTracks(tracks.items, "end");
              }, "Music.playlist.queued")
            }
          >
            <ListEnd />
            {t("Music.playlist.addToQueue")}
          </DropdownMenuItem>
          <DropdownMenuItem
            disabled={tracks.items.length === 0}
            onSelect={openSaveAll}
          >
            <ListMusic />
            {t("Music.playlist.saveLocal")}
          </DropdownMenuItem>
          <DropdownMenuSeparator />
          <DropdownMenuItem onSelect={onRefresh}>
            <RefreshCw />
            {t("Music.library.refresh")}
          </DropdownMenuItem>
        </DropdownMenuContent>
      </DropdownMenu>
    </>
  );

  return (
    <div className="flex flex-col gap-3">
      {selectionMode ? (
        <div className="bg-muted/30 flex flex-wrap items-center gap-2 rounded-md px-3 py-2">
          <span className="text-muted-foreground mr-1 text-xs tabular-nums">
            {t("Music.playlist.selected").replace(
              "{count}",
              String(selected.size)
            )}
          </span>
          <Button
            type="button"
            size="sm"
            variant="outline"
            disabled={loading || currentPageTracks.items.length === 0}
            onClick={toggleCurrentPage}
          >
            <CheckCheck />
            {t(
              allCurrentSelected
                ? "Music.playlist.deselectPage"
                : "Music.playlist.selectPage"
            )}
          </Button>
          <Button
            type="button"
            size="sm"
            variant="outline"
            disabled={loading || currentPageTracks.items.length === 0}
            onClick={invertCurrentPage}
          >
            <ListX />
            {t("Music.playlist.invertPage")}
          </Button>
          <Button
            type="button"
            size="sm"
            variant="outline"
            disabled={selected.size === 0 || busy}
            onClick={() =>
              void execute(
                () => queuePlaylistTracks(selectedTracks, "next"),
                "Music.playlist.playNextQueued"
              )
            }
          >
            <ListStart />
            {t("Music.playlist.addSelectedNext")}
          </Button>
          <Button
            type="button"
            size="sm"
            variant="outline"
            disabled={selected.size === 0 || busy}
            onClick={() =>
              void execute(
                () => queuePlaylistTracks(selectedTracks, "end"),
                "Music.playlist.queued"
              )
            }
          >
            <ListPlus />
            {t("Music.playlist.addSelectedQueue")}
          </Button>
          <Button
            type="button"
            size="sm"
            variant="outline"
            disabled={selected.size === 0 || busy}
            onClick={() => {
              setSaveTracks(selectedTracks);
              setPlaylistOpen(true);
            }}
          >
            <ListMusic />
            {t("Music.playlist.saveLocal")}
          </Button>
          <Button
            type="button"
            size="sm"
            variant="ghost"
            className="ml-auto"
            onClick={() => {
              setSelectionMode(false);
              setSelected(new Map());
            }}
          >
            {t("Music.playlist.cancelSelection")}
          </Button>
        </div>
      ) : null}
      <TracksSection
        tracks={currentPageTracks}
        loading={loading}
        onPageChange={setPage}
        actions={headerActions}
        selection={selectionOptions}
      />
      <SaveToLocalPlaylistDialog
        open={playlistOpen}
        onOpenChange={(open) => {
          setPlaylistOpen(open);
          if (!open) setSaveTracks([]);
        }}
        tracks={saveTracks}
        onSaved={() => setSelected(new Map())}
      />
    </div>
  );
}

function DetailContent({
  kind,
  id,
  page,
  onPageChange,
}: {
  kind: SearchKind;
  id: SourceId;
  page: number;
  onPageChange: (page: number) => void;
}) {
  const { t } = useI18n();
  const detailPage = kind === "playlist" ? 1 : page;
  const { data, error, loading, retry } = useDetail(kind, id, detailPage);
  const title = data
    ? data.kind === "track"
      ? data.track.title
      : data.kind === "artist"
        ? data.detail.artist.name
        : data.kind === "album"
          ? data.detail.album.name
          : data.detail.playlist.name
    : t(`Music.search.kind.${kind}`);

  return (
    <MusicPage
      title={title}
      leading={<BackButton />}
      actions={
        loading ? (
          <LoaderCircle
            className="text-muted-foreground size-4 animate-spin"
            aria-label={t("Music.detail.loading")}
          />
        ) : null
      }
    >
      {error ? <DetailError error={error} kind={kind} onRetry={retry} /> : null}
      {!data && loading ? (
        <>
          <div className="flex animate-pulse items-center gap-5 pb-2">
            <div className="bg-muted size-28 rounded-md" />
            <div className="flex-1">
              <div className="bg-muted h-3.5 w-2/5 rounded" />
              <div className="bg-muted mt-3 h-3 w-3/5 rounded" />
            </div>
          </div>
          <SearchRowsSkeleton />
        </>
      ) : null}
      {data?.kind === "track" ? <TrackDetailView track={data.track} /> : null}
      {data?.kind === "artist" ? (
        <>
          <DetailSummary
            kind="artist"
            id={data.detail.artist.id}
            url={data.detail.artist.avatarUrl}
          >
            <SourceBadge source={data.detail.artist.id.source} />
            <CollectionActions
              item={{ kind: "artist", artist: data.detail.artist }}
            />
            {data.detail.artist.biography ? (
              <p className="text-muted-foreground max-w-3xl text-sm leading-6 whitespace-pre-wrap">
                {data.detail.artist.biography}
              </p>
            ) : null}
          </DetailSummary>
          <TracksSection
            tracks={data.detail.tracks}
            loading={loading}
            onPageChange={onPageChange}
          />
        </>
      ) : null}
      {data?.kind === "album" ? (
        <>
          <DetailSummary
            kind="album"
            id={data.detail.album.id}
            url={data.detail.album.coverUrl}
          >
            <SourceBadge source={data.detail.album.id.source} />
            <div className="text-muted-foreground flex flex-wrap gap-3 text-sm">
              {data.detail.album.releaseDate ? (
                <span>{data.detail.album.releaseDate}</span>
              ) : null}
              {data.detail.album.trackCount != null ? (
                <span>
                  {t("Music.search.trackCount").replace(
                    "{count}",
                    String(data.detail.album.trackCount)
                  )}
                </span>
              ) : null}
            </div>
            <CollectionActions
              item={{ kind: "album", album: data.detail.album }}
            />
          </DetailSummary>
          <TracksSection
            tracks={data.detail.tracks}
            loading={loading}
            onPageChange={onPageChange}
          />
        </>
      ) : null}
      {data?.kind === "playlist" ? (
        <>
          <DetailSummary
            kind="playlist"
            id={data.detail.playlist.id}
            url={data.detail.playlist.coverUrl}
          >
            <SourceBadge source={data.detail.playlist.id.source} />
            <div className="text-muted-foreground flex flex-wrap gap-3 text-sm">
              {data.detail.playlist.ownerName ? (
                <span>{data.detail.playlist.ownerName}</span>
              ) : null}
              {data.detail.playlist.trackCount != null ? (
                <span>
                  {t("Music.search.trackCount").replace(
                    "{count}",
                    String(data.detail.playlist.trackCount)
                  )}
                </span>
              ) : null}
            </div>
          </DetailSummary>
          <PlaylistTracksSection
            playlistId={data.detail.playlist.id}
            tracks={data.detail.tracks}
            loading={loading}
            onRefresh={retry}
          />
        </>
      ) : null}
    </MusicPage>
  );
}

export default function MusicDetail({ kind }: { kind: SearchKind }) {
  const { t } = useI18n();
  const params = useParams();
  const [searchParams, setSearchParams] = useSearchParams();
  const source = params.source;
  const nativeId = params.nativeId ?? "";
  const validSource = source === "netease" || source === "qq";
  const validId = /^[A-Za-z0-9_-]{1,128}$/.test(nativeId);
  const rawPage = Number(searchParams.get("page") ?? "1");
  const page = Number.isSafeInteger(rawPage) && rawPage > 0 ? rawPage : 1;

  if (!validSource || !validId) {
    return (
      <MusicPage
        title={t(`Music.search.kind.${kind}`)}
        leading={<BackButton />}
      >
        <MusicEmptyState icon={AlertCircle} title={t("Music.detail.invalid")} />
      </MusicPage>
    );
  }

  const id: SourceId = { source, nativeId };
  return (
    <DetailContent
      kind={kind}
      id={id}
      page={page}
      onPageChange={(nextPage) => {
        const next = new URLSearchParams(searchParams);
        if (nextPage <= 1) next.delete("page");
        else next.set("page", String(nextPage));
        setSearchParams(next);
      }}
    />
  );
}
