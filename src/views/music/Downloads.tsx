import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  AudioLines,
  Download,
  FolderOpen,
  Images,
  Loader2,
  Pause,
  Play,
  RefreshCw,
  RotateCcw,
  Trash2,
  X,
} from "lucide-react";

import { Tooltip } from "@/components/framework/Tooltip";
import { ProviderLogo } from "@/components/music/ProviderLogo";
import { useTrackActivation } from "@/components/music/use-track-activation";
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
import { Progress } from "@/components/ui/progress";
import { ScrollArea } from "@/components/ui/scroll-area";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { useI18n, useToast } from "@/composables";
import {
  asAppError,
  cancelDownload,
  clearAudioCache,
  clearFinishedDownloads,
  clearMetadataCache,
  getCacheStats,
  listDownloads,
  openDownloadLocation,
  pauseDownload,
  resumeDownload,
  retryDownload,
} from "@/lib/music-api";
import { cn } from "@/lib/utils";
import {
  MUSIC_EVENTS,
  type AppError,
  type CacheOverview,
  type CacheStats,
  type DownloadEvent,
  type DownloadJob,
} from "@/shared/music";

import { MusicEmptyState, MusicPage } from "./MusicPage";

type DownloadFilter = "all" | "active" | "completed" | "failed" | "cancelled";
type CleanupTarget = "downloads" | "metadata" | "audio";

function formatBytes(value: number) {
  if (value >= 1024 ** 3) return `${(value / 1024 ** 3).toFixed(1)} GB`;
  if (value >= 1024 ** 2) return `${(value / 1024 ** 2).toFixed(1)} MB`;
  if (value >= 1024) return `${(value / 1024).toFixed(1)} KB`;
  return `${Math.max(0, Math.round(value))} B`;
}

function isFinished(job: DownloadJob) {
  return ["completed", "failed", "cancelled"].includes(job.state);
}

function DownloadJobRow({
  job,
  pending,
  onAction,
}: {
  job: DownloadJob;
  pending: boolean;
  onAction: (id: number, command: () => Promise<unknown>) => void;
}) {
  const { t } = useI18n();
  const activation = useTrackActivation(job.track);
  const percentage =
    job.state === "completed"
      ? 100
      : job.totalBytes && job.totalBytes > 0
        ? Math.min(100, (job.downloadedBytes / job.totalBytes) * 100)
        : 0;
  const quality = job.quality?.level ?? job.requestedQuality;
  const artists = job.track.artists.map((artist) => artist.name).join(", ");
  const canCancel = ["queued", "downloading", "paused"].includes(job.state);

  return (
    <div className="bg-muted/20 flex min-h-28 items-start gap-3 rounded-lg px-4 py-3">
      <button
        type="button"
        className="focus-visible:ring-ring flex min-w-0 flex-1 items-start gap-3 rounded-sm text-left focus-visible:ring-2 focus-visible:outline-none"
        onClick={activation.onClick}
        onDoubleClick={activation.onDoubleClick}
      >
        <ProviderLogo source={job.track.id.source} className="mt-1 size-4" />
        <span className="min-w-0 flex-1">
          <span className="flex min-w-0 items-center gap-2">
            <span className="min-w-0 truncate text-sm font-medium">
              {job.track.title}
            </span>
            <Badge
              variant={job.state === "failed" ? "destructive" : "outline"}
              className="shrink-0 px-1.5 text-[10px]"
            >
              {t(`Music.downloads.state.${job.state}`)}
            </Badge>
          </span>
          <span className="text-muted-foreground mt-1 flex items-center gap-2 text-xs">
            <span className="min-w-0 truncate">
              {artists || job.track.title}
            </span>
            <span className="shrink-0">{t(`Music.quality.${quality}`)}</span>
          </span>
          <Progress
            value={percentage}
            className={cn(
              "mt-2 h-1.5",
              job.state === "downloading" && !job.totalBytes && "animate-pulse"
            )}
            aria-label={t(`Music.downloads.state.${job.state}`)}
          />
          <span className="text-muted-foreground mt-1.5 flex items-center justify-between gap-3 text-[11px] tabular-nums">
            <span dir="ltr">
              {formatBytes(job.downloadedBytes)} /{" "}
              {job.totalBytes === null ? "?" : formatBytes(job.totalBytes)}
            </span>
            <span>
              {job.totalBytes === null && job.state !== "completed"
                ? ""
                : `${Math.round(percentage)}%`}
            </span>
          </span>
          {job.error ? (
            <span
              className="text-destructive mt-1 block truncate text-xs"
              title={job.error.message}
            >
              {job.error.code}
            </span>
          ) : null}
        </span>
      </button>
      <div className="flex shrink-0 items-center gap-0.5 max-[540px]:flex-col">
        {job.state === "queued" || job.state === "downloading" ? (
          <Tooltip content={t("Music.downloads.pause")}>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="size-8"
              aria-label={t("Music.downloads.pause")}
              disabled={pending}
              onClick={() => onAction(job.id, () => pauseDownload(job.id))}
            >
              {pending ? <Loader2 className="animate-spin" /> : <Pause />}
            </Button>
          </Tooltip>
        ) : null}
        {job.state === "paused" ? (
          <Tooltip content={t("Music.downloads.resume")}>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="size-8"
              aria-label={t("Music.downloads.resume")}
              disabled={pending}
              onClick={() => onAction(job.id, () => resumeDownload(job.id))}
            >
              {pending ? <Loader2 className="animate-spin" /> : <Play />}
            </Button>
          </Tooltip>
        ) : null}
        {job.state === "failed" ? (
          <Tooltip content={t("Music.downloads.retry")}>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="size-8"
              aria-label={t("Music.downloads.retry")}
              disabled={pending}
              onClick={() => onAction(job.id, () => retryDownload(job.id))}
            >
              {pending ? <Loader2 className="animate-spin" /> : <RotateCcw />}
            </Button>
          </Tooltip>
        ) : null}
        {canCancel ? (
          <Tooltip content={t("Music.downloads.cancel")}>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="size-8"
              aria-label={t("Music.downloads.cancel")}
              disabled={pending}
              onClick={() => onAction(job.id, () => cancelDownload(job.id))}
            >
              <X />
            </Button>
          </Tooltip>
        ) : null}
        <Tooltip
          content={t(
            job.state === "completed"
              ? "Music.downloads.openFile"
              : "Music.downloads.openDirectory"
          )}
        >
          <Button
            type="button"
            variant="ghost"
            size="icon"
            className="size-8"
            aria-label={t(
              job.state === "completed"
                ? "Music.downloads.openFile"
                : "Music.downloads.openDirectory"
            )}
            disabled={pending}
            onClick={() => onAction(job.id, () => openDownloadLocation(job.id))}
          >
            <FolderOpen />
          </Button>
        </Tooltip>
      </div>
    </div>
  );
}

function DownloadJobList({
  jobs,
  pending,
  onAction,
}: {
  jobs: DownloadJob[];
  pending: ReadonlySet<number>;
  onAction: (id: number, command: () => Promise<unknown>) => void;
}) {
  const { t } = useI18n();
  const viewport = useRef<HTMLDivElement>(null);
  const virtualizer = useVirtualizer({
    count: jobs.length,
    getScrollElement: () => viewport.current,
    getItemKey: (index) => jobs[index].id,
    estimateSize: () => 112,
    overscan: 8,
  });

  if (jobs.length === 0) {
    return (
      <MusicEmptyState icon={Download} title={t("Music.downloads.empty")} />
    );
  }

  return (
    <ScrollArea
      viewportRef={viewport}
      className="bg-muted/10 h-[calc(100vh-20rem)] max-h-[42rem] min-h-64 rounded-md"
    >
      <div
        className="relative w-full"
        style={{ height: virtualizer.getTotalSize() }}
        role="list"
        aria-label={t("Music.downloads.tabs.downloads")}
      >
        {virtualizer.getVirtualItems().map((virtualRow) => {
          const job = jobs[virtualRow.index];
          return (
            <div
              key={job.id}
              ref={virtualizer.measureElement}
              data-index={virtualRow.index}
              role="listitem"
              className="absolute top-0 left-0 w-full px-2 py-1"
              style={{ transform: `translateY(${virtualRow.start}px)` }}
            >
              <DownloadJobRow
                job={job}
                pending={pending.has(job.id)}
                onAction={onAction}
              />
            </div>
          );
        })}
      </div>
    </ScrollArea>
  );
}

function CacheRow({
  kind,
  stats,
  disabled,
  onClear,
}: {
  kind: "metadata" | "audio";
  stats: CacheStats | null;
  disabled: boolean;
  onClear: () => void;
}) {
  const { t } = useI18n();
  const Icon = kind === "metadata" ? Images : AudioLines;
  const percentage =
    stats && stats.capacityBytes > 0
      ? Math.min(100, (stats.usedBytes / stats.capacityBytes) * 100)
      : 0;

  return (
    <div className="bg-muted/20 grid gap-4 rounded-lg p-4 sm:grid-cols-[minmax(0,1fr)_auto] sm:items-center">
      <div className="flex min-w-0 items-start gap-3">
        <Icon className="text-muted-foreground mt-0.5 size-5 shrink-0" />
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <h2 className="text-sm font-medium">
              {t(`Music.downloads.cache.${kind}.title`)}
            </h2>
            <p className="text-muted-foreground text-xs tabular-nums">
              {stats
                ? `${formatBytes(stats.usedBytes)} / ${formatBytes(stats.capacityBytes)}`
                : "-"}
            </p>
          </div>
          <p className="text-muted-foreground mt-1 text-xs">
            {t(`Music.downloads.cache.${kind}.description`)}
          </p>
          <Progress value={percentage} className="mt-3 h-1.5" />
          <p className="text-muted-foreground mt-1.5 text-[11px]">
            {stats
              ? t("Music.downloads.cache.entries").replace(
                  "{count}",
                  String(stats.entries)
                )
              : "-"}
          </p>
        </div>
      </div>
      <Button
        type="button"
        variant="outline"
        size="sm"
        className="justify-self-start sm:justify-self-end"
        disabled={disabled || !stats || stats.entries === 0}
        onClick={onClear}
      >
        <Trash2 />
        {t("Music.downloads.cache.clear")}
      </Button>
    </div>
  );
}

export default function MusicDownloads() {
  const { t } = useI18n();
  const toast = useToast({ duration: 2500 });
  const [tab, setTab] = useState<"downloads" | "cache">("downloads");
  const [jobs, setJobs] = useState<DownloadJob[]>([]);
  const [caches, setCaches] = useState<CacheOverview | null>(null);
  const [filter, setFilter] = useState<DownloadFilter>("all");
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [error, setError] = useState<AppError | null>(null);
  const [pending, setPending] = useState<ReadonlySet<number>>(new Set());
  const [confirmation, setConfirmation] = useState<CleanupTarget | null>(null);
  const [cleaning, setCleaning] = useState<CleanupTarget | null>(null);
  const eventVersions = useRef(new Map<number, number>());
  const clearedJobs = useRef(new Set<number>());

  const mergeJobs = useCallback((next: DownloadJob[]) => {
    setJobs((current) => {
      const merged = new Map(
        next
          .filter((job) => !clearedJobs.current.has(job.id))
          .map((job) => [job.id, job])
      );
      for (const job of current) {
        if (eventVersions.current.has(job.id)) merged.set(job.id, job);
      }
      return [...merged.values()].sort(
        (left, right) =>
          right.createdAtMs - left.createdAtMs || right.id - left.id
      );
    });
  }, []);

  const loadDownloads = useCallback(async () => {
    mergeJobs(await listDownloads());
  }, [mergeJobs]);

  const loadCaches = useCallback(async () => {
    setCaches(await getCacheStats());
  }, []);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;
    const initialize = async () => {
      try {
        const stop = await listen<DownloadEvent>(
          MUSIC_EVENTS.downloadProgress,
          (event) => {
            const { version, payload } = event.payload;
            if (clearedJobs.current.has(payload.id)) return;
            if (version <= (eventVersions.current.get(payload.id) ?? 0)) return;
            eventVersions.current.set(payload.id, version);
            setJobs((current) =>
              [...current.filter((job) => job.id !== payload.id), payload].sort(
                (left, right) =>
                  right.createdAtMs - left.createdAtMs || right.id - left.id
              )
            );
          }
        );
        if (!active) {
          stop();
          return;
        }
        unlisten = stop;
        await loadDownloads();
      } catch (reason) {
        if (active) setError(asAppError(reason));
      } finally {
        if (active) setLoading(false);
      }
    };
    void initialize();
    return () => {
      active = false;
      unlisten?.();
    };
  }, [loadDownloads]);

  useEffect(() => {
    let active = true;
    getCacheStats()
      .then((value) => {
        if (active) setCaches(value);
      })
      .catch((reason) => {
        if (active) setError(asAppError(reason));
      });
    return () => {
      active = false;
    };
  }, []);

  const filteredJobs = useMemo(
    () =>
      jobs.filter((job) => {
        if (filter === "all") return true;
        if (filter === "active") return !isFinished(job);
        return job.state === filter;
      }),
    [filter, jobs]
  );
  const finishedCount = jobs.filter(isFinished).length;

  const refresh = async () => {
    setRefreshing(true);
    setError(null);
    try {
      await Promise.all([loadDownloads(), loadCaches()]);
    } catch (reason) {
      const failure = asAppError(reason);
      setError(failure);
      toast.error("Music.downloads.loadFailed", {
        description: failure.code,
      });
    } finally {
      setRefreshing(false);
    }
  };

  const runJobAction = (id: number, command: () => Promise<unknown>) => {
    setPending((current) => new Set(current).add(id));
    void command()
      .catch((reason) => {
        toast.error("Music.downloads.failed", {
          description: asAppError(reason).code,
        });
      })
      .finally(() => {
        setPending((current) => {
          const next = new Set(current);
          next.delete(id);
          return next;
        });
      });
  };

  const cleanup = async () => {
    if (!confirmation) return;
    const target = confirmation;
    setCleaning(target);
    try {
      if (target === "downloads") {
        const removed = await clearFinishedDownloads();
        setJobs((current) => {
          for (const job of current) {
            if (isFinished(job)) clearedJobs.current.add(job.id);
          }
          return current.filter((job) => !isFinished(job));
        });
        toast.success("Music.downloads.recordsCleared", {
          description: t("Music.downloads.recordsRemoved").replace(
            "{count}",
            String(removed)
          ),
        });
      } else if (target === "metadata") {
        const stats = await clearMetadataCache();
        setCaches((current) =>
          current ? { ...current, metadata: stats } : current
        );
        toast.success("Music.downloads.cache.cleared");
      } else {
        const stats = await clearAudioCache();
        setCaches((current) =>
          current ? { ...current, audio: stats } : current
        );
        toast.success("Music.downloads.cache.cleared");
      }
      setConfirmation(null);
    } catch (reason) {
      toast.error("Music.downloads.cleanupFailed", {
        description: asAppError(reason).code,
      });
    } finally {
      setCleaning(null);
    }
  };

  return (
    <MusicPage
      title={t("Music.downloads.title")}
      actions={
        <Tooltip content={t("Music.downloads.refresh")}>
          <Button
            type="button"
            variant="ghost"
            size="icon"
            aria-label={t("Music.downloads.refresh")}
            disabled={refreshing}
            onClick={() => void refresh()}
          >
            <RefreshCw className={refreshing ? "animate-spin" : undefined} />
          </Button>
        </Tooltip>
      }
    >
      <Tabs
        value={tab}
        onValueChange={(value) => setTab(value as "downloads" | "cache")}
        className="gap-4"
      >
        <div className="flex flex-wrap items-center justify-between gap-3">
          <TabsList>
            <TabsTrigger value="downloads">
              {t("Music.downloads.tabs.downloads")}
            </TabsTrigger>
            <TabsTrigger value="cache">
              {t("Music.downloads.tabs.cache")}
            </TabsTrigger>
          </TabsList>
          {tab === "downloads" ? (
            <div className="flex flex-wrap items-center gap-2">
              <Select
                value={filter}
                onValueChange={(value) => setFilter(value as DownloadFilter)}
              >
                <SelectTrigger
                  size="sm"
                  aria-label={t("Music.downloads.filter.label")}
                >
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {(
                    [
                      "all",
                      "active",
                      "completed",
                      "failed",
                      "cancelled",
                    ] as const
                  ).map((value) => (
                    <SelectItem key={value} value={value}>
                      {t(`Music.downloads.filter.${value}`)}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
              <Button
                type="button"
                variant="outline"
                size="sm"
                disabled={finishedCount === 0 || cleaning !== null}
                onClick={() => setConfirmation("downloads")}
              >
                <Trash2 />
                {t("Music.downloads.clearFinished")}
              </Button>
            </div>
          ) : null}
        </div>
        {error ? (
          <p className="text-destructive text-xs" role="alert">
            {t("Music.downloads.loadFailed")} ({error.code})
          </p>
        ) : null}
        <TabsContent value="downloads">
          {loading ? (
            <div className="bg-muted/20 text-muted-foreground flex min-h-48 items-center justify-center gap-2 rounded-lg text-sm">
              <Loader2 className="size-4 animate-spin" />
              {t("Music.downloads.tabs.downloads")}
            </div>
          ) : (
            <DownloadJobList
              jobs={filteredJobs}
              pending={pending}
              onAction={runJobAction}
            />
          )}
        </TabsContent>
        <TabsContent value="cache">
          <section className="flex flex-col gap-3 px-1">
            <CacheRow
              kind="metadata"
              stats={caches?.metadata ?? null}
              disabled={cleaning !== null}
              onClear={() => setConfirmation("metadata")}
            />
            <CacheRow
              kind="audio"
              stats={caches?.audio ?? null}
              disabled={cleaning !== null}
              onClear={() => setConfirmation("audio")}
            />
          </section>
        </TabsContent>
      </Tabs>

      <AlertDialog
        open={confirmation !== null}
        onOpenChange={(open) => {
          if (!open && cleaning === null) setConfirmation(null);
        }}
      >
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>
              {confirmation
                ? t(`Music.downloads.confirm.${confirmation}.title`)
                : ""}
            </AlertDialogTitle>
            <AlertDialogDescription>
              {confirmation
                ? t(`Music.downloads.confirm.${confirmation}.description`)
                : ""}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel disabled={cleaning !== null}>
              {t("Music.localPlaylists.cancel")}
            </AlertDialogCancel>
            <AlertDialogAction
              disabled={cleaning !== null}
              onClick={(event) => {
                event.preventDefault();
                void cleanup();
              }}
            >
              {cleaning ? <Loader2 className="animate-spin" /> : <Trash2 />}
              {t("Music.localPlaylists.confirm")}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </MusicPage>
  );
}
