import { invoke } from "@tauri-apps/api/core";

import type {
  AggregateSearchResult,
  AlbumDetail,
  AppError,
  ArtistDetail,
  AudioEffectSettings,
  CacheOverview,
  CacheStats,
  CoverImage,
  DownloadJob,
  DownloadSettings,
  LibraryImportSummary,
  Lyrics,
  LibrarySnapshot,
  LocalCollectionFavorite,
  LocalCollectionItem,
  LocalCollectionKind,
  LocalPlaylist,
  LocalPlaylistDetail,
  LocalSessionStatus,
  MvDetail,
  MusicSource,
  Page,
  PageRequest,
  PlayHistoryEntry,
  PlaybackMode,
  PlaybackSnapshot,
  PlaybackSnapshotResponse,
  PlaylistDetail,
  ProviderDescriptor,
  QualityLevel,
  RadioDetail,
  RecommendationFeed,
  TrackComments,
  QueueItem,
  QueueSnapshot,
  SearchRequest,
  SourceId,
  SourceTrackId,
  SourceTrackLink,
  Track,
  TrackAccess,
  TrackMatchResults,
  UserPlaylists,
  UserProfile,
} from "@/shared/music";

export function getNeteaseAccountStatus() {
  return invoke<LocalSessionStatus>("netease_account_status");
}

export function listDownloads() {
  return invoke<DownloadJob[]>("list_downloads");
}

export function clearFinishedDownloads() {
  return invoke<number>("clear_finished_downloads");
}

export function getCacheStats() {
  return invoke<CacheOverview>("get_cache_stats");
}

export function clearMetadataCache() {
  return invoke<CacheStats>("clear_metadata_cache");
}

export function clearAudioCache() {
  return invoke<CacheStats>("clear_audio_cache");
}

export function getDownloadSettings() {
  return invoke<DownloadSettings>("get_download_settings");
}

export function chooseDownloadDirectory() {
  return invoke<DownloadSettings>("choose_download_directory");
}

export function setDownloadDirectory(directory: string) {
  return invoke<DownloadSettings>("set_download_directory", { directory });
}

export function setDownloadSpeedLimit(bytesPerSecond: number) {
  return invoke<DownloadSettings>("set_download_speed_limit", {
    bytesPerSecond,
  });
}

export function openDownloadDirectory() {
  return invoke<void>("open_download_directory");
}

export function openDownloadLocation(id: number) {
  return invoke<void>("open_download_location", { id });
}

export function startDownload(track: Track, quality: QualityLevel) {
  return invoke<DownloadJob>("start_download", { track, quality });
}

export function pauseDownload(id: number) {
  return invoke<DownloadJob>("pause_download", { id });
}

export function resumeDownload(id: number) {
  return invoke<DownloadJob>("resume_download", { id });
}

export function retryDownload(id: number) {
  return invoke<DownloadJob>("retry_download", { id });
}

export function cancelDownload(id: number) {
  return invoke<DownloadJob>("cancel_download", { id });
}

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

export function getTrackAccess(track: Track) {
  return invoke<TrackAccess>("get_track_access", { track });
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

export function getAudioEffectSettings() {
  return invoke<AudioEffectSettings>("get_audio_effect_settings");
}

export function setAudioEffectSettings(settings: AudioEffectSettings) {
  return invoke<AudioEffectSettings>("set_audio_effect_settings", { settings });
}

export function getProviderDescriptors() {
  return invoke<ProviderDescriptor[]>("get_provider_descriptors");
}

export function getTrackComments(id: SourceTrackId, page: PageRequest) {
  return invoke<TrackComments>("get_track_comments", { id, page });
}

export function getTrackMv(trackId: SourceTrackId) {
  return invoke<MvDetail>("get_track_mv", { trackId });
}

export function getRadio(id: SourceId, page: PageRequest) {
  return invoke<RadioDetail>("get_radio", { id, page });
}

export function getRecommendations(source: MusicSource, page: PageRequest) {
  return invoke<RecommendationFeed>("get_recommendations", { source, page });
}

export function getCover(source: MusicSource, url: string) {
  return invoke<CoverImage>("get_cover", { source, url });
}

export function findTrackMatches(track: Track) {
  return invoke<TrackMatchResults>("find_track_matches", { track });
}

export function getTrackLinks(id: SourceTrackId) {
  return invoke<SourceTrackLink[]>("get_track_links", { id });
}

export function confirmTrackMatch(track: Track, candidate: Track) {
  return invoke<SourceTrackLink>("confirm_track_match", { track, candidate });
}

export function removeTrackMatch(left: SourceTrackId, right: SourceTrackId) {
  return invoke<void>("remove_track_match", { left, right });
}

export function getUserProfile(source: MusicSource) {
  return invoke<LibrarySnapshot<UserProfile>>("get_user_profile", { source });
}

export function getUserPlaylists(source: MusicSource, page: PageRequest) {
  return invoke<LibrarySnapshot<UserPlaylists>>("get_user_playlists", {
    source,
    page,
  });
}

export function getFavoriteTracks(source: MusicSource, page: PageRequest) {
  return invoke<LibrarySnapshot<Page<Track>>>("get_favorite_tracks", {
    source,
    page,
  });
}

export function getPlayHistory(source: MusicSource, page: PageRequest) {
  return invoke<LibrarySnapshot<Page<PlayHistoryEntry>>>("get_play_history", {
    source,
    page,
  });
}

export function listRecentPlays(limit = 24) {
  return invoke<PlayHistoryEntry[]>("list_recent_plays", { limit });
}

export function listLocalPlaylists() {
  return invoke<LocalPlaylist[]>("list_local_playlists");
}

export function exportLibraryJson() {
  return invoke<string | null>("export_library_json");
}

export function importLibraryJson(content: string) {
  return invoke<LibraryImportSummary>("import_library_json", { content });
}

export function createLocalPlaylist(name: string) {
  return invoke<LocalPlaylist>("create_local_playlist", { name });
}

export function renameLocalPlaylist(playlistId: string, name: string) {
  return invoke<LocalPlaylist>("rename_local_playlist", { playlistId, name });
}

export function deleteLocalPlaylist(playlistId: string) {
  return invoke<void>("delete_local_playlist", { playlistId });
}

export function getLocalPlaylist(playlistId: string, page: PageRequest) {
  return invoke<LocalPlaylistDetail>("get_local_playlist", {
    playlistId,
    page,
  });
}

export function addTracksToLocalPlaylist(playlistId: string, tracks: Track[]) {
  return invoke<LocalPlaylist>("add_tracks_to_local_playlist", {
    playlistId,
    tracks,
  });
}

export function removeLocalPlaylistTrack(
  playlistId: string,
  trackId: SourceTrackId
) {
  return invoke<void>("remove_local_playlist_track", { playlistId, trackId });
}

export function reorderLocalPlaylistTrack(
  playlistId: string,
  trackId: SourceTrackId,
  newIndex: number
) {
  return invoke<void>("reorder_local_playlist_track", {
    playlistId,
    trackId,
    newIndex,
  });
}

export function saveQueueToLocalPlaylist(
  playlistId: string | null,
  name: string | null
) {
  return invoke<LocalPlaylist>("save_queue_to_local_playlist", {
    playlistId,
    name,
  });
}

export function getLocalCollectionFavorite(
  kind: LocalCollectionKind,
  id: SourceId
) {
  return invoke<boolean>("get_local_collection_favorite", { kind, id });
}

export function setLocalCollectionFavorite(
  item: LocalCollectionItem,
  favorite: boolean
) {
  return invoke<boolean>("set_local_collection_favorite", {
    item,
    favorite,
  });
}

export function listLocalCollectionFavorites() {
  return invoke<LocalCollectionFavorite[]>("list_local_collection_favorites");
}

export function getPlaybackSnapshot() {
  return invoke<PlaybackSnapshotResponse>("get_playback_snapshot");
}

export function getQueueSnapshot() {
  return invoke<QueueSnapshot>("get_queue_snapshot");
}

export function playNow(track: Track, quality = "lossless") {
  return invoke<number>("play_now", { track, quality });
}

export function playQueueItem(queueId: number, quality = "lossless") {
  return invoke<number>("play_queue_item", { queueId, quality });
}

export function pausePlayback() {
  return invoke<PlaybackSnapshot>("pause_playback");
}

export function resumePlayback() {
  return invoke<PlaybackSnapshot>("resume_playback");
}

export function stopPlayback() {
  return invoke<PlaybackSnapshot>("stop_playback");
}

export function seekPlayback(positionMs: number) {
  return invoke<number>("seek_playback", { positionMs });
}

export function nextTrack(quality = "lossless") {
  return invoke<number | null>("next_track", { quality });
}

export function previousTrack(quality = "lossless") {
  return invoke<number | null>("previous_track", { quality });
}

export function addTrackToQueue(track: Track, index?: number) {
  return invoke<QueueItem>("add_track_to_queue", {
    track,
    index: index ?? null,
  });
}

export function addTracksToQueue(tracks: Track[], index?: number) {
  return invoke<QueueItem[]>("add_tracks_to_queue", {
    tracks,
    index: index ?? null,
  });
}

export function removeQueueItem(queueId: number) {
  return invoke<QueueSnapshot>("remove_queue_item", { queueId });
}

export function reorderQueueItem(queueId: number, newIndex: number) {
  return invoke<QueueSnapshot>("reorder_queue_item", { queueId, newIndex });
}

export function clearPlaybackQueue() {
  return invoke<QueueSnapshot>("clear_playback_queue");
}

export function setPlaybackMode(mode: PlaybackMode) {
  return invoke<QueueSnapshot>("set_playback_mode", { mode });
}

export function setPlaybackVolume(volume: number) {
  return invoke<number>("set_playback_volume", { volume });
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
