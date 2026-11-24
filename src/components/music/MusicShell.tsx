import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { NavLink, useLocation, useNavigate } from "react-router";
import {
  Download,
  Home,
  Library,
  ListMusic,
  Music2,
  Play,
  Repeat2,
  Shuffle,
  SkipBack,
  SkipForward,
  Volume2,
  VolumeX,
  type LucideIcon,
} from "lucide-react";

import { useI18n } from "@/composables";
import { Tooltip } from "@/components/framework/Tooltip";
import { Button } from "@/components/ui/button";
import { ScrollArea } from "@/components/ui/scroll-area";
import {
  HoverCard,
  HoverCardContent,
  HoverCardTrigger,
} from "@/components/ui/hover-card";
import { Slider } from "@/components/ui/slider";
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
}: {
  label: string;
  children: ReactNode;
  disabled?: boolean;
  onClick?: () => void;
}) {
  return (
    <Tooltip content={label}>
      <span className="inline-flex">
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className="size-8"
          aria-label={label}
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
        <div className="flex min-h-36 flex-col items-center justify-center gap-3 px-6 text-center">
          <ListMusic className="text-muted-foreground size-7" />
          <p className="text-sm font-medium">{t("Music.queue.empty")}</p>
        </div>
        <div className="border-t p-3">
          <Button type="button" variant="outline" className="w-full" disabled>
            {t("Music.queue.clear")}
          </Button>
        </div>
      </HoverCardContent>
    </HoverCard>
  );
}

function PlayerBar() {
  const { t } = useI18n();
  const navigate = useNavigate();
  const [volume, setVolume] = useState(70);
  const [muted, setMuted] = useState(false);

  return (
    <footer className="bg-background grid h-20 shrink-0 grid-cols-[minmax(0,1fr)_auto_minmax(0,1fr)] items-center gap-4 border-t px-4">
      <div className="flex min-w-0 items-center gap-3">
        <Tooltip content={t("Music.nav.nowPlaying")}>
          <span className="inline-flex shrink-0">
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="bg-muted text-muted-foreground hover:bg-accent size-12 rounded-md disabled:opacity-100"
              aria-label={t("Music.nav.nowPlaying")}
              disabled
              onClick={() => navigate("/now-playing")}
            >
              <Music2 className="size-5" />
            </Button>
          </span>
        </Tooltip>
        <div className="min-w-0">
          <p className="truncate text-sm font-medium">
            {t("Music.player.noTrack")}
          </p>
          <p className="text-muted-foreground truncate text-xs">oaic</p>
        </div>
      </div>

      <div className="flex w-64 flex-col items-center gap-1.5 max-[700px]:w-52">
        <div className="flex items-center gap-1">
          <PlayerButton label={t("Music.player.shuffle")} disabled>
            <Shuffle />
          </PlayerButton>
          <PlayerButton label={t("Music.player.previous")} disabled>
            <SkipBack />
          </PlayerButton>
          <PlayerButton label={t("Music.player.play")} disabled>
            <Play />
          </PlayerButton>
          <PlayerButton label={t("Music.player.next")} disabled>
            <SkipForward />
          </PlayerButton>
          <PlayerButton label={t("Music.player.repeat")} disabled>
            <Repeat2 />
          </PlayerButton>
        </div>
        <div className="text-muted-foreground flex w-full items-center gap-2 text-xs tabular-nums">
          <span>0:00</span>
          <Slider
            aria-label={t("Music.player.progress")}
            value={[0]}
            max={100}
            disabled
            className="h-3 flex-1"
          />
          <span>0:00</span>
        </div>
      </div>

      <div className="flex min-w-0 items-center justify-end gap-1">
        <PlayerButton
          label={muted ? t("Music.player.unmute") : t("Music.player.mute")}
          onClick={() => setMuted((value) => !value)}
        >
          {muted || volume === 0 ? <VolumeX /> : <Volume2 />}
        </PlayerButton>
        <Slider
          aria-label={t("Music.player.volume")}
          value={[muted ? 0 : volume]}
          onValueChange={([value]) => {
            setVolume(value);
            setMuted(value === 0);
          }}
          max={100}
          className="mr-2 w-20 max-[900px]:hidden"
        />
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
