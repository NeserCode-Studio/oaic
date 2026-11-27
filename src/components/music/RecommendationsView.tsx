import { useEffect, useState } from "react";
import { Sparkles } from "lucide-react";

import { useI18n } from "@/composables";
import { VirtualSearchResults } from "@/components/music/VirtualSearchResults";
import { getRecommendations } from "@/lib/music-api";
import { MusicEmptyState } from "@/views/music/MusicPage";
import type { MusicSource, RecommendationFeed } from "@/shared/music";

const RECOMMENDATION_PAGE_SIZE = 20;

export function RecommendationsView({ source }: { source: MusicSource }) {
  const { t } = useI18n();
  const [feed, setFeed] = useState<RecommendationFeed | null>(null);
  const [error, setError] = useState(false);
  const [loading, setLoading] = useState(true);

  useEffect(() => {
    let active = true;
    setLoading(true);
    setError(false);
    void getRecommendations(source, {
      page: 1,
      limit: RECOMMENDATION_PAGE_SIZE,
    })
      .then((value) => {
        if (active) setFeed(value);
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
  }, [source]);

  return (
    <section className="flex flex-col gap-3" aria-busy={loading}>
      <h2 className="flex items-center gap-2 text-sm font-medium">
        <Sparkles className="size-4" />
        {feed?.title ?? t("Music.optional.recommendations.title")}
      </h2>
      {feed?.reason ? (
        <p className="text-muted-foreground text-xs break-words">
          {feed.reason}
        </p>
      ) : null}
      {feed && feed.tracks.items.length > 0 ? (
        <VirtualSearchResults
          rows={feed.tracks.items.map((item) => ({ kind: "track", item }))}
        />
      ) : !loading && !error ? (
        <MusicEmptyState icon={Sparkles} title={t("Music.optional.empty")} />
      ) : null}
      {error && !loading ? (
        <p className="text-destructive text-sm" role="alert">
          {t("Music.optional.failed")}
        </p>
      ) : null}
    </section>
  );
}
