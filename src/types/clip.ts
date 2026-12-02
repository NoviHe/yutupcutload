export interface EnvironmentStatus {
  ytDlpFound: boolean;
  ytDlpPath: string | null;
  ytDlpVersion: string | null;
  ffmpegFound: boolean;
  ffmpegPath: string | null;
  ffmpegVersion: string | null;
  ffprobeFound: boolean;
  ffprobePath: string | null;
  nodeFound: boolean;
  nodePath: string | null;
}

export interface VideoFormatSummary {
  height: number;
  fps: number | null;
  ext: string;
  label: string;
}

export interface ChapterInfo {
  title: string;
  startTime: number;
  endTime: number;
}

export interface HeatmapSegment {
  startTime: number;
  endTime: number;
  value: number;
}

export interface VideoMetadata {
  id: string;
  url: string;
  title: string;
  channel: string;
  duration: number;
  thumbnail: string | null;
  isLive: boolean;
  wasLive: boolean;
  availableHeights: number[];
  formats: VideoFormatSummary[];
  chapters: ChapterInfo[];
  heatmap: HeatmapSegment[];
}

export type CutMode = "fast" | "precise";
export type QualityPreset =
  | "best"
  | "p2160"
  | "p1440"
  | "p1080"
  | "p720"
  | "p480"
  | "audioOnly";
export type VideoContainer = "mp4" | "mkv";
export type AudioFormat = "mp3" | "m4a" | "opus";
export type CookiesSource = "none" | "chrome" | "edge" | "firefox" | "brave" | "file";

export interface AppSettings {
  outputDir: string;
  quality: QualityPreset;
  videoContainer: VideoContainer;
  audioFormat: AudioFormat;
  cutMode: CutMode;
  maxConcurrent: number;
  filenameTemplate: string;
  cookiesSource: CookiesSource;
  cookiesFile: string | null;
  customYtdlpPath: string | null;
  customFfmpegPath: string | null;
  preferHlsForVod: boolean;
  twitchClientId: string | null;
  twitchToken: string | null;
}

export type ClipStatus =
  | "draft"
  | "pending"
  | "downloading"
  | "processing"
  | "done"
  | "cancelled"
  | "error";

export interface ClipItem {
  id: string;
  url: string;
  videoTitle: string;
  videoDuration: number | null;
  startSecs: number;
  endSecs: number;
  label: string;
  status: ClipStatus;
  percent: number;
  speed: string | null;
  eta: string | null;
  downloadedBytes: number | null;
  stage: string;
  outputPath: string | null;
  error: string | null;
  logs: string[];
}

export interface ClipInputPayload {
  id: string;
  url: string;
  videoTitle: string;
  videoDuration: number | null;
  startSecs: number;
  endSecs: number;
  label: string;
  index: number;
}

export interface ClipProgressEvent {
  jobId: string;
  percent: number;
  speed: string | null;
  eta: string | null;
  downloadedBytes: number | null;
  stage: string;
}

export interface ClipStatusEvent {
  jobId: string;
  status: Exclude<ClipStatus, "draft">;
  outputPath: string | null;
  error: string | null;
}

export interface ClipLogEvent {
  jobId: string;
  line: string;
}

export interface GeneratedClip {
  startSecs: number;
  endSecs: number;
  label: string;
}

export interface BulkParseLineError {
  lineNumber: number;
  raw: string;
  error: string;
}

export interface BulkParseResult {
  clips: GeneratedClip[];
  errors: BulkParseLineError[];
}

export interface TrendItem {
  platform: string;
  id: string;
  title: string;
  channel: string;
  url: string;
  thumbnail: string | null;
  views: number;
  ageHours: number;
  viewsPerHour: number;
  durationSec: number;
  hasHeatmap: boolean;
}

export interface TrendSearchResponse {
  query: string;
  hours: number;
  cached: boolean;
  items: TrendItem[];
  warnings: string[];
}

export interface StreamItem {
  platform: string;
  channel: string;
  title: string;
  url: string;
  viewers: number;
  liveForSecs: number | null;
  previewUrl: string | null;
}

export interface StreamSearchResponse {
  query: string;
  cached: boolean;
  items: StreamItem[];
  warnings: string[];
}

export interface ChatSpikeMoment {
  startSecs: number;
  endSecs: number;
  peakSecs: number;
  score: number;
  messageCount: number;
  hypeCount: number;
  sampleMessages: string[];
}

export interface ChatSpikeAnalysisResult {
  totalMessages: number;
  hypeMessages: number;
  durationSecs: number;
  moments: ChatSpikeMoment[];
}

export type LiveRecordingStatusKind =
  | "idle"
  | "recording"
  | "stopping"
  | "stopped"
  | "error";

export interface LiveSpikeEvent {
  id: string;
  offsetSecs: number;
  score: number;
  source: string;
  label: string;
  sampleMessages: string[];
}

export interface LiveChatMessageEvent {
  offsetSecs: number;
  user: string;
  text: string;
  isHype: boolean;
}

export interface LiveSessionState {
  sessionId: string | null;
  status: LiveRecordingStatusKind;
  streamUrl: string | null;
  channelLogin: string | null;
  outputPath: string | null;
  chatLogPath: string | null;
  elapsedSecs: number;
  ircConnected: boolean;
  ircMode: string | null;
  totalChatMessages: number;
  hypeChatMessages: number;
  spikes: LiveSpikeEvent[];
  error: string | null;
}

export interface LocalCutRequest {
  sourcePath: string;
  startSecs: number;
  endSecs: number;
  label: string;
  vertical1080x1920: boolean;
}

export interface LocalCutResult {
  outputPath: string;
  durationSecs: number;
  vertical: boolean;
}
