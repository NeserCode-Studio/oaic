import { useEffect, useState } from "react";
import { ChevronLeft, ChevronRight, MessageCircle } from "lucide-react";

import { useI18n } from "@/composables";
import { Button } from "@/components/ui/button";
import { Tooltip } from "@/components/framework/Tooltip";
import { getTrackComments } from "@/lib/music-api";
import { MusicEmptyState } from "@/views/music/MusicPage";
import type { SourceTrackId, TrackComments } from "@/shared/music";

const COMMENT_PAGE_SIZE = 20;

export function TrackCommentsView({ trackId }: { trackId: SourceTrackId }) {
  const { t } = useI18n();
  const [state, setState] = useState<TrackComments | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [page, setPage] = useState(1);

  useEffect(() => {
    let active = true;
    setLoading(true);
    setError(null);
    void getTrackComments(trackId, { page, limit: COMMENT_PAGE_SIZE })
      .then((value) => {
        if (active) setState(value);
      })
      .catch(() => {
        if (active) setError(t("Music.optional.failed"));
      })
      .finally(() => {
        if (active) setLoading(false);
      });
    return () => {
      active = false;
    };
  }, [page, t, trackId]);

  return (
    <section className="flex flex-col gap-3" aria-busy={loading}>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <h2 className="flex items-center gap-2 text-base font-semibold">
          <MessageCircle className="size-4" />
          {t("Music.optional.comments.title")}
          {state?.comments.total != null ? (
            <span className="text-muted-foreground text-xs font-normal tabular-nums">
              {t("Music.optional.comments.count").replace(
                "{count}",
                String(state.comments.total)
              )}
            </span>
          ) : null}
        </h2>
        {state && state.comments.page > 1 ? (
          <div className="flex items-center gap-2">
            <Button
              type="button"
              variant="outline"
              size="icon"
              className="size-8"
              aria-label={t("Music.search.previousPage")}
              disabled={loading}
              onClick={() => setPage((value) => Math.max(1, value - 1))}
            >
              <ChevronLeft />
            </Button>
            <span className="text-muted-foreground text-xs tabular-nums">
              {t("Music.search.page").replace(
                "{page}",
                String(state.comments.page)
              )}
            </span>
            <Button
              type="button"
              variant="outline"
              size="icon"
              className="size-8"
              aria-label={t("Music.search.nextPage")}
              disabled={loading || !state.comments.hasMore}
              onClick={() => setPage((value) => value + 1)}
            >
              <ChevronRight />
            </Button>
          </div>
        ) : state?.comments.hasMore ? (
          <Tooltip content={t("Music.search.nextPage")}>
            <Button
              type="button"
              variant="outline"
              size="icon"
              className="size-8"
              aria-label={t("Music.search.nextPage")}
              disabled={loading}
              onClick={() => setPage((value) => value + 1)}
            >
              <ChevronRight />
            </Button>
          </Tooltip>
        ) : null}
      </div>
      {error ? (
        <p className="text-destructive text-sm" role="alert">
          {error}
        </p>
      ) : null}
      {state && state.comments.items.length > 0 ? (
        <div className="flex flex-col gap-2">
          {state.comments.items.map((comment) => (
            <article
              key={comment.id}
              className="bg-muted/20 rounded-lg px-4 py-3"
            >
              <div className="flex items-baseline justify-between gap-3">
                <p className="text-sm font-medium break-words">
                  {comment.authorName}
                </p>
                <span className="text-muted-foreground shrink-0 text-xs tabular-nums">
                  {t("Music.optional.comments.likes").replace(
                    "{count}",
                    String(comment.likedCount)
                  )}
                </span>
              </div>
              <p className="text-muted-foreground mt-1.5 text-sm leading-6 break-words">
                {comment.content}
              </p>
            </article>
          ))}
        </div>
      ) : !loading && !error ? (
        <MusicEmptyState
          icon={MessageCircle}
          title={t("Music.optional.empty")}
        />
      ) : null}
    </section>
  );
}
