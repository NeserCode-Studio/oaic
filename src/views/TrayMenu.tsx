import { useEffect, useCallback, useRef } from "react";
import { getCurrentWindow, PhysicalSize } from "@tauri-apps/api/window";

import { useI18n } from "@/composables";
import { WindowUtils } from "@/lib/window.utils";

import {
  Info,
  Settings,
  LogOut,
  Pause,
  Play,
  SkipBack,
  SkipForward,
} from "lucide-react";

import { Button } from "@/components/ui/button";
import { Tooltip } from "@/components/framework/Tooltip";
import {
  playNextTrack,
  playPreviousTrack,
  togglePlayback,
  usePlayback,
} from "@/lib/playback-store";

type MenuAction = "about" | "settings" | "quit";

const menuItems: { action: MenuAction; icon: typeof Info; labelKey: string }[] =
  [
    { action: "about", icon: Info, labelKey: "Tray.menu.about" },
    { action: "settings", icon: Settings, labelKey: "Tray.menu.settings" },
    { action: "quit", icon: LogOut, labelKey: "Tray.menu.quit" },
  ];

export default function TrayMenu() {
  const { t } = useI18n();
  const playback = usePlayback();
  const trayWin = useRef(getCurrentWindow());
  const menuRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const win = trayWin.current;
    win.hide();

    if (menuRef.current) {
      const h = menuRef.current.scrollHeight;
      if (h > 0) win.setSize(new PhysicalSize(220, h));
    }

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

  const handleAction = useCallback(async (action: MenuAction) => {
    const win = trayWin.current;
    switch (action) {
      case "about": {
        const mainWin = await WindowUtils.getWindowByLabel("main");
        if (mainWin) await mainWin.emit("navigate", "/about");
        await WindowUtils.showAndFocus("main");
        break;
      }
      case "settings": {
        const mainWin = await WindowUtils.getWindowByLabel("main");
        if (mainWin) await mainWin.emit("navigate", "/settings");
        await WindowUtils.showAndFocus("main");
        break;
      }
      case "quit": {
        await WindowUtils.windowsQuit();
        break;
      }
    }
    await win.hide();
  }, []);

  const current =
    playback.queue.currentIndex === null
      ? null
      : playback.queue.items[playback.queue.currentIndex];
  const playing = ["playing", "resolving", "buffering"].includes(
    playback.playback.state
  );
  const disabled = playback.queue.items.length === 0;

  return (
    <div
      ref={menuRef}
      className="bg-popover text-popover-foreground w-full select-none"
    >
      <div className="border-b px-3 py-3">
        <p className="truncate text-sm font-medium">
          {current?.track.title ?? t("Music.player.noTrack")}
        </p>
        <p className="text-muted-foreground mt-0.5 truncate text-xs">
          {current?.track.artists.map((artist) => artist.name).join(", ") ||
            "oaic"}
        </p>
        <div className="mt-2 flex items-center justify-center gap-1">
          <Tooltip content={t("Music.player.previous")}>
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="size-8"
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
              variant="ghost"
              size="icon"
              className="size-8"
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
              className="size-8"
              aria-label={t("Music.player.next")}
              disabled={disabled}
              onClick={() => void playNextTrack()}
            >
              <SkipForward />
            </Button>
          </Tooltip>
        </div>
      </div>
      <div className="py-1">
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
