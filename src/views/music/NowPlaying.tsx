import { useCallback, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import {
  ChevronDown,
  Music2,
  PanelLeftClose,
  PanelLeftOpen,
} from "lucide-react";
import { Link, useLocation, useNavigate } from "react-router";

import { useI18n } from "@/composables";
import { CoverImage } from "@/components/music/CoverImage";
import { LyricsView } from "@/components/music/LyricsView";
import { ProviderLogo } from "@/components/music/ProviderLogo";
import { detailPath, formatDuration } from "@/components/music/search-model";
import { Tooltip } from "@/components/framework/Tooltip";
import { Button } from "@/components/ui/button";
import { usePlayback } from "@/lib/playback-store";
import { MusicEmptyState } from "./MusicPage";

type OverlayStage = "enter" | "open" | "closing";

export default function NowPlaying() {
  const { t } = useI18n();
  const navigate = useNavigate();
  const location = useLocation();
  const snapshot = usePlayback();
  const [stage, setStage] = useState<OverlayStage>("enter");
  const [sidePanelVisible, setSidePanelVisible] = useState(true);
  const closeTimer = useRef<number | null>(null);
  const closing = useRef(false);
  const current =
    snapshot.queue.currentIndex === null
      ? null
      : snapshot.queue.items[snapshot.queue.currentIndex];
  const track =
    current?.track ??
    snapshot.queue.items.find(
      (item) =>
        item.track.id.source === snapshot.playback.track?.source &&
        item.track.id.nativeId === snapshot.playback.track?.nativeId
    )?.track ??
    null;

  useEffect(() => {
    const frame = requestAnimationFrame(() => setStage("open"));
    return () => {
      cancelAnimationFrame(frame);
      if (closeTimer.current !== null) {
        window.clearTimeout(closeTimer.current);
      }
    };
  }, []);

  const goBack = useCallback(() => {
    if (location.key === "default") navigate("/");
    else navigate(-1);
  }, [location.key, navigate]);

  const close = useCallback(() => {
    if (closing.current) return;
    closing.current = true;
    setStage("closing");
    const reducedMotion = window.matchMedia(
      "(prefers-reduced-motion: reduce)"
    ).matches;
    closeTimer.current = window.setTimeout(goBack, reducedMotion ? 0 : 220);
  }, [goBack]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      close();
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [close]);

  const overlay = (
    <section
      className="now-playing-overlay text-foreground bg-background fixed inset-x-0 top-8 bottom-20 z-40 overflow-hidden"
      data-stage={stage}
      role="dialog"
      aria-modal="true"
      aria-label={t("Music.nav.nowPlaying")}
    >
      {track ? (
        <div className="pointer-events-none absolute inset-0 overflow-hidden">
          <CoverImage
            source={track.id.source}
            url={track.album?.coverUrl ?? null}
            kind="track"
            className="absolute inset-0 size-full scale-125 opacity-55 blur-3xl saturate-150"
          />
          <div className="bg-background/65 absolute inset-0" />
          <div className="from-background/20 via-background/45 to-background/85 absolute inset-0 bg-gradient-to-b" />
        </div>
      ) : null}

      <div className="absolute top-3 left-3 z-20 flex items-center gap-2">
        <Tooltip content={t("Music.player.back")}>
          <Button
            type="button"
            variant="ghost"
            size="icon"
            className="bg-background/20 text-foreground/70 hover:bg-background/35 hover:text-foreground size-9 rounded-full backdrop-blur-md"
            aria-label={t("Music.player.back")}
            autoFocus
            onClick={close}
          >
            <ChevronDown className="size-5" />
          </Button>
        </Tooltip>
        <div className="hidden min-[1100px]:block">
          <Tooltip
            content={t(
              sidePanelVisible
                ? "Music.player.hideTrackInfo"
                : "Music.player.showTrackInfo"
            )}
          >
            <Button
              type="button"
              variant="ghost"
              size="icon"
              className="bg-background/20 text-foreground/70 hover:bg-background/35 hover:text-foreground size-9 rounded-full backdrop-blur-md"
              aria-label={t(
                sidePanelVisible
                  ? "Music.player.hideTrackInfo"
                  : "Music.player.showTrackInfo"
              )}
              aria-expanded={sidePanelVisible}
              aria-controls="now-playing-side-panel"
              onClick={() => setSidePanelVisible((visible) => !visible)}
            >
              {sidePanelVisible ? (
                <PanelLeftClose className="size-5" />
              ) : (
                <PanelLeftOpen className="size-5" />
              )}
            </Button>
          </Tooltip>
        </div>
      </div>

      <div className="now-playing-content relative flex h-full min-h-0 flex-col px-5 py-5 min-[1100px]:px-12 min-[1100px]:py-10">
        {track ? (
          <div
            className="now-playing-layout"
            data-side-panel={sidePanelVisible ? "visible" : "hidden"}
          >
            <div className="now-playing-side-panel-frame hidden min-h-0 min-w-0 overflow-hidden min-[1100px]:block">
              <section
                id="now-playing-side-panel"
                aria-hidden={!sidePanelVisible}
                inert={!sidePanelVisible}
                className="now-playing-side-panel flex h-full w-96 min-w-0 flex-col items-center justify-center gap-7"
              >
                <Link
                  to={detailPath("track", track.id)}
                  title={track.title}
                  className="focus-visible:ring-ring w-full max-w-88 overflow-hidden rounded-2xl shadow-2xl transition-transform duration-300 hover:scale-[1.015] focus-visible:ring-2 focus-visible:outline-none"
                >
                  <CoverImage
                    source={track.id.source}
                    url={track.album?.coverUrl ?? null}
                    kind="track"
                    className="aspect-square w-full"
                  />
                </Link>

                <div className="flex w-full max-w-88 flex-col items-center gap-2 text-center">
                  <h1 className="max-w-full text-2xl font-semibold break-words">
                    {track.title}
                  </h1>
                  <p className="text-foreground/60 max-w-full truncate text-sm">
                    {track.artists.map((artist, index) => (
                      <span key={artist.id.nativeId}>
                        {index > 0 ? ", " : null}
                        <Link
                          to={detailPath("artist", artist.id)}
                          className="hover:text-foreground focus-visible:ring-ring rounded-sm hover:underline focus-visible:ring-2 focus-visible:outline-none"
                        >
                          {artist.name}
                        </Link>
                      </span>
                    ))}
                    {track.album ? (
                      <>
                        <span aria-hidden="true"> / </span>
                        <Link
                          to={detailPath("album", track.album.id)}
                          className="hover:text-foreground focus-visible:ring-ring rounded-sm hover:underline focus-visible:ring-2 focus-visible:outline-none"
                        >
                          {track.album.name}
                        </Link>
                      </>
                    ) : null}
                  </p>
                  <div className="text-foreground/45 flex items-center gap-2 text-[11px]">
                    <ProviderLogo
                      source={track.id.source}
                      className="size-3.5"
                    />
                    <span>{t(`Music.source.${track.id.source}`)}</span>
                    <span className="tabular-nums">
                      {formatDuration(track.durationMs)}
                    </span>
                  </div>
                </div>
              </section>
            </div>

            <section className="flex min-h-0 min-w-0 flex-col">
              <LyricsView trackId={track.id} immersive />
            </section>
          </div>
        ) : (
          <div className="flex min-h-0 flex-1 items-center justify-center px-6 pb-10">
            <MusicEmptyState icon={Music2} title={t("Music.player.noTrack")} />
          </div>
        )}
      </div>
    </section>
  );

  return createPortal(overlay, document.body);
}
