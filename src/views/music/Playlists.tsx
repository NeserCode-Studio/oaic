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
            <div className="grid gap-x-6 sm:grid-cols-2">
              {data.data.playlists.items.map((playlist) => {
                const favorite =
                  data.data.favoritePlaylistId?.source === playlist.id.source &&
                  data.data.favoritePlaylistId.nativeId ===
                    playlist.id.nativeId;
                return (
                  <button
                    key={playlist.id.nativeId}
                    type="button"
                    title={playlist.name}
                    aria-label={`${playlist.name} - ${
                      playlist.ownerName ?? t(`Music.source.${source}`)
                    }`}
                    className="hover:bg-accent/50 focus-visible:ring-ring flex h-20 min-w-0 items-center gap-3 border-b px-3 text-left transition-colors focus-visible:ring-2 focus-visible:outline-none focus-visible:ring-inset"
                    onClick={() =>
                      navigate(detailPath("playlist", playlist.id))
                    }
                  >
                    <CoverImage
                      source={playlist.id.source}
                      url={playlist.coverUrl}
                      kind="playlist"
                      className="size-12 rounded-md"
                    />
                    <div className="min-w-0 flex-1">
                      <div className="flex min-w-0 items-center gap-2">
                        <p className="min-w-0 truncate text-sm font-medium">
                          {playlist.name}
                        </p>
                        {favorite ? (
                          <Heart className="size-3.5 shrink-0" />
                        ) : null}
                      </div>
                      <p className="text-muted-foreground mt-1 truncate text-xs">
                        {playlist.ownerName ?? t(`Music.source.${source}`)}
                      </p>
                    </div>
                    <div className="flex shrink-0 flex-col items-end gap-1.5">
                      <Badge variant="secondary" className="text-[10px]">
                        {favorite
                          ? t("Music.playlists.favorite")
                          : t(`Music.playlists.kind.${playlist.kind}`)}
                      </Badge>
                      {playlist.trackCount != null ? (
                        <span className="text-muted-foreground text-[11px] tabular-nums">
                          {t("Music.search.trackCount").replace(
                            "{count}",
                            String(playlist.trackCount)
                          )}
                        </span>
                      ) : null}
                    </div>
                  </button>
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
      <div className="flex min-h-48 flex-col items-center justify-center gap-3 border-y text-center">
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
    <div className="grid gap-x-6 sm:grid-cols-2" role="list">
      {playlists.map((playlist) => (
        <div key={playlist.id} role="listitem" className="min-w-0">
          <button
            type="button"
            title={playlist.name}
            aria-label={`${playlist.name} - ${new Date(
              playlist.updatedAtMs
            ).toLocaleDateString()}`}
            className="hover:bg-accent/50 focus-visible:ring-ring flex h-20 w-full min-w-0 items-center gap-3 border-b px-3 text-left transition-colors focus-visible:ring-2 focus-visible:outline-none focus-visible:ring-inset"
            onClick={() => navigate(`/local-playlist/${playlist.id}`)}
          >
            <span className="bg-muted text-muted-foreground flex size-12 shrink-0 items-center justify-center rounded-md">
              <ListMusic className="size-5" />
            </span>
            <span className="min-w-0 flex-1">
              <span className="block truncate text-sm font-medium">
                {playlist.name}
              </span>
              <span className="text-muted-foreground mt-1 block truncate text-xs">
                {new Date(playlist.updatedAtMs).toLocaleDateString()}
              </span>
            </span>
            <Badge variant="secondary" className="shrink-0 text-[10px]">
              {t("Music.search.trackCount").replace(
                "{count}",
                String(playlist.trackCount)
              )}
            </Badge>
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
