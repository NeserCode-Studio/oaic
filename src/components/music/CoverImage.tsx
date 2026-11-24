import { useEffect, useState } from "react";
import { Disc3, ListMusic, Music2, UserRound } from "lucide-react";

import { getCover } from "@/lib/music-api";
import { cn } from "@/lib/utils";
import type { MusicSource, SearchKind } from "@/shared/music";

const MEMORY_CACHE_LIMIT = 48;
const coverCache = new Map<string, string>();
const pendingCovers = new Map<string, Promise<string>>();

function cachedCover(key: string) {
  const value = coverCache.get(key);
  if (value) {
    coverCache.delete(key);
    coverCache.set(key, value);
  }
  return value;
}

function requestCover(key: string, source: MusicSource, url: string) {
  const pending = pendingCovers.get(key);
  if (pending) return pending;
  const request = getCover(source, url)
    .then((image) => {
      coverCache.delete(key);
      coverCache.set(key, image.dataUrl);
      if (coverCache.size > MEMORY_CACHE_LIMIT) {
        const oldest = coverCache.keys().next().value;
        if (oldest) coverCache.delete(oldest);
      }
      return image.dataUrl;
    })
    .finally(() => {
      if (pendingCovers.get(key) === request) {
        pendingCovers.delete(key);
      }
    });
  pendingCovers.set(key, request);
  return request;
}

export function CoverImage({
  source,
  url,
  kind,
  className,
}: {
  source: MusicSource;
  url: string | null;
  kind: SearchKind;
  className?: string;
}) {
  const [loaded, setLoaded] = useState<{ key: string; value: string } | null>(
    null
  );
  const [failedKey, setFailedKey] = useState<string | null>(null);
  const key = url ? `${source}:${url}` : null;
  const dataUrl = key
    ? loaded?.key === key
      ? loaded.value
      : cachedCover(key)
    : null;

  useEffect(() => {
    if (!key || !url || dataUrl) return;
    let active = true;
    void requestCover(key, source, url)
      .then((value) => {
        if (active) setLoaded({ key, value });
      })
      .catch(() => {
        if (active) setFailedKey(key);
      });
    return () => {
      active = false;
    };
  }, [dataUrl, key, source, url]);

  const Icon =
    kind === "track"
      ? Music2
      : kind === "artist"
        ? UserRound
        : kind === "album"
          ? Disc3
          : ListMusic;
  return (
    <span
      aria-hidden="true"
      className={cn(
        "bg-muted text-muted-foreground flex shrink-0 items-center justify-center overflow-hidden",
        className
      )}
    >
      {dataUrl && failedKey !== key ? (
        <img
          src={dataUrl}
          alt=""
          draggable={false}
          loading="lazy"
          decoding="async"
          className="size-full object-cover"
          onError={() => setFailedKey(key)}
        />
      ) : (
        <Icon className="size-5" />
      )}
    </span>
  );
}
