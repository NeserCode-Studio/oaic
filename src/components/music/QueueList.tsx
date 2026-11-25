import { ArrowDown, ArrowUp, ListMusic, Play, X } from "lucide-react";

import { ProviderLogo } from "@/components/music/ProviderLogo";
import { formatDuration } from "@/components/music/search-model";
import { Tooltip } from "@/components/framework/Tooltip";
import { Button } from "@/components/ui/button";
import { useI18n } from "@/composables";
import {
  playQueueItem,
  removeQueueItem,
  reorderQueueItem,
} from "@/lib/music-api";
import { runPlaybackCommand, usePlayback } from "@/lib/playback-store";
import { cn } from "@/lib/utils";

export function QueueList({ compact = false }: { compact?: boolean }) {
  const { t } = useI18n();
  const { queue } = usePlayback();

  if (queue.items.length === 0) {
    return (
      <div className="text-muted-foreground flex min-h-36 flex-col items-center justify-center gap-3 px-6 text-center">
        <ListMusic className="size-7" />
        <p className="text-sm">{t("Music.queue.empty")}</p>
      </div>
    );
  }

  return (
    <div role="list" aria-label={t("Music.queue.title")}>
      {queue.items.map((item, index) => {
        const current = queue.currentIndex === index;
        return (
          <div
            key={item.queueId}
            role="listitem"
            aria-current={current ? "true" : undefined}
            className={cn(
              "group flex min-w-0 items-center gap-2 px-3 py-2",
              current && "bg-accent/60"
            )}
          >
            <ProviderLogo
              source={item.track.id.source}
              className="size-4 shrink-0"
            />
            <button
              type="button"
              className="focus-visible:ring-ring min-w-0 flex-1 rounded-sm text-left focus-visible:ring-2 focus-visible:outline-none"
              aria-label={`${t("Music.queue.playItem")}: ${item.track.title}`}
              onClick={() =>
                void runPlaybackCommand(() => playQueueItem(item.queueId))
              }
            >
              <span className="flex items-center gap-1.5">
                {current ? <Play className="size-3 shrink-0" /> : null}
                <span className="truncate text-sm font-medium">
                  {item.track.title}
                </span>
              </span>
              <span className="text-muted-foreground mt-0.5 flex items-center gap-2 text-xs">
                <span className="min-w-0 flex-1 truncate">
                  {item.track.artists.map((artist) => artist.name).join(", ") ||
                    item.track.album?.name ||
                    "oaic"}
                </span>
                <span className="shrink-0 tabular-nums">
                  {formatDuration(item.track.durationMs)}
                </span>
              </span>
            </button>
            {!compact ? (
              <div className="flex shrink-0 items-center">
                <Tooltip content={t("Music.queue.moveUp")}>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon"
                    className="size-7"
                    aria-label={t("Music.queue.moveUp")}
                    disabled={index === 0}
                    onClick={() =>
                      void runPlaybackCommand(() =>
                        reorderQueueItem(item.queueId, index - 1)
                      )
                    }
                  >
                    <ArrowUp />
                  </Button>
                </Tooltip>
                <Tooltip content={t("Music.queue.moveDown")}>
                  <Button
                    type="button"
                    variant="ghost"
                    size="icon"
                    className="size-7"
                    aria-label={t("Music.queue.moveDown")}
                    disabled={index === queue.items.length - 1}
                    onClick={() =>
                      void runPlaybackCommand(() =>
                        reorderQueueItem(item.queueId, index + 1)
                      )
                    }
                  >
                    <ArrowDown />
                  </Button>
                </Tooltip>
              </div>
            ) : null}
            <Tooltip content={t("Music.queue.remove")}>
              <Button
                type="button"
                variant="ghost"
                size="icon"
                className="size-7 shrink-0"
                aria-label={t("Music.queue.remove")}
                onClick={() =>
                  void runPlaybackCommand(() => removeQueueItem(item.queueId))
                }
              >
                <X />
              </Button>
            </Tooltip>
          </div>
        );
      })}
    </div>
  );
}
