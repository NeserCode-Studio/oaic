import {
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { NavLink, useLocation, useNavigate } from "react-router";
import {
  AlertCircle,
  Download,
  Home,
  Library,
  ListMusic,
  Music2,
  Pause,
  Play,
  Repeat1,
  Repeat2,
  Shuffle,
  SkipBack,
  SkipForward,
  type LucideIcon,
} from "lucide-react";

import { useI18n } from "@/composables";
import { CoverImage } from "@/components/music/CoverImage";
import { QueueList } from "@/components/music/QueueList";
import { PlayerVolume } from "@/components/music/PlayerVolume";
import { detailPath, formatDuration } from "@/components/music/search-model";
import { playbackErrorMessageKey } from "@/components/music/playback-error";
import { Tooltip } from "@/components/framework/Tooltip";
import { Button } from "@/components/ui/button";
import { ScrollArea } from "@/components/ui/scroll-area";
import {
  HoverCard,
  HoverCardContent,
  HoverCardTrigger,
} from "@/components/ui/hover-card";
import { Slider } from "@/components/ui/slider";
import {
  clearPlaybackQueue,
  seekPlayback,
  setPlaybackMode,
} from "@/lib/music-api";
import type { AppError, PlaybackSnapshot, Track } from "@/shared/music";
import {
  playNextTrack,
  playPreviousTrack,
  runPlaybackCommand,
  togglePlayback,
  usePlayback,
  usePlaybackProgress,
} from "@/lib/playback-store";
import { cn } from "@/lib/utils";

interface NavigationItem {
  to: string;
  labelKey: string;
  icon: LucideIcon;
}

const navigationItems: NavigationItem[] = [
  { to: "/", labelKey: "Music.nav.home", icon: Home },
  { to: "/library", labelKey: "Music.nav.library", icon: Library },
  { to: "/playlists", labelKey: "Music.nav.playlists", icon: ListMusic },
  { to: "/downloads", labelKey: "Music.nav.downloads", icon: Download },
];
const PLAYER_SEEK_STEP_MS = 5_000;

function MusicNavigation() {
  const { t } = useI18n();
  const location = useLocation();
  const homeSearch = useRef("");

  useLayoutEffect(() => {
    if (location.pathname === "/") {
      homeSearch.current = location.search;
    }
  }, [location.pathname, location.search]);

  return (
    <aside className="bg-sidebar text-sidebar-foreground flex w-44 shrink-0 flex-col border-r max-[700px]:w-16">
      <div className="flex h-16 items-center gap-2.5 px-5 max-[700px]:justify-center max-[700px]:px-0">
        <span className="bg-primary text-primary-foreground flex size-8 shrink-0 items-center justify-center rounded-md">
          <Music2 className="size-4" />
        </span>
        <span className="text-lg font-semibold max-[700px]:hidden">oaic</span>
      </div>
      <nav
        className="flex flex-1 flex-col gap-1 px-2 py-2"
        aria-label={t("Music.nav.label")}
      >
        {navigationItems.map((item) => (
          <Tooltip key={item.to} content={t(item.labelKey)}>
            <NavLink
              to={item.to === "/" ? `/${homeSearch.current}` : item.to}
              end={item.to === "/"}
              aria-label={t(item.labelKey)}
              className={({ isActive }) =>
                cn(
                  "text-muted-foreground hover:bg-sidebar-accent hover:text-sidebar-accent-foreground focus-visible:ring-sidebar-ring flex h-10 items-center gap-3 rounded-md px-3 text-sm font-medium transition-colors focus-visible:ring-2 focus-visible:outline-none max-[700px]:justify-center max-[700px]:px-0",
                  isActive && "bg-sidebar-accent text-sidebar-accent-foreground"
                )
              }
            >
              <item.icon className="size-4 shrink-0" />
              <span className="truncate max-[700px]:hidden">
                {t(item.labelKey)}
              </span>
            </NavLink>
          </Tooltip>
        ))}
      </nav>
    </aside>
  );
}

function PlayerButton({
  label,
  children,
  disabled = false,
  onClick,
  pressed,
}: {
  label: string;
  children: ReactNode;
  disabled?: boolean;
  onClick?: () => void;
  pressed?: boolean;
}) {
  return (
    <Tooltip content={label}>
      <span className="inline-flex">
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className={cn(
            "size-8",
            pressed && "bg-accent text-accent-foreground"
          )}
          aria-label={label}
          aria-pressed={pressed}
          disabled={disabled}
          onClick={onClick}
        >
          {children}
        </Button>
      </span>
    </Tooltip>
  );
}

function QueueHoverCard() {
  const { t } = useI18n();
  const { queue } = usePlayback();

  return (
    <HoverCard openDelay={200} closeDelay={150}>
      <Tooltip content={t("Music.player.queue")}>
        <HoverCardTrigger asChild>
          <Button
            type="button"
            variant="ghost"
            size="icon"
            className="size-8"
            aria-label={t("Music.player.queue")}
          >
            <ListMusic />
          </Button>
        </HoverCardTrigger>
      </Tooltip>
      <HoverCardContent
        side="top"
        align="end"
        sideOffset={12}
        className="w-80 p-0"
      >
        <div className="border-b px-4 py-3">
          <h2 className="text-sm font-semibold">{t("Music.queue.title")}</h2>
          <p className="text-muted-foreground mt-1 text-xs">
            {t("Music.queue.emptyDescription")}
          </p>
        </div>
        {queue.items.length > 0 ? (
          <ScrollArea className="h-64">
            <QueueList compact />
          </ScrollArea>
        ) : (
          <QueueList compact />
        )}
        <div className="border-t p-3">
          <Button
            type="button"
            variant="outline"
            className="w-full"
            disabled={queue.items.length === 0}
            onClick={() => void runPlaybackCommand(clearPlaybackQueue)}
          >
            {t("Music.queue.clear")}
          </Button>
        </div>
      </HoverCardContent>
    </HoverCard>
  );
}

function PlayerProgress({
  hasTrack,
  playback,
  playbackFailure,
  track,
}: {
  hasTrack: boolean;
  playback: PlaybackSnapshot;
  playbackFailure: AppError | null;
  track: Track | null;
}) {
  const { t } = useI18n();
  const progress = usePlaybackProgress();
  const [seekValue, setSeekValue] = useState<number | null>(null);
  const [seekCommitted, setSeekCommitted] = useState(false);
  const seekStartStateVersion = useRef<number | null>(null);
  // Radix emits a matching onValueChange after onValueCommit for keyboard steps.
  const lastCommittedValue = useRef<number | null>(null);
  const durationMs = progress.durationMs || track?.durationMs || 0;
  const livePositionMs =
    durationMs > 0
      ? Math.min(progress.positionMs, durationMs)
      : progress.positionMs;
  const bufferedUntilMs =
    durationMs > 0
      ? Math.min(durationMs, livePositionMs + progress.bufferedMs)
      : livePositionMs + progress.bufferedMs;
  const loading =
    playback.state === "resolving" || playback.state === "buffering";
  const seekPositionMs = seekValue;
  const progressValue = seekValue ?? livePositionMs;

  useEffect(() => {
    seekStartStateVersion.current = null;
    lastCommittedValue.current = null;
    setSeekValue(null);
    setSeekCommitted(false);
  }, [playback.track?.nativeId, playback.track?.source]);

  useEffect(() => {
    if (!seekCommitted || seekValue === null || seekPositionMs === null) return;
    if (
      playbackFailure ||
      playback.state === "idle" ||
      playback.state === "error"
    ) {
      seekStartStateVersion.current = null;
      lastCommittedValue.current = null;
      setSeekValue(null);
      setSeekCommitted(false);
      return;
    }
    if (
      seekStartStateVersion.current !== null &&
      progress.stateVersion !== seekStartStateVersion.current &&
      progress.stateVersion === playback.stateVersion &&
      Math.abs(progress.positionMs - seekPositionMs) <= 500
    ) {
      seekStartStateVersion.current = null;
      lastCommittedValue.current = null;
      setSeekValue(null);
      setSeekCommitted(false);
    }
  }, [
    playback.state,
    playback.stateVersion,
    playbackFailure,
    progress.positionMs,
    progress.stateVersion,
    seekCommitted,
    seekPositionMs,
    seekValue,
  ]);

  return (
    <div className="text-muted-foreground flex w-full items-center gap-2 text-xs tabular-nums">
      <span>{formatDuration(seekPositionMs ?? livePositionMs)}</span>
      <Slider
        aria-label={t("Music.player.progress")}
        value={[progressValue]}
        bufferedValue={bufferedUntilMs}
        loading={loading}
        onValueChange={([value]) => {
          if (lastCommittedValue.current === value) {
            lastCommittedValue.current = null;
            return;
          }
          lastCommittedValue.current = null;
          setSeekCommitted(false);
          setSeekValue(value);
        }}
        onValueCommit={([value]) => {
          seekStartStateVersion.current = playback.stateVersion;
          lastCommittedValue.current = value;
          setSeekCommitted(true);
          setSeekValue(value);
          void runPlaybackCommand(() => seekPlayback(value));
        }}
        max={durationMs}
        step={PLAYER_SEEK_STEP_MS}
        disabled={!hasTrack || durationMs === 0}
        className="h-3 flex-1"
      />
      <span>{formatDuration(durationMs)}</span>
    </div>
  );
}

function PlayerBar() {
  const { t } = useI18n();
  const navigate = useNavigate();
  const snapshot = usePlayback();
  const { playback, queue, error } = snapshot;
  const playbackFailure = error ?? playback.error;
  const playbackFailureMessage = playbackFailure
    ? t(playbackErrorMessageKey(playbackFailure))
    : "";
  const current =
    queue.items.find(
      (item) =>
        item.track.id.source === playback.track?.source &&
        item.track.id.nativeId === playback.track?.nativeId
    ) ?? (queue.currentIndex === null ? null : queue.items[queue.currentIndex]);
  const track = current?.track ?? null;
  const hasTrack = playback.track !== null || track !== null;
  const playing = ["playing", "resolving", "buffering"].includes(
    playback.state
  );
  const repeatLabel = t(`Music.player.mode.${queue.mode}`);

  return (
    <footer className="bg-background grid h-20 shrink-0 grid-cols-[minmax(0,1fr)_auto_minmax(0,1fr)] items-center gap-4 border-t px-4 max-[700px]:gap-2 max-[700px]:px-2">
      <div className="flex min-w-0 items-center gap-3">
        <Tooltip content={t("Music.nav.nowPlaying")}>
          <span className="inline-flex shrink-0">
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="bg-muted text-muted-foreground hover:bg-accent size-12 overflow-hidden rounded-md p-0 disabled:opacity-100"
              aria-label={t("Music.nav.nowPlaying")}
              disabled={!track}
              onClick={() => navigate("/now-playing")}
            >
              {track ? (
                <CoverImage
                  source={track.id.source}
                  url={track.album?.coverUrl ?? null}
                  kind="track"
                  className="size-full"
                />
              ) : (
                <Music2 className="size-5" />
              )}
            </Button>
          </span>
        </Tooltip>
        <div className="min-w-0">
          <p className="truncate text-sm font-medium" title={track?.title}>
            {track?.title ?? t("Music.player.noTrack")}
          </p>
          <p
            className="text-muted-foreground truncate text-xs"
            title={track?.artists.map((artist) => artist.name).join(", ")}
          >
            {track?.artists.map((artist) => artist.name).join(", ") || "oaic"}
          </p>
        </div>
      </div>

      <div className="flex w-64 flex-col items-center gap-1.5 max-[700px]:w-52">
        <div className="flex items-center gap-1">
          <PlayerButton
            label={t("Music.player.shuffle")}
            disabled={queue.items.length === 0}
            pressed={queue.mode === "shuffle"}
            onClick={() =>
              void runPlaybackCommand(() =>
                setPlaybackMode(
                  queue.mode === "shuffle" ? "sequential" : "shuffle"
                )
              )
            }
          >
            <Shuffle />
          </PlayerButton>
          <PlayerButton
            label={t("Music.player.previous")}
            disabled={queue.items.length === 0}
            onClick={() => void playPreviousTrack()}
          >
            <SkipBack />
          </PlayerButton>
          <PlayerButton
            label={playing ? t("Music.player.pause") : t("Music.player.play")}
            disabled={queue.items.length === 0}
            onClick={() => void togglePlayback(snapshot)}
          >
            {playing ? <Pause /> : <Play />}
          </PlayerButton>
          <PlayerButton
            label={t("Music.player.next")}
            disabled={queue.items.length === 0}
            onClick={() => void playNextTrack()}
          >
            <SkipForward />
          </PlayerButton>
          <PlayerButton
            label={repeatLabel}
            disabled={queue.items.length === 0}
            pressed={queue.mode === "loop" || queue.mode === "repeat_one"}
            onClick={() => {
              const mode =
                queue.mode === "repeat_one"
                  ? "sequential"
                  : queue.mode === "loop"
                    ? "repeat_one"
                    : "loop";
              void runPlaybackCommand(() => setPlaybackMode(mode));
            }}
          >
            {queue.mode === "repeat_one" ? <Repeat1 /> : <Repeat2 />}
          </PlayerButton>
        </div>
        <PlayerProgress
          hasTrack={hasTrack}
          playback={playback}
          playbackFailure={playbackFailure}
          track={track}
        />
      </div>

      <div className="flex min-w-0 items-center justify-end gap-1">
        {playbackFailure ? (
          <Tooltip content={playbackFailureMessage}>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="text-destructive size-8"
              aria-label={playbackFailureMessage}
              disabled={!track}
              onClick={() => {
                if (track) navigate(detailPath("track", track.id));
              }}
            >
              <AlertCircle className="size-4" />
            </Button>
          </Tooltip>
        ) : null}
        <PlayerVolume volume={snapshot.volume} />
        <QueueHoverCard />
      </div>
    </footer>
  );
}

export default function MusicShell({ children }: { children: ReactNode }) {
  const location = useLocation();
  const viewportRef = useRef<HTMLDivElement>(null);
  const scrollPositions = useRef(new Map<string, number>());

  useLayoutEffect(() => {
    const frame = requestAnimationFrame(() => {
      if (viewportRef.current) {
        viewportRef.current.scrollTop =
          scrollPositions.current.get(location.pathname) ?? 0;
      }
    });
    return () => cancelAnimationFrame(frame);
  }, [location.pathname]);

  return (
    <div className="app-body">
      <div className="flex min-h-0 flex-1">
        <MusicNavigation />
        <div className="bg-background min-w-0 flex-1">
          <ScrollArea
            className="h-full w-full"
            viewportRef={viewportRef}
            onViewportScroll={(event) => {
              scrollPositions.current.set(
                location.pathname,
                event.currentTarget.scrollTop
              );
            }}
          >
            {children}
          </ScrollArea>
        </div>
      </div>
      <PlayerBar />
    </div>
  );
}
