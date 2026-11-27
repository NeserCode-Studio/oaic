import { useEffect, useState, type ReactNode } from "react";
import {
  AlertCircle,
  ArrowLeft,
  ChevronLeft,
  ChevronRight,
  Link2,
  ListPlus,
  LoaderCircle,
  Music2,
  Play,
} from "lucide-react";
import {
  Link,
  useLocation,
  useNavigate,
  useParams,
  useSearchParams,
} from "react-router";

import { CoverImage } from "@/components/music/CoverImage";
import { LyricsView } from "@/components/music/LyricsView";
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
import { detailPath, formatDuration } from "@/components/music/search-model";
import {
  SearchRowsSkeleton,
  VirtualSearchResults,
} from "@/components/music/VirtualSearchResults";
import { Tooltip } from "@/components/framework/Tooltip";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { useI18n } from "@/composables";
import {
  asAppError,
  getAlbum,
  getArtist,
  getPlaylist,
  getTrack,
  playNow,
} from "@/lib/music-api";
import { runPlaybackCommand, usePlayback } from "@/lib/playback-store";
import type {
  AlbumDetail,
  AppError,
  ArtistDetail,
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
      return getPlaylist(id, request).then((detail): DetailData => ({
        kind,
        detail,
      }));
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
      className="border-destructive/30 bg-destructive/5 flex items-center gap-3 border-y px-3 py-3 text-sm"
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
    <section className="flex min-w-0 flex-wrap items-start gap-5 border-b pb-6">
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
          <SourceBadge source={track.id.source} />
          <Badge variant="outline">{formatDuration(track.durationMs)}</Badge>
          <Badge variant="outline">
            {t(`Music.availability.${track.availability}`)}
          </Badge>
          {track.qualities.map((quality, index) => (
            <Badge
              key={`${quality.level}-${quality.bitrateKbps}-${index}`}
              variant="outline"
            >
              {t(`Music.quality.${quality.level}`)}
              {quality.bitrateKbps ? ` ${quality.bitrateKbps}kbps` : ""}
            </Badge>
          ))}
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
      {supports(track.id.source, "comments") ? (
        <TrackCommentsView trackId={track.id} />
      ) : null}
      {supports(track.id.source, "mv") ? (
        <TrackMvView trackId={track.id} />
      ) : null}
      <LyricsView trackId={track.id} />
    </>
  );
}

function TracksSection({
  tracks,
  loading,
  onPageChange,
}: {
  tracks: Page<Track>;
  loading: boolean;
  onPageChange: (page: number) => void;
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
        <div className="flex items-center gap-2">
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
        />
      ) : (
        <MusicEmptyState icon={Music2} title={t("Music.detail.noTracks")} />
      )}
    </section>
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
  const { data, error, loading, retry } = useDetail(kind, id, page);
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
          <div className="flex animate-pulse items-center gap-5 border-b pb-6">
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
          <TracksSection
            tracks={data.detail.tracks}
            loading={loading}
            onPageChange={onPageChange}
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
