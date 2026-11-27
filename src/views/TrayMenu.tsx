import { useEffect, useCallback, useRef } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";

import { useI18n } from "@/composables";
import { WindowUtils } from "@/lib/window.utils";
import { CoverImage } from "@/components/music/CoverImage";

import {
  Info,
  Settings,
  LogOut,
  Pause,
  Play,
  SkipBack,
  SkipForward,
  Music2,
} from "lucide-react";

import { Button } from "@/components/ui/button";
import { Tooltip } from "@/components/framework/Tooltip";
import {
  playNextTrack,
  playPreviousTrack,
  togglePlayback,
  usePlayback,
  usePlaybackProgress,
} from "@/lib/playback-store";

type MenuAction = "about" | "settings" | "quit";

function formatTime(milliseconds: number) {
  const totalSeconds = Math.max(0, Math.floor(milliseconds / 1000));
  const minutes = Math.floor(totalSeconds / 60);
  const seconds = totalSeconds % 60;
  return `${minutes}:${seconds.toString().padStart(2, "0")}`;
}

const menuItems: { action: MenuAction; icon: typeof Info; labelKey: string }[] =
  [
    { action: "about", icon: Info, labelKey: "Tray.menu.about" },
    { action: "settings", icon: Settings, labelKey: "Tray.menu.settings" },
    { action: "quit", icon: LogOut, labelKey: "Tray.menu.quit" },
  ];

function MiniProgress({
  durationMs,
  loading,
}: {
  durationMs: number;
  loading: boolean;
}) {
  const { t } = useI18n();
  const progress = usePlaybackProgress();
  const resolvedDurationMs = progress.durationMs || durationMs;
  const percent =
    resolvedDurationMs > 0
      ? Math.min(100, (progress.positionMs / resolvedDurationMs) * 100)
      : 0;
  const bufferedPercent =
    resolvedDurationMs > 0
      ? Math.min(
          100,
          ((progress.positionMs + progress.bufferedMs) / resolvedDurationMs) *
            100
        )
      : 0;

  return (
    <>
      <div
        className="bg-muted relative h-1.5 rounded-full"
        role="progressbar"
        aria-label={t("Music.player.progress")}
        aria-valuemin={0}
        aria-valuemax={100}
        aria-valuenow={Math.round(percent)}
        aria-busy={loading || undefined}
      >
        <div
          aria-hidden="true"
          className="bg-muted-foreground/30 absolute inset-y-0 left-0 rounded-full transition-[width] duration-150 ease-linear"
          style={{ width: `${bufferedPercent}%` }}
        />
        {loading ? (
          <div
            aria-hidden="true"
            className="bg-primary absolute top-1/2 size-1 -translate-x-1/2 -translate-y-1/2 rounded-full"
            style={{ left: `${percent}%` }}
          >
            <span className="slider-loading-ring" />
          </div>
        ) : null}
        <div
          className="bg-primary relative h-full rounded-full"
          style={{ width: `${percent}%` }}
        />
      </div>
      <div className="mt-1.5 flex items-center justify-between text-xs tabular-nums">
        <span className="text-muted-foreground">
          {formatTime(progress.positionMs)}
        </span>
        <span className="text-muted-foreground">
          {formatTime(resolvedDurationMs)}
        </span>
      </div>
    </>
  );
}

export default function TrayMenu() {
  const { t } = useI18n();
  const playback = usePlayback();
  const trayWin = useRef(getCurrentWindow());
  const menuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const win = trayWin.current;
    win.hide();

    const onBlur = () => {
      win.hide();
    };
    window.addEventListener("blur", onBlur);

    const unlisten = win.onFocusChanged((focused) => {
      if (!focused) onBlur();
    });
    return () => {
      window.removeEventListener("blur", onBlur);
      unlisten.then((fn) => fn?.());
    };
  }, []);

  const openMain = useCallback(async (path: string) => {
    const mainWin = await WindowUtils.getWindowByLabel("main");
    if (mainWin) await mainWin.emit("navigate", path);
    await WindowUtils.showAndFocus("main");
    await trayWin.current.hide();
  }, []);

  const handleAction = useCallback(
    async (action: MenuAction) => {
      switch (action) {
        case "about": {
          await openMain("/about");
          break;
        }
        case "settings": {
          await openMain("/settings");
          break;
        }
        case "quit": {
          await WindowUtils.windowsQuit();
          break;
        }
      }
    },
    [openMain]
  );

  const current =
    playback.queue.currentIndex === null
      ? null
      : playback.queue.items[playback.queue.currentIndex];
  const track = current?.track ?? null;
  const playing = ["playing", "resolving", "buffering"].includes(
    playback.playback.state
  );
  const disabled = playback.queue.items.length === 0;
  const durationMs = track?.durationMs ?? 0;

  return (
    <div
      ref={menuRef}
      className="bg-popover text-popover-foreground h-[320px] w-[300px] overflow-hidden select-none"
    >
      <div className="flex h-[190px] flex-col px-4 py-3">
        <div className="flex min-w-0 items-start gap-3">
          <Tooltip content={t("Music.nav.nowPlaying")}>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="bg-muted text-muted-foreground hover:bg-accent size-16 overflow-hidden rounded-md p-0 disabled:opacity-100"
              aria-label={t("Music.nav.nowPlaying")}
              disabled={!track}
              onClick={() => void openMain("/now-playing")}
            >
              {track ? (
                <CoverImage
                  source={track.id.source}
                  url={track.album?.coverUrl ?? null}
                  kind="track"
                  className="size-full"
                />
              ) : (
                <Music2 className="size-6" />
              )}
            </Button>
          </Tooltip>
          <div className="flex min-w-0 flex-1 flex-col justify-center gap-1">
            <p className="truncate text-sm font-medium" title={track?.title}>
              {track?.title ?? t("Music.player.noTrack")}
            </p>
            <p
              className="text-muted-foreground truncate text-xs"
              title={track?.artists.map((artist) => artist.name).join(", ")}
            >
              {track?.artists.map((artist) => artist.name).join(", ") || "oaic"}
            </p>
            <MiniProgress
              durationMs={durationMs}
              loading={
                playback.playback.state === "resolving" ||
                playback.playback.state === "buffering"
              }
            />
          </div>
        </div>
        <div className="mt-2 flex items-center justify-center gap-1">
          <Tooltip content={t("Music.player.previous")}>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="size-9"
              aria-label={t("Music.player.previous")}
              disabled={disabled}
              onClick={() => void playPreviousTrack()}
            >
              <SkipBack />
            </Button>
          </Tooltip>
          <Tooltip
            content={playing ? t("Music.player.pause") : t("Music.player.play")}
          >
            <Button
              type="button"
              variant="secondary"
              size="icon"
              className="size-10"
              aria-label={
                playing ? t("Music.player.pause") : t("Music.player.play")
              }
              disabled={disabled}
              onClick={() => void togglePlayback(playback)}
            >
              {playing ? <Pause /> : <Play />}
            </Button>
          </Tooltip>
          <Tooltip content={t("Music.player.next")}>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="size-9"
              aria-label={t("Music.player.next")}
              disabled={disabled}
              onClick={() => void playNextTrack()}
            >
              <SkipForward />
            </Button>
          </Tooltip>
        </div>
      </div>
      <div className="flex-1 border-t py-1">
        {menuItems.map((item, index) => {
          const Icon = item.icon;
          const isLast = index === menuItems.length - 1;
          return (
            <div key={item.action}>
              <button
                onClick={() => handleAction(item.action)}
                className="hover:bg-accent hover:text-accent-foreground focus-visible:ring-ring flex w-full items-center gap-3 px-3 py-2 text-sm transition-colors focus-visible:ring-2 focus-visible:outline-none"
              >
                <Icon className="h-4 w-4 shrink-0" />
                <span>{t(item.labelKey)}</span>
              </button>
              {index === 0 && !isLast && (
                <div className="bg-border mx-3 my-1 h-px" />
              )}
            </div>
          );
        })}
      </div>
    </div>
  );
}
