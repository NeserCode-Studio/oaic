import { useEffect, useRef, useState, type ChangeEvent } from "react";
import {
  AlertCircle,
  Cloud,
  Download,
  HardDrive,
  Heart,
  ListMusic,
  Plus,
  RefreshCw,
  Upload,
} from "lucide-react";
import { useNavigate } from "react-router";

import { CoverImage } from "@/components/music/CoverImage";
import { LocalPlaylistNameDialog } from "@/components/music/LocalPlaylistDialogs";
import { Tooltip } from "@/components/framework/Tooltip";
import { detailPath } from "@/components/music/search-model";
import {
  LibraryError,
  LibraryPagination,
  LibrarySnapshotNotice,
  LibrarySourceSelector,
} from "@/components/music/UserLibraryControls";
import { SearchRowsSkeleton } from "@/components/music/VirtualSearchResults";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { ToggleGroup, ToggleGroupItem } from "@/components/ui/toggle-group";
import { useI18n, useToast } from "@/composables";
import {
  asAppError,
  createLocalPlaylist,
  exportLibraryJson,
  getNeteaseAccountStatus,
  getUserPlaylists,
  importLibraryJson,
  listLocalPlaylists,
} from "@/lib/music-api";
import {
  MUSIC_UI_EVENTS,
  type AppError,
  type LibrarySnapshot,
  type LocalPlaylist,
  type MusicSource,
  type UserPlaylists,
} from "@/shared/music";
import { MusicEmptyState, MusicPage } from "./MusicPage";

const PAGE_SIZE = 20;
const MAX_LIBRARY_IMPORT_BYTES = 64 * 1024 * 1024;

function CloudPlaylists({
  source,
  revision,
}: {
  source: MusicSource;
  revision: number;
}) {
  const { t } = useI18n();
  const navigate = useNavigate();
  const [page, setPage] = useState(1);
  const [retry, setRetry] = useState(0);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<AppError | null>(null);
  const [data, setData] = useState<LibrarySnapshot<UserPlaylists> | null>(null);

  useEffect(() => {
    let active = true;
    setLoading(true);
    setError(null);
    setData(null);
    getUserPlaylists(source, { page, limit: PAGE_SIZE })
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
  }, [page, retry, revision, source]);

  useEffect(() => setPage(1), [source]);

  return (
    <>
      {data ? (
        <LibrarySnapshotNotice
          stale={data.stale}
          syncedAtMs={data.syncedAtMs}
        />
      ) : null}
      <div aria-busy={loading}>
        {loading ? <SearchRowsSkeleton /> : null}
        {!loading && error ? (
          <LibraryError
            error={error}
            source={source}
            onRetry={() => setRetry((value) => value + 1)}
          />
        ) : null}
        {!loading && !error && data ? (
          data.data.playlists.items.length ? (
            <div
              className="grid grid-cols-2 gap-4 sm:grid-cols-3 xl:grid-cols-5"
              role="list"
            >
              {data.data.playlists.items.map((playlist) => {
                const favorite =
                  data.data.favoritePlaylistId?.source === playlist.id.source &&
                  data.data.favoritePlaylistId.nativeId ===
                    playlist.id.nativeId;
                return (
                  <div
                    key={playlist.id.nativeId}
                    role="listitem"
                    className="min-w-0"
                  >
                    <button
                      type="button"
                      title={playlist.name}
                      aria-label={`${playlist.name} - ${
                        playlist.ownerName ?? t(`Music.source.${source}`)
                      }`}
                      className="group focus-visible:ring-ring bg-muted/25 hover:bg-accent/60 flex h-full w-full min-w-0 flex-col gap-3 rounded-lg p-2 text-left transition-colors focus-visible:ring-2 focus-visible:outline-none"
                      onClick={() =>
                        navigate(detailPath("playlist", playlist.id))
                      }
                    >
                      <span className="relative block w-full">
                        <CoverImage
                          source={playlist.id.source}
                          url={playlist.coverUrl}
                          kind="playlist"
                          className="aspect-square w-full rounded-md"
                        />
                        {favorite ? (
                          <span className="bg-background/85 text-foreground absolute top-2 right-2 flex size-7 items-center justify-center rounded-full shadow-sm">
                            <Heart className="size-3.5 fill-current" />
                          </span>
                        ) : null}
                      </span>
                      <span className="min-w-0 px-1 pb-1">
                        <span className="block truncate text-sm font-medium">
                          {playlist.name}
                        </span>
                        <span className="text-muted-foreground mt-1 flex min-w-0 items-center justify-between gap-2 text-xs">
                          <span className="truncate">
                            {playlist.ownerName ?? t(`Music.source.${source}`)}
                          </span>
                          {playlist.trackCount != null ? (
                            <span className="shrink-0 tabular-nums">
                              {playlist.trackCount}
                            </span>
                          ) : null}
                        </span>
                        <span className="text-muted-foreground mt-1 block truncate text-[11px]">
                          {favorite
                            ? t("Music.playlists.favorite")
                            : t(`Music.playlists.kind.${playlist.kind}`)}
                        </span>
                      </span>
                    </button>
                  </div>
                );
              })}
            </div>
          ) : (
            <MusicEmptyState
              icon={ListMusic}
              title={t("Music.playlists.empty")}
            />
          )
        ) : null}
      </div>
      {!loading && !error && data ? (
        <LibraryPagination
          page={page}
          hasMore={data.data.playlists.hasMore}
          disabled={loading}
          onChange={setPage}
        />
      ) : null}
    </>
  );
}

function LocalPlaylists({ revision }: { revision: number }) {
  const { t } = useI18n();
  const navigate = useNavigate();
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<AppError | null>(null);
  const [playlists, setPlaylists] = useState<LocalPlaylist[]>([]);

  useEffect(() => {
    let active = true;
    setLoading(true);
    setError(null);
    void listLocalPlaylists()
      .then((items) => {
        if (active) setPlaylists(items);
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

  if (loading) return <SearchRowsSkeleton />;
  if (error) {
    return (
      <div className="bg-muted/20 flex min-h-48 flex-col items-center justify-center gap-3 rounded-lg text-center">
        <AlertCircle className="text-muted-foreground size-7" />
        <p className="text-muted-foreground text-sm">
          {t("Music.localPlaylists.failed")}
        </p>
        <code className="text-muted-foreground text-xs">{error.code}</code>
      </div>
    );
  }
  if (!playlists.length) {
    return (
      <MusicEmptyState
        icon={ListMusic}
        title={t("Music.localPlaylists.empty")}
      />
    );
  }
  return (
    <div
      className="grid grid-cols-2 gap-4 sm:grid-cols-3 xl:grid-cols-5"
      role="list"
    >
      {playlists.map((playlist) => (
        <div key={playlist.id} role="listitem" className="min-w-0">
          <button
            type="button"
            title={playlist.name}
            aria-label={`${playlist.name} - ${new Date(
              playlist.updatedAtMs
            ).toLocaleDateString()}`}
            className="group focus-visible:ring-ring bg-muted/25 hover:bg-accent/60 flex h-full w-full min-w-0 flex-col gap-3 rounded-lg p-2 text-left transition-colors focus-visible:ring-2 focus-visible:outline-none"
            onClick={() => navigate(`/local-playlist/${playlist.id}`)}
          >
            <span className="bg-secondary text-muted-foreground flex aspect-square w-full items-center justify-center rounded-md">
              <ListMusic className="size-9" />
            </span>
            <span className="min-w-0 px-1 pb-1">
              <span className="flex min-w-0 items-center justify-between gap-2">
                <span className="block min-w-0 truncate text-sm font-medium">
                  {playlist.name}
                </span>
                <Badge variant="secondary" className="shrink-0 text-[10px]">
                  {playlist.trackCount}
                </Badge>
              </span>
              <span className="text-muted-foreground mt-1 block truncate text-xs">
                {new Date(playlist.updatedAtMs).toLocaleDateString()}
              </span>
            </span>
          </button>
        </div>
      ))}
    </div>
  );
}

export default function MusicPlaylists() {
  const { t } = useI18n();
  const toast = useToast({ duration: 2500 });
  const [view, setView] = useState<"cloud" | "local">("cloud");
  const [accountStateResolved, setAccountStateResolved] = useState(false);
  const [source, setSource] = useState<MusicSource>("netease");
  const [revision, setRevision] = useState(0);
  const [createOpen, setCreateOpen] = useState(false);
  const [transferBusy, setTransferBusy] = useState(false);
  const importInputRef = useRef<HTMLInputElement | null>(null);
  const refresh = () => setRevision((value) => value + 1);

  useEffect(() => {
    let active = true;
    let request = 0;
    const selectDefaultView = () => {
      const current = ++request;
      void getNeteaseAccountStatus()
        .then((status) => {
          if (active && current === request && status.state !== "stored") {
            setView("local");
          }
        })
        .catch(() => {
          // Preserve the cloud view when local account inspection is unavailable.
        })
        .finally(() => {
          if (active && current === request) setAccountStateResolved(true);
        });
    };
    selectDefaultView();
    window.addEventListener(MUSIC_UI_EVENTS.accountChanged, selectDefaultView);
    return () => {
      active = false;
      request += 1;
      window.removeEventListener(
        MUSIC_UI_EVENTS.accountChanged,
        selectDefaultView
      );
    };
  }, []);

  async function exportLibrary() {
    if (transferBusy) return;
    setTransferBusy(true);
    try {
      const path = await exportLibraryJson();
      if (path) {
        toast.success("Music.localPlaylists.exported", {
          description: path,
        });
      }
    } catch (reason) {
      toast.error("Music.localPlaylists.failed", {
        description: asAppError(reason).code,
      });
    } finally {
      setTransferBusy(false);
    }
  }

  async function importLibrary(event: ChangeEvent<HTMLInputElement>) {
    const file = event.target.files?.[0];
    if (!file || transferBusy) {
      event.target.value = "";
      return;
    }
    setTransferBusy(true);
    try {
      if (file.size > MAX_LIBRARY_IMPORT_BYTES) {
        toast.error("Music.localPlaylists.failed", {
          description: "library_import_too_large",
        });
        return;
      }
      const content = await file.text();
      const summary = await importLibraryJson(content);
      toast.success("Music.localPlaylists.imported", {
        description: t("Music.localPlaylists.importSummary")
          .replace("{playlists}", String(summary.playlists))
          .replace("{tracks}", String(summary.tracks))
          .replace("{links}", String(summary.sourceLinks)),
      });
      refresh();
    } catch (reason) {
      toast.error("Music.localPlaylists.failed", {
        description: asAppError(reason).code,
      });
    } finally {
      event.target.value = "";
      setTransferBusy(false);
    }
  }

  return (
    <MusicPage
      title={t("Music.nav.playlists")}
      actions={
        <div className="flex flex-wrap items-center gap-2">
          <ToggleGroup
            type="single"
            value={view}
            variant="outline"
            onValueChange={(value) => {
              if (value === "cloud" || value === "local") setView(value);
            }}
            aria-label={t("Music.localPlaylists.view")}
          >
            <Tooltip content={t("Music.localPlaylists.cloud")}>
              <ToggleGroupItem
                value="cloud"
                aria-label={t("Music.localPlaylists.cloud")}
                className="size-9 p-2"
              >
                <Cloud />
              </ToggleGroupItem>
            </Tooltip>
            <Tooltip content={t("Music.localPlaylists.local")}>
              <ToggleGroupItem
                value="local"
                aria-label={t("Music.localPlaylists.local")}
                className="size-9 p-2"
              >
                <HardDrive />
              </ToggleGroupItem>
            </Tooltip>
          </ToggleGroup>
          {view === "cloud" ? (
            <LibrarySourceSelector source={source} onChange={setSource} />
          ) : (
            <>
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={transferBusy}
                onClick={() => setCreateOpen(true)}
              >
                <Plus />
                {t("Music.localPlaylists.create")}
              </Button>
              <Tooltip content={t("Music.localPlaylists.export")}>
                <Button
                  type="button"
                  variant="ghost"
                  size="icon"
                  aria-label={t("Music.localPlaylists.export")}
                  disabled={transferBusy}
                  onClick={() => void exportLibrary()}
                >
                  <Download />
                </Button>
              </Tooltip>
              <Tooltip content={t("Music.localPlaylists.import")}>
                <Button
                  type="button"
                  variant="ghost"
                  size="icon"
                  aria-label={t("Music.localPlaylists.import")}
                  disabled={transferBusy}
                  onClick={() => importInputRef.current?.click()}
                >
                  <Upload />
                </Button>
              </Tooltip>
              <input
                ref={importInputRef}
                type="file"
                accept=".json,application/json"
                className="hidden"
                tabIndex={-1}
                aria-hidden="true"
                onChange={(event) => void importLibrary(event)}
              />
            </>
          )}
          <Button
            variant="ghost"
            size="icon"
            aria-label={t("Music.library.refresh")}
            title={t("Music.library.refresh")}
            onClick={refresh}
          >
            <RefreshCw />
          </Button>
        </div>
      }
    >
      {!accountStateResolved && view === "cloud" ? (
        <SearchRowsSkeleton />
      ) : view === "cloud" ? (
        <CloudPlaylists source={source} revision={revision} />
      ) : (
        <LocalPlaylists revision={revision} />
      )}
      <LocalPlaylistNameDialog
        open={createOpen}
        onOpenChange={setCreateOpen}
        title={t("Music.localPlaylists.create")}
        onSubmit={async (name) => {
          await createLocalPlaylist(name);
          refresh();
        }}
      />
    </MusicPage>
  );
}
