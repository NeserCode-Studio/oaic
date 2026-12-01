export type MusicSource = "netease" | "qq";

export interface SourceId {
  source: MusicSource;
  nativeId: string;
}

export type SourceTrackId = SourceId;

export type AppErrorKind =
  | "invalid_input"
  | "unauthorized"
  | "session_expired"
  | "forbidden"
  | "not_found"
  | "timeout"
  | "rate_limited"
  | "unavailable"
  | "protocol"
  | "storage"
  | "playback"
  | "cancelled"
  | "internal";

export interface AppError {
  code: string;
  kind: AppErrorKind;
  message: string;
  retryable: boolean;
  provider: MusicSource | null;
}

export interface ArtistSummary {
  id: SourceId;
  name: string;
}

export interface AlbumSummary {
  id: SourceId;
  name: string;
  coverUrl: string | null;
}

export type Availability =
  | "unknown"
  | "available"
  | "vip_only"
  | "region_blocked"
  | "copyright_blocked"
  | "unavailable";

export type QualityLevel =
  "standard" | "high" | "lossless" | "hi_res" | "spatial" | "unknown";

export interface AudioQuality {
  level: QualityLevel;
  format: string | null;
  bitrateKbps: number | null;
  sampleRateHz: number | null;
  channels: number | null;
}

export interface Track {
  id: SourceTrackId;
  title: string;
  artists: ArtistSummary[];
  album: AlbumSummary | null;
  durationMs: number;
  qualities: AudioQuality[];
  availability: Availability;
  introduction: string | null;
}

export type AccountAccessState =
  "logged_out" | "stored" | "expired" | "unknown";

export type TrackRestriction =
  | "none"
  | "login_required"
  | "session_expired"
  | "vip_required"
  | "region_blocked"
  | "copyright_blocked"
  | "unavailable"
  | "unsupported";

export interface TrackAccess {
  source: MusicSource;
  accountState: AccountAccessState;
  restriction: TrackRestriction;
  canAttempt: boolean;
}

export interface Artist {
  id: SourceId;
  name: string;
  avatarUrl: string | null;
  biography: string | null;
}

export interface Album {
  id: SourceId;
  name: string;
  coverUrl: string | null;
  releaseDate: string | null;
  trackCount: number | null;
}

export type LocalCollectionKind = "album" | "artist";

export type LocalCollectionItem =
  { kind: "album"; album: Album } | { kind: "artist"; artist: Artist };

export type LocalCollectionFavorite =
  | {
      kind: "album";
      album: Album;
      favoritedAtMs: number;
    }
  | {
      kind: "artist";
      artist: Artist;
      favoritedAtMs: number;
    };

export type PlaylistKind = "public" | "owned" | "subscribed" | "local";

export interface Playlist {
  id: SourceId;
  name: string;
  coverUrl: string | null;
  ownerName: string | null;
  trackCount: number | null;
  kind: PlaylistKind;
}

export interface LocalPlaylist {
  id: string;
  name: string;
  trackCount: number;
  updatedAtMs: number;
}

export interface ExportedLocalPlaylist {
  name: string;
  tracks: Track[];
}

export interface LibraryExport {
  version: number;
  generatedAtMs: number;
  playlists: ExportedLocalPlaylist[];
  sourceLinks: SourceTrackLink[];
}

export interface LibraryImportSummary {
  playlists: number;
  tracks: number;
  sourceLinks: number;
}

export interface UserProfile {
  id: SourceId;
  nickname: string;
  avatarUrl: string | null;
  signature: string | null;
  level: number | null;
  listenSongs: number | null;
  followingCount: number | null;
  followerCount: number | null;
  playlistCount: number | null;
  vipType: number | null;
  vipLevel: number | null;
  vipExperience: number | null;
}

export interface UserPlaylists {
  playlists: Page<Playlist>;
  favoritePlaylistId: SourceId | null;
}

export interface PlayHistoryEntry {
  track: Track;
  playCount: number;
  playedAtMs: number | null;
}

export type DownloadState =
  "queued" | "downloading" | "paused" | "completed" | "failed" | "cancelled";

export interface DownloadJob {
  id: number;
  track: Track;
  requestedQuality: QualityLevel;
  directory: string;
  state: DownloadState;
  downloadedBytes: number;
  totalBytes: number | null;
  quality: AudioQuality | null;
  fileName: string | null;
  error: AppError | null;
  createdAtMs: number;
  updatedAtMs: number;
}

export interface DownloadSettings {
  directory: string;
  availableBytes: number;
  speedLimitBytesPerSecond: number;
}

export interface AudioEffectSettings {
  normalizationEnabled: boolean;
  replayGainEnabled: boolean;
  equalizerEnabled: boolean;
  bassGainDb: number;
  midGainDb: number;
  trebleGainDb: number;
  fadeEnabled: boolean;
  fadeDurationMs: number;
  gaplessEnabled: boolean;
}

export interface DownloadEvent {
  version: number;
  payload: DownloadJob;
}

export interface CacheStats {
  capacityBytes: number;
  usedBytes: number;
  entries: number;
}

export interface CacheOverview {
  metadata: CacheStats;
  audio: CacheStats;
}

export interface LibrarySnapshot<T> {
  data: T;
  syncedAtMs: number;
  stale: boolean;
  warning: AppError | null;
}

export interface LyricWord {
  positionMs: number;
  durationMs: number | null;
  text: string;
}

export type LyricLinkKind = "artist";

export interface LyricLink {
  kind: LyricLinkKind;
  id: SourceId;
}

export interface LyricSegment {
  text: string;
  link: LyricLink | null;
}

export interface LyricLine {
  positionMs: number | null;
  durationMs: number | null;
  text: string;
  words: LyricWord[];
  segments: LyricSegment[];
}

export interface Lyrics {
  trackId: SourceTrackId;
  original: LyricLine[];
  translation: LyricLine[];
  romanization: LyricLine[];
}

export type ProviderCapability =
  | "search_tracks"
  | "search_artists"
  | "search_albums"
  | "search_playlists"
  | "track_detail"
  | "artist_detail"
  | "album_detail"
  | "playlist_detail"
  | "lyrics"
  | "media_resolution"
  | "qr_login"
  | "sms_login"
  | "cookie_import"
  | "user_library"
  | "playlist_write"
  | "comments"
  | "mv"
  | "radio"
  | "recommendations";

export interface ProviderCapabilities {
  operations: ProviderCapability[];
}

export interface ProviderDescriptor {
  source: MusicSource;
  capabilities: ProviderCapabilities;
}

export interface TrackComment {
  id: string;
  authorName: string;
  avatarUrl: string | null;
  content: string;
  likedCount: number;
  publishedAtMs: number | null;
}

export interface TrackComments {
  trackId: SourceTrackId;
  comments: Page<TrackComment>;
}

export interface MvDetail {
  id: SourceId;
  trackId: SourceTrackId;
  title: string;
  artists: ArtistSummary[];
  durationMs: number;
  coverUrl: string | null;
}

export interface RadioStation {
  id: SourceId;
  name: string;
  description: string | null;
  coverUrl: string | null;
  programCount: number | null;
}

export interface RadioDetail {
  station: RadioStation;
  tracks: Page<Track>;
}

export interface RecommendationFeed {
  source: MusicSource;
  title: string;
  reason: string | null;
  tracks: Page<Track>;
}

export type SearchKind = "track" | "artist" | "album" | "playlist";

export interface PageRequest {
  page: number;
  limit: number;
}

export interface SearchRequest {
  query: string;
  kind: SearchKind;
  page: PageRequest;
}

export interface Page<T> {
  items: T[];
  page: number;
  limit: number;
  total: number | null;
  hasMore: boolean;
}

export type SearchResults =
  | { kind: "track"; page: Page<Track> }
  | { kind: "artist"; page: Page<Artist> }
  | { kind: "album"; page: Page<Album> }
  | { kind: "playlist"; page: Page<Playlist> };

export interface ProviderSearchOutcome {
  source: MusicSource;
  results: SearchResults | null;
  error: AppError | null;
  attempts: number;
  durationMs: number;
}

export interface AggregateSearchResult {
  requestId: string;
  kind: SearchKind;
  outcomes: ProviderSearchOutcome[];
}

export interface ArtistDetail {
  artist: Artist;
  tracks: Page<Track>;
}

export interface AlbumDetail {
  album: Album;
  tracks: Page<Track>;
}

export interface PlaylistDetail {
  playlist: Playlist;
  tracks: Page<Track>;
}

export interface LocalPlaylistDetail {
  playlist: LocalPlaylist;
  tracks: Page<Track>;
}

export interface CoverImage {
  dataUrl: string;
}

export type QueueItemState = "pending" | "loading" | "ready" | "failed";

export type PlaybackMode = "sequential" | "loop" | "repeat_one" | "shuffle";

export interface QueueItem {
  queueId: number;
  track: Track;
  addedAtMs: number;
  state: QueueItemState;
}

export interface QueueSnapshot {
  revision: number;
  items: QueueItem[];
  currentIndex: number | null;
  positionMs: number;
  mode: PlaybackMode;
  nextQueueId: number;
}

export type MatchMethod =
  "provider_mapping" | "metadata" | "duration" | "manual";

export interface SourceTrackLink {
  left: SourceTrackId;
  right: SourceTrackId;
  method: MatchMethod;
  confidence: number;
  userConfirmed: boolean;
  createdAtMs: number;
}

export type MatchConfidence = "high" | "medium";

export interface TrackMatchCandidate {
  track: Track;
  confidence: number;
  level: MatchConfidence;
}

export interface TrackMatchResults {
  source: MusicSource;
  candidates: TrackMatchCandidate[];
}

export interface VersionedEvent<T> {
  version: number;
  payload: T;
}

export type PlaybackState =
  | "idle"
  | "resolving"
  | "buffering"
  | "playing"
  | "paused"
  | "stopping"
  | "ended"
  | "error";

export interface PlaybackStateEvent {
  state: PlaybackState;
  track: SourceTrackId | null;
  error: AppError | null;
}

export interface PlaybackProgressEvent {
  stateVersion: number;
  positionMs: number;
  durationMs: number;
  bufferedMs: number;
}

export interface PlaybackSpectrumEvent {
  stateVersion: number;
  bass: number;
  mid: number;
  treble: number;
}

export interface PlaybackSnapshot {
  version: number;
  stateVersion: number;
  commandVersion: number;
  state: PlaybackState;
  track: SourceTrackId | null;
  error: AppError | null;
  positionMs: number;
  durationMs: number;
}

export interface PlaybackSnapshotResponse {
  playback: PlaybackSnapshot;
  queue: QueueSnapshot;
  volume: number;
}

export interface QueueChangedEvent {
  revision: number;
  currentIndex: number | null;
  itemIds: number[];
}

export interface ProviderStatusEvent {
  provider: MusicSource;
  available: boolean;
  detail: string | null;
}

export type AccountConnectionState = "logged_out" | "stored" | "expired";

export interface LocalSessionStatus {
  state: "not_stored" | "stored" | "expired";
}

export interface AccountStatusEvent {
  provider: MusicSource;
  state: AccountConnectionState;
}

export const MUSIC_EVENTS = {
  playbackState: "playback://state",
  playbackProgress: "playback://progress",
  playbackSpectrum: "playback://spectrum",
  queueChanged: "queue://changed",
  providerStatus: "provider://status",
  accountStatus: "account://status",
  downloadProgress: "download://progress",
} as const;

export const MUSIC_UI_EVENTS = {
  accountChanged: "oaic:account-changed",
  recentPlayed: "oaic:recent-played",
  collectionFavoritesChanged: "oaic:collection-favorites-changed",
} as const;
