import { ArrowLeft, Music2, Pause, Play } from "lucide-react";
import { useLocation, useNavigate } from "react-router";

import { useI18n } from "@/composables";
import { CoverImage } from "@/components/music/CoverImage";
import { ProviderLogo } from "@/components/music/ProviderLogo";
import { formatDuration } from "@/components/music/search-model";
import { Tooltip } from "@/components/framework/Tooltip";
import { Button } from "@/components/ui/button";
import {
  togglePlayback,
  usePlayback,
  usePlaybackProgress,
} from "@/lib/playback-store";
import { MusicEmptyState, MusicPage } from "./MusicPage";

function NowPlayingProgress({ trackDurationMs }: { trackDurationMs: number }) {
  const progress = usePlaybackProgress();

  return (
    <p className="text-muted-foreground text-xs tabular-nums">
      {formatDuration(progress.positionMs)} /{" "}
      {formatDuration(progress.durationMs || trackDurationMs)}
    </p>
  );
}

export default function NowPlaying() {
  const { t } = useI18n();
  const navigate = useNavigate();
  const location = useLocation();
  const snapshot = usePlayback();
  const current =
    snapshot.queue.currentIndex === null
      ? null
      : snapshot.queue.items[snapshot.queue.currentIndex];
  const track = current?.track ?? null;
  const playing = ["playing", "resolving", "buffering"].includes(
    snapshot.playback.state
  );

  const goBack = () => {
    if (location.key === "default") navigate("/");
    else navigate(-1);
  };

  return (
    <MusicPage
      title={t("Music.nav.nowPlaying")}
      leading={
        <Tooltip content={t("Music.player.back")}>
          <Button
            type="button"
            variant="ghost"
            size="icon"
            className="size-8"
            aria-label={t("Music.player.back")}
            onClick={goBack}
          >
            <ArrowLeft />
          </Button>
        </Tooltip>
      }
    >
      {track ? (
        <section className="mx-auto flex w-full max-w-xl flex-col items-center gap-6 py-8 text-center">
          <CoverImage
            source={track.id.source}
            url={track.album?.coverUrl ?? null}
            kind="track"
            className="size-64 rounded-md shadow-lg"
          />
          <div className="flex min-w-0 flex-col items-center gap-2">
            <ProviderLogo source={track.id.source} className="size-5" />
            <h2 className="max-w-full text-2xl font-semibold break-words">
              {track.title}
            </h2>
            <p className="text-muted-foreground text-sm break-words">
              {track.artists.map((artist) => artist.name).join(", ")}
            </p>
            {track.album ? (
              <p className="text-muted-foreground text-sm break-words">
                {track.album.name}
              </p>
            ) : null}
          </div>
          <Button
            type="button"
            size="lg"
            onClick={() => void togglePlayback(snapshot)}
          >
            {playing ? <Pause /> : <Play />}
            {playing ? t("Music.player.pause") : t("Music.player.play")}
          </Button>
          <NowPlayingProgress trackDurationMs={track.durationMs} />
        </section>
      ) : (
        <MusicEmptyState icon={Music2} title={t("Music.player.noTrack")} />
      )}
    </MusicPage>
  );
}
