import { invoke } from "@tauri-apps/api/core";

import type {
  AggregateSearchResult,
  AlbumDetail,
  AppError,
  ArtistDetail,
  CoverImage,
  Lyrics,
  MusicSource,
  PageRequest,
  PlaylistDetail,
  SearchRequest,
  SourceId,
  SourceTrackId,
  Track,
} from "@/shared/music";

export function searchMusic(
  request: SearchRequest,
  requestId: string,
  sources: MusicSource[] | null
) {
  return invoke<AggregateSearchResult>("search_music", {
    request,
    requestId,
    sources,
  });
}

export function cancelMusicSearch(requestId: string) {
  return invoke<boolean>("cancel_search", { requestId });
}

export function getTrack(id: SourceTrackId) {
  return invoke<Track>("get_track", { id });
}

export function getArtist(id: SourceId, page: PageRequest) {
  return invoke<ArtistDetail>("get_artist", { id, page });
}

export function getAlbum(id: SourceId, page: PageRequest) {
  return invoke<AlbumDetail>("get_album", { id, page });
}

export function getPlaylist(id: SourceId, page: PageRequest) {
  return invoke<PlaylistDetail>("get_playlist", { id, page });
}

export function getLyrics(id: SourceTrackId) {
  return invoke<Lyrics>("get_lyrics", { id });
}

export function getCover(source: MusicSource, url: string) {
  return invoke<CoverImage>("get_cover", { source, url });
}

export function asAppError(reason: unknown): AppError {
  if (
    typeof reason === "object" &&
    reason !== null &&
    "code" in reason &&
    "kind" in reason &&
    "retryable" in reason
  ) {
    return reason as AppError;
  }
  return {
    code: "search_command_failed",
    kind: "internal",
    message: "Search command failed",
    retryable: true,
    provider: null,
  };
}
