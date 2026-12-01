import { useEffect, useRef, useState } from "react";
import {
  AlertCircle,
  Link2,
  LoaderCircle,
  RefreshCw,
  Unlink,
} from "lucide-react";

import { CoverImage } from "@/components/music/CoverImage";
import { ProviderLogo } from "@/components/music/ProviderLogo";
import { formatDuration } from "@/components/music/search-model";
import { useTrackActivation } from "@/components/music/use-track-activation";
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
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { useI18n, useToast } from "@/composables";
import {
  asAppError,
  confirmTrackMatch,
  findTrackMatches,
  getTrack,
  getTrackLinks,
  removeTrackMatch,
} from "@/lib/music-api";
import type {
  AppError,
  SourceTrackId,
  SourceTrackLink,
  Track,
  TrackMatchCandidate,
} from "@/shared/music";

function otherTrackId(link: SourceTrackLink, current: SourceTrackId) {
  return link.left.source === current.source &&
    link.left.nativeId === current.nativeId
    ? link.right
    : link.left;
}

function linkKey(link: SourceTrackLink) {
  return `${link.left.source}:${link.left.nativeId}:${link.right.source}:${link.right.nativeId}`;
}

function ErrorMessage({
  error,
  message,
}: {
  error: AppError;
  message: string;
}) {
  return (
    <div
      className="text-destructive flex items-center gap-2 text-xs"
      role="alert"
    >
      <AlertCircle className="size-3.5 shrink-0" />
      <span className="min-w-0 flex-1">{message}</span>
      <code className="text-muted-foreground shrink-0 text-[10px]">
        {error.code}
      </code>
    </div>
  );
}

function LinkedTrackRow({
  current,
  link,
  disabled,
  onRemove,
  onNavigate,
}: {
  current: SourceTrackId;
  link: SourceTrackLink;
  disabled: boolean;
  onRemove: (link: SourceTrackLink) => Promise<void>;
  onNavigate: () => void;
}) {
  const { t } = useI18n();
  const id = otherTrackId(link, current);
  const [track, setTrack] = useState<Track | null>(null);
  const [error, setError] = useState<AppError | null>(null);
  const [loading, setLoading] = useState(true);
  const idSource = id.source;
  const idNative = id.nativeId;
  const activation = useTrackActivation(track, {
    onBeforeNavigate: onNavigate,
  });

  useEffect(() => {
    let active = true;
    setLoading(true);
    setError(null);
    void getTrack({ source: idSource, nativeId: idNative })
      .then((value) => {
        if (active) setTrack(value);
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
  }, [idNative, idSource]);

  return (
    <div className="bg-muted/20 my-1 flex min-w-0 flex-wrap items-center gap-3 rounded-lg p-3">
      <button
        type="button"
        className="focus-visible:ring-ring flex min-w-0 flex-1 basis-40 items-start gap-3 rounded-sm text-left focus-visible:ring-2 focus-visible:outline-none"
        disabled={!track}
        onClick={activation.onClick}
        onDoubleClick={activation.onDoubleClick}
      >
        <CoverImage
          source={id.source}
          url={track?.album?.coverUrl ?? null}
          kind="track"
          className="size-10 rounded-sm"
        />
        <span className="min-w-0 flex-1">
          <span className="flex min-w-0 items-center gap-2">
            <ProviderLogo source={id.source} className="size-3.5 shrink-0" />
            {track ? (
              <span className="min-w-0 truncate text-sm font-medium">
                {track.title}
              </span>
            ) : (
              <span className="text-muted-foreground truncate text-sm">
                {loading
                  ? t("Music.matches.loading")
                  : t("Music.matches.unavailable")}
              </span>
            )}
          </span>
          <span className="text-muted-foreground mt-1 flex items-center gap-2 text-xs">
            <span className="truncate">
              {track?.artists.map((artist) => artist.name).join(", ") ??
                t(`Music.source.${id.source}`)}
            </span>
            {track ? <span>{formatDuration(track.durationMs)}</span> : null}
          </span>
          {error ? (
            <code className="text-muted-foreground text-[10px]">
              {error.code}
            </code>
          ) : null}
        </span>
      </button>
      <Badge variant="secondary" className="shrink-0 tabular-nums">
        {Math.round(link.confidence * 100)}%
      </Badge>
      <Tooltip content={t("Music.matches.remove")}>
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className="size-8 shrink-0"
          aria-label={t("Music.matches.remove")}
          disabled={disabled}
          onClick={() => void onRemove(link)}
        >
          <Unlink />
        </Button>
      </Tooltip>
    </div>
  );
}

function CandidateRow({
  candidate,
  disabled,
  onConfirm,
}: {
  candidate: TrackMatchCandidate;
  disabled: boolean;
  onConfirm: () => void;
}) {
  const { t } = useI18n();
  const activation = useTrackActivation(candidate.track);
  return (
    <div className="bg-muted/20 my-1 flex min-w-0 flex-wrap items-center gap-3 rounded-lg p-3">
      <button
        type="button"
        className="focus-visible:ring-ring flex min-w-0 flex-1 basis-40 items-start gap-3 rounded-sm text-left focus-visible:ring-2 focus-visible:outline-none"
        onClick={activation.onClick}
        onDoubleClick={activation.onDoubleClick}
      >
        <CoverImage
          source={candidate.track.id.source}
          url={candidate.track.album?.coverUrl ?? null}
          kind="track"
          className="size-10 rounded-sm"
        />
        <span className="min-w-0 flex-1">
          <span className="block truncate text-sm font-medium">
            {candidate.track.title}
          </span>
          <span className="text-muted-foreground mt-1 block truncate text-xs">
            {candidate.track.artists.map((artist) => artist.name).join(", ")}
            {candidate.track.album ? ` / ${candidate.track.album.name}` : ""}
          </span>
        </span>
      </button>
      <div className="flex shrink-0 flex-col items-end gap-1">
        <Badge variant={candidate.level === "high" ? "secondary" : "outline"}>
          {t(`Music.matches.confidence.${candidate.level}`)}
        </Badge>
        <span className="text-muted-foreground text-[10px] tabular-nums">
          {Math.round(candidate.confidence * 100)}% /{" "}
          {formatDuration(candidate.track.durationMs)}
        </span>
      </div>
      <Button
        type="button"
        variant="outline"
        size="sm"
        className="shrink-0"
        disabled={disabled}
        onClick={onConfirm}
      >
        <Link2 />
        {t("Music.matches.confirm")}
      </Button>
    </div>
  );
}

export function SourceTrackLinksDialog({
  track,
  open,
  onOpenChange,
}: {
  track: Track;
  open: boolean;
  onOpenChange: (open: boolean) => void;
}) {
  const { t } = useI18n();
  const toast = useToast({ duration: 2500 });
  const generation = useRef(0);
  const [reload, setReload] = useState(0);
  const [links, setLinks] = useState<SourceTrackLink[]>([]);
  const [candidates, setCandidates] = useState<TrackMatchCandidate[]>([]);
  const [targetSource, setTargetSource] = useState(
    track.id.source === "qq" ? "netease" : "qq"
  );
  const [linksLoading, setLinksLoading] = useState(false);
  const [searching, setSearching] = useState(false);
  const [linksError, setLinksError] = useState<AppError | null>(null);
  const [searchError, setSearchError] = useState<AppError | null>(null);
  const [confirming, setConfirming] = useState<TrackMatchCandidate | null>(
    null
  );
  const [mutating, setMutating] = useState(false);

  useEffect(() => {
    if (!open) return;
    const currentGeneration = ++generation.current;
    setLinks([]);
    setCandidates([]);
    setLinksError(null);
    setSearchError(null);
    setConfirming(null);
    setTargetSource(track.id.source === "qq" ? "netease" : "qq");
    setLinksLoading(true);
    setSearching(true);

    void getTrackLinks(track.id)
      .then((items) => {
        if (currentGeneration === generation.current) setLinks(items);
      })
      .catch((reason) => {
        if (currentGeneration === generation.current) {
          setLinksError(asAppError(reason));
        }
      })
      .finally(() => {
        if (currentGeneration === generation.current) setLinksLoading(false);
      });

    void findTrackMatches(track)
      .then((results) => {
        if (currentGeneration !== generation.current) return;
        setTargetSource(results.source);
        setCandidates(results.candidates);
      })
      .catch((reason) => {
        if (currentGeneration === generation.current) {
          setSearchError(asAppError(reason));
        }
      })
      .finally(() => {
        if (currentGeneration === generation.current) setSearching(false);
      });

    return () => {
      generation.current += 1;
    };
  }, [open, reload, track]);

  async function confirm() {
    if (!confirming || mutating || linksLoading) return;
    setMutating(true);
    try {
      const link = await confirmTrackMatch(track, confirming.track);
      setLinks((items) => [
        link,
        ...items.filter((item) => linkKey(item) !== linkKey(link)),
      ]);
      setCandidates((items) =>
        items.filter(
          (item) => item.track.id.nativeId !== confirming.track.id.nativeId
        )
      );
      setConfirming(null);
      toast.success("Music.matches.confirmed");
    } catch (reason) {
      const error = asAppError(reason);
      toast.error("Music.matches.failed", { description: error.code });
    } finally {
      setMutating(false);
    }
  }

  async function remove(link: SourceTrackLink) {
    if (mutating) return;
    setMutating(true);
    try {
      await removeTrackMatch(link.left, link.right);
      setLinks((items) =>
        items.filter((item) => linkKey(item) !== linkKey(link))
      );
      toast.success("Music.matches.removed");
    } catch (reason) {
      const error = asAppError(reason);
      toast.error("Music.matches.failed", { description: error.code });
    } finally {
      setMutating(false);
    }
  }

  const source = targetSource;
  return (
    <>
      <Dialog
        open={open}
        onOpenChange={(nextOpen) => {
          if (!mutating) onOpenChange(nextOpen);
        }}
      >
        <DialogContent className="max-h-[85vh] grid-rows-[auto_minmax(0,1fr)] sm:max-w-2xl">
          <DialogHeader>
            <DialogTitle>{t("Music.matches.title")}</DialogTitle>
            <DialogDescription>
              {t("Music.matches.description").replace(
                "{source}",
                t(`Music.source.${source}`)
              )}
            </DialogDescription>
          </DialogHeader>
          <div className="min-h-0 space-y-5 overflow-y-auto pr-1">
            <section aria-busy={linksLoading}>
              <div className="flex items-center justify-between gap-3 pb-2">
                <h3 className="text-sm font-medium">
                  {t("Music.matches.linked")}
                </h3>
                <Tooltip content={t("Music.matches.refresh")}>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon"
                    className="size-7"
                    aria-label={t("Music.matches.refresh")}
                    disabled={mutating || linksLoading || searching}
                    onClick={() => setReload((value) => value + 1)}
                  >
                    <RefreshCw
                      className={
                        linksLoading || searching ? "animate-spin" : ""
                      }
                    />
                  </Button>
                </Tooltip>
              </div>
              {linksError ? (
                <ErrorMessage
                  error={linksError}
                  message={t("Music.matches.linksFailed")}
                />
              ) : null}
              {!linksError && links.length === 0 && !linksLoading ? (
                <p className="text-muted-foreground py-4 text-sm">
                  {t("Music.matches.noLinked")}
                </p>
              ) : null}
              {linksLoading && links.length === 0 ? (
                <div className="text-muted-foreground flex items-center gap-2 py-4 text-sm">
                  <LoaderCircle className="size-4 animate-spin" />
                  {t("Music.matches.loading")}
                </div>
              ) : null}
              {links.map((link) => (
                <LinkedTrackRow
                  key={linkKey(link)}
                  current={track.id}
                  link={link}
                  disabled={mutating}
                  onRemove={remove}
                  onNavigate={() => onOpenChange(false)}
                />
              ))}
            </section>

            <section aria-busy={searching}>
              <h3 className="pb-2 text-sm font-medium">
                {t("Music.matches.candidates")}
              </h3>
              {searchError ? (
                <ErrorMessage
                  error={searchError}
                  message={t("Music.matches.searchFailed")}
                />
              ) : null}
              {searching ? (
                <div className="text-muted-foreground flex items-center gap-2 py-6 text-sm">
                  <LoaderCircle className="size-4 animate-spin" />
                  {t("Music.matches.searching").replace(
                    "{source}",
                    t(`Music.source.${source}`)
                  )}
                </div>
              ) : null}
              {!searching && !searchError && candidates.length === 0 ? (
                <p className="text-muted-foreground py-6 text-sm">
                  {t("Music.matches.empty")}
                </p>
              ) : null}
              {candidates.map((candidate) => (
                <CandidateRow
                  key={`${candidate.track.id.source}:${candidate.track.id.nativeId}`}
                  candidate={candidate}
                  disabled={mutating || linksLoading}
                  onConfirm={() => setConfirming(candidate)}
                />
              ))}
            </section>
          </div>
        </DialogContent>
      </Dialog>

      <AlertDialog
        open={confirming !== null}
        onOpenChange={(nextOpen) => {
          if (!nextOpen && !mutating) setConfirming(null);
        }}
      >
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>
              {t("Music.matches.confirmTitle")}
            </AlertDialogTitle>
            <AlertDialogDescription>
              {t("Music.matches.confirmDescription").replace(
                "{title}",
                confirming?.track.title ?? ""
              )}
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel disabled={mutating}>
              {t("Music.localPlaylists.cancel")}
            </AlertDialogCancel>
            <AlertDialogAction
              disabled={mutating}
              onClick={(event) => {
                event.preventDefault();
                void confirm();
              }}
            >
              {mutating ? <LoaderCircle className="animate-spin" /> : <Link2 />}
              {t("Music.matches.confirm")}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </>
  );
}
