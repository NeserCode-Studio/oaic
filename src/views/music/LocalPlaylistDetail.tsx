import { useEffect, useState } from "react";
import {
  AlertCircle,
  ArrowDown,
  ArrowLeft,
  ArrowUp,
  ListMusic,
  Pencil,
  Play,
  RefreshCw,
  Trash2,
  X,
} from "lucide-react";
import { useNavigate, useParams, useSearchParams } from "react-router";

import { LocalPlaylistNameDialog } from "@/components/music/LocalPlaylistDialogs";
import { CoverImage } from "@/components/music/CoverImage";
import { ProviderLogo } from "@/components/music/ProviderLogo";
import { TrackContextMenu } from "@/components/music/TrackContextMenu";
import { detailPath, formatDuration } from "@/components/music/search-model";
import { SearchRowsSkeleton } from "@/components/music/VirtualSearchResults";
import { LibraryPagination } from "@/components/music/UserLibraryControls";
import { Tooltip } from "@/components/framework/Tooltip";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { useI18n, useToast } from "@/composables";
import {
  asAppError,
  deleteLocalPlaylist,
  getLocalPlaylist,
  playNow,
  removeLocalPlaylistTrack,
  renameLocalPlaylist,
  reorderLocalPlaylistTrack,
} from "@/lib/music-api";
import { runPlaybackCommand } from "@/lib/playback-store";
import type { AppError, LocalPlaylistDetail } from "@/shared/music";
import { MusicEmptyState, MusicPage } from "./MusicPage";

const PAGE_SIZE = 50;

export default function MusicLocalPlaylistDetail() {
  const { t } = useI18n();
  const toast = useToast({ duration: 2500 });
  const navigate = useNavigate();
  const params = useParams();
  const [searchParams, setSearchParams] = useSearchParams();
  const playlistId = params.playlistId ?? "";
  const validId = /^[A-Za-z0-9_-]{1,80}$/.test(playlistId);
  const rawPage = Number(searchParams.get("page") ?? "1");
  const page = Number.isSafeInteger(rawPage) && rawPage > 0 ? rawPage : 1;
  const [revision, setRevision] = useState(0);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<AppError | null>(null);
  const [data, setData] = useState<LocalPlaylistDetail | null>(null);
  const [renameOpen, setRenameOpen] = useState(false);
  const [deleteOpen, setDeleteOpen] = useState(false);
  const [busy, setBusy] = useState(false);

  const refresh = () => setRevision((value) => value + 1);

  useEffect(() => {
    if (!validId) return;
    let active = true;
    setLoading(true);
    setError(null);
    void getLocalPlaylist(playlistId, { page, limit: PAGE_SIZE })
      .then((result) => {
        if (active) setData(result);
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
  }, [page, playlistId, revision, validId]);

  function changePage(nextPage: number) {
    const next = new URLSearchParams(searchParams);
    if (nextPage <= 1) next.delete("page");
    else next.set("page", String(nextPage));
    setSearchParams(next);
  }

  async function mutate(operation: () => Promise<unknown>) {
    if (busy) return;
    setBusy(true);
    try {
      await operation();
      refresh();
    } catch (reason) {
      toast.error("Music.localPlaylists.failed", {
        description: asAppError(reason).code,
      });
    } finally {
      setBusy(false);
    }
  }

  async function removePlaylist() {
    if (busy) return;
    setBusy(true);
    try {
      await deleteLocalPlaylist(playlistId);
      setDeleteOpen(false);
      toast.success("Music.localPlaylists.deleted");
      navigate("/playlists", { replace: true });
    } catch (reason) {
      toast.error("Music.localPlaylists.failed", {
        description: asAppError(reason).code,
      });
    } finally {
      setBusy(false);
    }
  }

  return (
    <MusicPage
      title={data?.playlist.name ?? t("Music.localPlaylists.local")}
      leading={
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className="size-8"
          aria-label={t("Music.player.back")}
          onClick={() => navigate("/playlists")}
        >
          <ArrowLeft />
        </Button>
      }
      actions={
        <div className="flex items-center gap-2">
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={!data || busy}
            onClick={() => setRenameOpen(true)}
          >
            <Pencil />
            {t("Music.localPlaylists.rename")}
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="icon"
            aria-label={t("Music.library.refresh")}
            title={t("Music.library.refresh")}
            disabled={busy}
            onClick={refresh}
          >
            <RefreshCw className={loading ? "animate-spin" : undefined} />
          </Button>
          <Button
            type="button"
            variant="ghost"
            size="icon"
            className="text-destructive"
            aria-label={t("Music.localPlaylists.delete")}
            title={t("Music.localPlaylists.delete")}
            disabled={!data || busy}
            onClick={() => setDeleteOpen(true)}
          >
            <Trash2 />
          </Button>
        </div>
      }
    >
      {!validId ? (
        <MusicEmptyState icon={AlertCircle} title={t("Music.detail.invalid")} />
      ) : null}
      {validId && loading && !data ? <SearchRowsSkeleton /> : null}
      {error ? (
        <div className="flex min-h-48 flex-col items-center justify-center gap-3 border-y text-center">
          <AlertCircle className="text-muted-foreground size-7" />
          <p className="text-muted-foreground text-sm">
            {t("Music.localPlaylists.failed")}
          </p>
          <code className="text-muted-foreground text-xs">{error.code}</code>
          <Button type="button" variant="outline" size="sm" onClick={refresh}>
            <RefreshCw />
            {t("Music.search.retry")}
          </Button>
        </div>
      ) : null}
      {data ? (
        <>
          <section className="flex items-center gap-4 border-b pb-6">
            <span className="bg-muted text-muted-foreground flex size-24 shrink-0 items-center justify-center rounded-md">
              <ListMusic className="size-8" />
            </span>
            <div className="text-muted-foreground flex min-w-0 flex-col gap-2 text-xs">
              <Badge variant="secondary" className="w-fit">
                {t("Music.localPlaylists.local")}
              </Badge>
              <span>
                {t("Music.search.trackCount").replace(
                  "{count}",
                  String(data.playlist.trackCount)
                )}
              </span>
              <span>
                {t("Music.localPlaylists.updated").replace(
                  "{time}",
                  new Date(data.playlist.updatedAtMs).toLocaleString()
                )}
              </span>
            </div>
          </section>
          <div aria-busy={loading || busy}>
            {data.tracks.items.length ? (
              <div role="list" aria-label={data.playlist.name}>
                {data.tracks.items.map((track, index) => {
                  const absoluteIndex = (page - 1) * PAGE_SIZE + index;
                  return (
                    <TrackContextMenu
                      key={`${track.id.source}:${track.id.nativeId}`}
                      track={track}
                    >
                      <div
                        key={`${track.id.source}:${track.id.nativeId}`}
                        role="listitem"
                        className="group flex h-[72px] min-w-0 items-center gap-3 border-b px-3"
                      >
                        <CoverImage
                          source={track.id.source}
                          url={track.album?.coverUrl ?? null}
                          kind="track"
                          className="size-11 rounded-md"
                        />
                        <button
                          type="button"
                          title={track.title}
                          aria-label={`${track.title} - ${track.artists
                            .map((artist) => artist.name)
                            .join(", ")}`}
                          className="focus-visible:ring-ring min-w-0 flex-1 rounded-sm text-left focus-visible:ring-2 focus-visible:outline-none"
                          onClick={() =>
                            navigate(detailPath("track", track.id))
                          }
                        >
                          <span className="flex min-w-0 items-center gap-2">
                            <span className="truncate text-sm font-medium">
                              {track.title}
                            </span>
                            {!["available", "unknown"].includes(
                              track.availability
                            ) ? (
                              <Badge
                                variant="outline"
                                className="shrink-0 px-1.5 text-[10px]"
                              >
                                {t(`Music.availability.${track.availability}`)}
                              </Badge>
                            ) : null}
                          </span>
                          <span
                            className="text-muted-foreground mt-1 block truncate text-xs"
                            title={track.artists
                              .map((artist) => artist.name)
                              .join(", ")}
                          >
                            {track.artists
                              .map((artist) => artist.name)
                              .join(", ")}
                          </span>
                        </button>
                        <span className="text-muted-foreground hidden text-xs tabular-nums sm:inline">
                          {formatDuration(track.durationMs)}
                        </span>
                        <ProviderLogo
                          source={track.id.source}
                          className="size-4 shrink-0"
                        />
                        <div className="flex shrink-0 items-center">
                          <Tooltip content={t("Music.player.play")}>
                            <Button
                              type="button"
                              variant="ghost"
                              size="icon"
                              className="size-7"
                              aria-label={t("Music.player.play")}
                              onClick={() =>
                                void runPlaybackCommand(() => playNow(track))
                              }
                            >
                              <Play />
                            </Button>
                          </Tooltip>
                          <Tooltip content={t("Music.queue.moveUp")}>
                            <Button
                              type="button"
                              variant="ghost"
                              size="icon"
                              className="size-7"
                              aria-label={t("Music.queue.moveUp")}
                              disabled={busy || absoluteIndex === 0}
                              onClick={() =>
                                void mutate(() =>
                                  reorderLocalPlaylistTrack(
                                    playlistId,
                                    track.id,
                                    absoluteIndex - 1
                                  )
                                )
                              }
                            >
                              <ArrowUp />
                            </Button>
                          </Tooltip>
                          <Tooltip content={t("Music.queue.moveDown")}>
                            <Button
                              type="button"
                              variant="ghost"
                              size="icon"
                              className="size-7"
                              aria-label={t("Music.queue.moveDown")}
                              disabled={
                                busy ||
                                absoluteIndex >=
                                  (data.tracks.total ??
                                    data.tracks.items.length) -
                                    1
                              }
                              onClick={() =>
                                void mutate(() =>
                                  reorderLocalPlaylistTrack(
                                    playlistId,
                                    track.id,
                                    absoluteIndex + 1
                                  )
                                )
                              }
                            >
                              <ArrowDown />
                            </Button>
                          </Tooltip>
                          <Tooltip
                            content={t("Music.localPlaylists.removeTrack")}
                          >
                            <Button
                              type="button"
                              variant="ghost"
                              size="icon"
                              className="size-7"
                              aria-label={t("Music.localPlaylists.removeTrack")}
                              disabled={busy}
                              onClick={() => {
                                if (
                                  data.tracks.items.length === 1 &&
                                  page > 1
                                ) {
                                  changePage(page - 1);
                                }
                                void mutate(() =>
                                  removeLocalPlaylistTrack(playlistId, track.id)
                                );
                              }}
                            >
                              <X />
                            </Button>
                          </Tooltip>
                        </div>
                      </div>
                    </TrackContextMenu>
                  );
                })}
              </div>
            ) : (
              <MusicEmptyState
                icon={ListMusic}
                title={t("Music.localPlaylists.emptyTracks")}
              />
            )}
          </div>
          <LibraryPagination
            page={page}
            hasMore={data.tracks.hasMore}
            disabled={loading || busy}
            onChange={changePage}
          />
        </>
      ) : null}
      <LocalPlaylistNameDialog
        open={renameOpen}
        onOpenChange={setRenameOpen}
        title={t("Music.localPlaylists.rename")}
        initialName={data?.playlist.name}
        onSubmit={async (name) => {
          await renameLocalPlaylist(playlistId, name);
          refresh();
        }}
      />
      <AlertDialog
        open={deleteOpen}
        onOpenChange={(open) => {
          if (!busy) setDeleteOpen(open);
        }}
      >
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>
              {t("Music.localPlaylists.deleteTitle")}
            </AlertDialogTitle>
            <AlertDialogDescription>
              {t("Music.localPlaylists.deleteDescription").replace(
                "{name}",
                data?.playlist.name ?? ""
              )}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel disabled={busy}>
              {t("Music.localPlaylists.cancel")}
            </AlertDialogCancel>
            <AlertDialogAction
              className="bg-destructive hover:bg-destructive/90 text-destructive-foreground"
              disabled={busy}
              onClick={(event) => {
                event.preventDefault();
                void removePlaylist();
              }}
            >
              {t("Music.localPlaylists.delete")}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </MusicPage>
  );
}
