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

export type PlaylistKind = "public" | "owned" | "subscribed" | "local";

export interface Playlist {
  id: SourceId;
  name: string;
  coverUrl: string | null;
  ownerName: string | null;
  trackCount: number | null;
  kind: PlaylistKind;
}

export interface LyricLine {
  positionMs: number | null;
  text: string;
}

export interface Lyrics {
  trackId: SourceTrackId;
  original: LyricLine[];
  translation: LyricLine[];
  romanization: LyricLine[];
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

export interface CoverImage {
  dataUrl: string;
}

export type QueueItemState = "pending" | "loading" | "ready" | "failed";

export interface QueueItem {
  queueId: number;
  track: Track;
  addedAtMs: number;
  state: QueueItemState;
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

export interface AccountStatusEvent {
  provider: MusicSource;
  state: AccountConnectionState;
}

export const MUSIC_EVENTS = {
  playbackState: "playback://state",
  playbackProgress: "playback://progress",
  queueChanged: "queue://changed",
  providerStatus: "provider://status",
  accountStatus: "account://status",
} as const;
