import { useEffect, useState } from "react";
import { MonitorPlay } from "lucide-react";

import { useI18n } from "@/composables";
import { CoverImage } from "@/components/music/CoverImage";
import { formatDuration } from "@/components/music/search-model";
import { getTrackMv } from "@/lib/music-api";
import { MusicEmptyState } from "@/views/music/MusicPage";
import type { MvDetail, SourceTrackId } from "@/shared/music";

export function TrackMvView({ trackId }: { trackId: SourceTrackId }) {
  const { t } = useI18n();
  const [mv, setMv] = useState<MvDetail | null>(null);
  const [error, setError] = useState(false);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    let active = true;
    setLoading(true);
    setError(false);
    void getTrackMv(trackId)
      .then((value) => {
        if (active) setMv(value);
      })
      .catch(() => {
        if (active) setError(true);
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [trackId]);

  if (loading) return null;
  if (error || !mv) {
    return (
      <MusicEmptyState icon={MonitorPlay} title={t("Music.optional.failed")} />
    );
  }

  return (
    <section className="flex flex-col gap-3">
      <h2 className="flex items-center gap-2 text-sm font-medium">
        <MonitorPlay className="size-4" />
        {t("Music.optional.mv.title")}
      </h2>
      <div className="bg-muted/20 flex min-w-0 items-center gap-4 rounded-lg p-4">
        <CoverImage
          source={mv.id.source}
          url={mv.coverUrl}
          kind="track"
          className="size-20 rounded-md"
        />
        <div className="min-w-0 flex-1">
          <p className="text-sm font-medium break-words">{mv.title}</p>
          <p className="text-muted-foreground mt-1 text-xs break-words">
            {mv.artists.map((artist) => artist.name).join(", ")}
          </p>
          <p className="text-muted-foreground mt-1 text-xs tabular-nums">
            {formatDuration(mv.durationMs)}
          </p>
        </div>
      </div>
    </section>
  );
}
