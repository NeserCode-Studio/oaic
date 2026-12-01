import type {
  Album,
  Artist,
  Playlist,
  SearchKind,
  SearchResults,
  SourceId,
  Track,
} from "@/shared/music";

export type SearchRow =
  | { kind: "track"; item: Track }
  | { kind: "artist"; item: Artist }
  | { kind: "album"; item: Album }
  | { kind: "playlist"; item: Playlist };

export function flattenSearchResults(
  results: SearchResults | null,
  kind: SearchKind
): SearchRow[] {
  if (!results || results.kind !== kind) return [];
  switch (results.kind) {
    case "track":
      return results.page.items.map((item) => ({ kind: "track", item }));
    case "artist":
      return results.page.items.map((item) => ({ kind: "artist", item }));
    case "album":
      return results.page.items.map((item) => ({ kind: "album", item }));
    case "playlist":
      return results.page.items.map((item) => ({ kind: "playlist", item }));
  }
}

export function rowKey(row: SearchRow) {
  return `${row.kind}:${row.item.id.source}:${row.item.id.nativeId}`;
}

export function trackKey(track: Track) {
  return `${track.id.source}:${track.id.nativeId}`;
}

export function detailPath(kind: SearchKind, id: SourceId) {
  return `/${kind}/${id.source}/${encodeURIComponent(id.nativeId)}`;
}

export function formatDuration(durationMs: number) {
  const totalSeconds = Math.floor(durationMs / 1000);
  const minutes = Math.floor(totalSeconds / 60);
  const seconds = String(totalSeconds % 60).padStart(2, "0");
  return `${minutes}:${seconds}`;
}
