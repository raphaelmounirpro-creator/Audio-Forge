export type Status =
  | "queued"
  | "analyzing"
  | "downloading"
  | "processing"
  | "completed"
  | "failed"
  | "cancelled"
  | "interrupted";
export type Page = "home" | "downloads" | "library" | "history" | "settings" | "about";
export interface Settings {
  destination: string;
  audioFormat: string;
  videoFormat: string;
  mp3Bitrate: number;
  concurrency: number;
  metadata: boolean;
}
export interface DownloadRequest {
  url: string;
  title: string;
  kind: "audio" | "video";
  format: string;
  quality: number;
  bitrate: number;
  destination: string;
  metadata: boolean;
  /** ID3 tags of an MP3 export, checked again by the engine. */
  tags?: TrackTags | null;
}
export type Cover =
  { kind: "thumbnail"; url: string } | { kind: "local"; path: string };
export interface TrackTags {
  title: string;
  artist?: string | null;
  cover?: Cover | null;
}
export type OutputOptions = Omit<DownloadRequest, "url" | "title" | "tags">;
export interface Profile {
  name: string;
  output: OutputOptions;
}
export interface MediaDetails {
  creator?: string | null;
  duration?: number | null;
  playlist?: { id: string; title: string };
  catalogTrack?: string;
}
export interface Task {
  id: string;
  request: DownloadRequest;
  status: Status;
  progress: number;
  speed: number | null;
  eta: number | null;
  path: string | null;
  error: string | null;
  createdAt: number;
  details?: MediaDetails;
  localSource?: string | null;
  errorCode?: string | null;
  /** Non-blocking problem of the last attempt, such as a missing cover. */
  warning?: string | null;
}
/** Completed download of an analysed link whose file is still on disk. */
export interface ExistingFile {
  url: string;
  request: DownloadRequest;
  path: string;
}
export interface Cleanup {
  removed: number;
  recycled: number;
  failed: number;
}
export interface MediaFormat {
  audioCodec?: string | null;
  audioBitrate?: number | null;
  fileSize?: number | null;
  id: string;
  ext: string;
  height: number | null;
  audio: boolean;
  video: boolean;
}
export interface LibraryTagPreview {
  title: string | null;
  artist: string | null;
  cover: string | null;
  hasCover: boolean;
  revision: string;
}
export interface LocalCover {
  path: string;
  preview: string;
  fingerprint: string;
}
export interface LibraryTagEdit {
  revision: string;
  title: string | null;
  artist: string | null;
  cover: Pick<LocalCover, "path" | "fingerprint"> | null;
}
export interface PlaylistEntry {
  id: string;
  url: string;
  title: string;
  duration: number | null;
  creator?: string | null;
  mediaKey?: string | null;
}
export interface Media {
  catalogTrack?: string;
  id: string;
  url: string;
  title: string;
  creator: string | null;
  duration: number | null;
  music?: MusicInfo;
  formats: MediaFormat[];
  entries: PlaylistEntry[];
  isPlaylist: boolean;
  mediaKey?: string | null;
  nextStart?: number | null;
}
export interface CatalogTrack {
  title: string;
  artist: string | null;
  duration: number | null;
  url: string;
}
export interface CatalogProblem {
  track: CatalogTrack;
  message: string;
}
export interface MusicCatalog {
  title: string;
  url: string;
  tracks: CatalogTrack[];
  partial: boolean;
  totalTracks?: number;
}
/** Credits from the source; the channel may be a broadcaster. */
export interface MusicInfo {
  track?: string | null;
  artist?: string | null;
  channel?: string | null;
  thumbnail?: string | null;
}
export interface ToolInfo {
  name: string;
  version: string;
  ready: boolean;
  detail: string;
}
/** A component archive pinned in the program (sources.lock.json). */
export interface ToolSource {
  repository: string;
  version: string;
  url: string;
  sha256: string;
  size: number;
  license: string;
  files: string[];
}
export interface ToolProgress {
  repository: string;
  stage: "download" | "verify" | "extract" | "ready";
  received: number;
  total: number;
}
