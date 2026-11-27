import { useRef } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import { useNavigate } from "react-router";

import { Badge } from "@/components/ui/badge";
import { Tooltip } from "@/components/framework/Tooltip";
import { TrackContextMenu } from "@/components/music/TrackContextMenu";
import { useI18n } from "@/composables";
import {
  detailPath,
  formatDuration,
  rowKey,
  type SearchRow,
} from "./search-model";
import { ProviderLogo } from "./ProviderLogo";
import { CoverImage } from "./CoverImage";

const ROW_HEIGHT = 72;

function SearchResultRow({ row }: { row: SearchRow }) {
  const { t } = useI18n();
  const navigate = useNavigate();
  const source = t(`Music.source.${row.item.id.source}`);
  let title = row.kind === "track" ? row.item.title : row.item.name;
  let subtitle = "";
  let trailing = "";
  let quality: string | null = null;
  const availability =
    row.kind === "track" &&
    row.item.availability !== "available" &&
    row.item.availability !== "unknown"
      ? row.item.availability
      : null;
  const coverUrl =
    row.kind === "track"
      ? (row.item.album?.coverUrl ?? null)
      : row.kind === "artist"
        ? row.item.avatarUrl
        : row.item.coverUrl;

  if (row.kind === "track") {
    title = row.item.title;
    subtitle = row.item.artists.map((artist) => artist.name).join(", ");
    if (row.item.album) {
      subtitle = `${subtitle} / ${row.item.album.name}`;
    }
    trailing = formatDuration(row.item.durationMs);
    quality = row.item.qualities.some((quality) =>
      ["lossless", "hi_res", "spatial"].includes(quality.level)
    )
      ? t("Music.search.lossless")
      : null;
  } else if (row.kind === "album") {
    subtitle = row.item.releaseDate ?? "";
    trailing =
      row.item.trackCount != null
        ? t("Music.search.trackCount").replace(
            "{count}",
            String(row.item.trackCount)
          )
        : "";
  } else if (row.kind === "playlist") {
    subtitle = row.item.ownerName ?? "";
    trailing =
      row.item.trackCount != null
        ? t("Music.search.trackCount").replace(
            "{count}",
            String(row.item.trackCount)
          )
        : "";
  }

  const content = (
    <button
      type="button"
      className="hover:bg-accent/50 focus-visible:ring-ring flex h-[72px] w-full min-w-0 items-center gap-3 border-b px-3 text-left transition-colors focus-visible:ring-2 focus-visible:outline-none focus-visible:ring-inset"
      aria-label={
        subtitle ? `${title} - ${subtitle} - ${source}` : `${title} - ${source}`
      }
      onClick={() => navigate(detailPath(row.kind, row.item.id))}
    >
      <CoverImage
        source={row.item.id.source}
        url={coverUrl}
        kind={row.kind}
        className={
          row.kind === "artist" ? "size-11 rounded-full" : "size-11 rounded-md"
        }
      />
      <div className="min-w-0 flex-1">
        <div className="flex min-w-0 items-center gap-2">
          <p className="min-w-0 truncate text-sm font-medium" title={title}>
            {title}
          </p>
          {availability ? (
            <Badge variant="outline" className="shrink-0 px-1.5 text-[10px]">
              {t(`Music.availability.${availability}`)}
            </Badge>
          ) : null}
          {quality ? (
            <Badge variant="outline" className="shrink-0 px-1.5 text-[10px]">
              {quality}
            </Badge>
          ) : null}
        </div>
        <p
          className="text-muted-foreground mt-1 truncate text-xs"
          title={subtitle || source}
        >
          {subtitle || source}
        </p>
      </div>
      <div className="flex shrink-0 items-center gap-3">
        {trailing ? (
          <span className="text-muted-foreground text-xs tabular-nums">
            {trailing}
          </span>
        ) : null}
        <Tooltip content={source}>
          <Badge
            variant="secondary"
            className="size-7 p-0 [&>svg]:size-4"
            role="img"
            aria-label={source}
          >
            <ProviderLogo source={row.item.id.source} />
          </Badge>
        </Tooltip>
      </div>
    </button>
  );

  return row.kind === "track" ? (
    <TrackContextMenu track={row.item}>{content}</TrackContextMenu>
  ) : (
    content
  );
}

export function VirtualSearchResults({ rows }: { rows: SearchRow[] }) {
  const container = useRef<HTMLDivElement>(null);
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () =>
      container.current?.closest<HTMLDivElement>(
        "[data-slot='scroll-area-viewport']"
      ) ?? null,
    estimateSize: () => ROW_HEIGHT,
    overscan: 8,
  });

  return (
    <div
      ref={container}
      className="relative w-full"
      style={{ height: virtualizer.getTotalSize() }}
      role="list"
    >
      {virtualizer.getVirtualItems().map((virtualRow) => {
        const row = rows[virtualRow.index];
        return (
          <div
            key={rowKey(row)}
            role="listitem"
            className="absolute top-0 left-0 w-full"
            style={{ transform: `translateY(${virtualRow.start}px)` }}
          >
            <SearchResultRow row={row} />
          </div>
        );
      })}
    </div>
  );
}

export function SearchRowsSkeleton() {
  return (
    <div aria-hidden="true">
      {Array.from({ length: 8 }, (_, index) => (
        <div
          key={index}
          className="flex h-[72px] items-center gap-3 border-b px-3"
        >
          <div className="bg-muted size-11 animate-pulse rounded-md" />
          <div className="flex-1">
            <div className="bg-muted h-3.5 w-2/5 animate-pulse rounded" />
            <div className="bg-muted mt-2 h-3 w-3/5 animate-pulse rounded" />
          </div>
        </div>
      ))}
    </div>
  );
}
