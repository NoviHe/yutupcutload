import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { openPath, revealItemInDir } from "@tauri-apps/plugin-opener";
import type {
  AppSettings,
  BulkParseResult,
  ChatSpikeAnalysisResult,
  ClipInputPayload,
  ClipLogEvent,
  ClipProgressEvent,
  ClipStatusEvent,
  EnvironmentStatus,
  GeneratedClip,
  LiveChatMessageEvent,
  LiveSessionState,
  LiveSpikeEvent,
  LocalCutRequest,
  LocalCutResult,
  StreamSearchResponse,
  TrendSearchResponse,
  VideoMetadata,
} from "../types/clip";

export async function checkEnvironment(): Promise<EnvironmentStatus> {
  return invoke<EnvironmentStatus>("check_environment");
}

export async function getSettings(): Promise<AppSettings> {
  return invoke<AppSettings>("get_settings");
}

export async function saveSettings(settings: AppSettings): Promise<AppSettings> {
  return invoke<AppSettings>("save_settings", { settings });
}

export async function fetchVideoInfo(url: string): Promise<VideoMetadata> {
  return invoke<VideoMetadata>("fetch_video_info", { url });
}

export async function resolveStreamUrl(url: string): Promise<string> {
  return invoke<string>("resolve_stream_url", { url });
}

export async function generateAutoSplit(params: {
  totalDuration: number;
  rangeStart: number | null;
  rangeEnd: number | null;
  chunkSecs: number;
  overlapSecs: number;
  prefix: string;
}): Promise<GeneratedClip[]> {
  return invoke<GeneratedClip[]>("generate_auto_split", { params });
}

export async function parseBulkClips(
  text: string,
  totalDuration: number | null
): Promise<BulkParseResult> {
  return invoke<BulkParseResult>("parse_bulk_clips", { text, totalDuration });
}

export async function enqueueClips(
  clips: ClipInputPayload[],
  settings: AppSettings
): Promise<void> {
  return invoke<void>("enqueue_clips", { clips, settings });
}

export async function cancelClip(jobId: string): Promise<void> {
  return invoke<void>("cancel_clip", { jobId });
}

export async function cancelAllClips(): Promise<void> {
  return invoke<void>("cancel_all_clips");
}

export async function retryClip(jobId: string): Promise<void> {
  return invoke<void>("retry_clip", { jobId });
}

export async function discoverTrends(params: {
  query: string;
  hours?: number;
  limit?: number;
  forceRefresh?: boolean;
}): Promise<TrendSearchResponse> {
  return invoke<TrendSearchResponse>("discover_trends", {
    query: params.query,
    hours: params.hours,
    limit: params.limit,
    forceRefresh: params.forceRefresh ?? false,
  });
}

export async function discoverStreams(params: {
  query: string;
  limit?: number;
  includeKick?: boolean;
  forceRefresh?: boolean;
}): Promise<StreamSearchResponse> {
  return invoke<StreamSearchResponse>("discover_streams", {
    query: params.query,
    limit: params.limit,
    includeKick: params.includeKick ?? false,
    forceRefresh: params.forceRefresh ?? false,
  });
}

export async function analyzeVodChatSpikes(params: {
  url: string;
  durationSecs?: number;
  prePadSecs?: number;
  postPadSecs?: number;
  minZScore?: number;
  maxMoments?: number;
}): Promise<ChatSpikeAnalysisResult> {
  return invoke<ChatSpikeAnalysisResult>("analyze_vod_chat_spikes", {
    url: params.url,
    durationSecs: params.durationSecs,
    prePadSecs: params.prePadSecs,
    postPadSecs: params.postPadSecs,
    minZScore: params.minZScore,
    maxMoments: params.maxMoments,
  });
}

export async function startLiveRecording(
  url: string,
  twitchChannel?: string
): Promise<LiveSessionState> {
  return invoke<LiveSessionState>("start_live_recording", {
    url,
    twitchChannel: twitchChannel?.trim() ? twitchChannel.trim() : null,
  });
}

export async function stopLiveRecording(): Promise<LiveSessionState> {
  return invoke<LiveSessionState>("stop_live_recording");
}

export async function getLiveSession(): Promise<LiveSessionState> {
  return invoke<LiveSessionState>("get_live_session");
}

export async function addLiveBookmark(label?: string): Promise<LiveSpikeEvent> {
  return invoke<LiveSpikeEvent>("add_live_bookmark", {
    label: label?.trim() ? label.trim() : null,
  });
}

export async function cutLocalClip(
  request: LocalCutRequest
): Promise<LocalCutResult> {
  return invoke<LocalCutResult>("cut_local_clip", { request });
}

export async function pickOutputFolder(defaultPath?: string): Promise<string | null> {
  const result = await open({
    directory: true,
    multiple: false,
    defaultPath,
    title: "Pilih Folder Output Klip",
  });
  return typeof result === "string" ? result : null;
}

export async function pickFilePath(title: string): Promise<string | null> {
  const result = await open({
    directory: false,
    multiple: false,
    title,
  });
  return typeof result === "string" ? result : null;
}

export async function revealFile(path: string): Promise<void> {
  await revealItemInDir(path);
}

export async function openFolder(path: string): Promise<void> {
  await openPath(path);
}

export async function onClipProgress(
  handler: (payload: ClipProgressEvent) => void
): Promise<UnlistenFn> {
  return listen<ClipProgressEvent>("clip://progress", (e) => handler(e.payload));
}

export async function onClipStatus(
  handler: (payload: ClipStatusEvent) => void
): Promise<UnlistenFn> {
  return listen<ClipStatusEvent>("clip://status", (e) => handler(e.payload));
}

export async function onClipLog(
  handler: (payload: ClipLogEvent) => void
): Promise<UnlistenFn> {
  return listen<ClipLogEvent>("clip://log", (e) => handler(e.payload));
}

export async function onLiveStatus(
  handler: (payload: LiveSessionState) => void
): Promise<UnlistenFn> {
  return listen<LiveSessionState>("live://status", (e) => handler(e.payload));
}

export async function onLiveChat(
  handler: (payload: LiveChatMessageEvent) => void
): Promise<UnlistenFn> {
  return listen<LiveChatMessageEvent>("live://chat", (e) => handler(e.payload));
}

export async function onLiveSpike(
  handler: (payload: LiveSpikeEvent) => void
): Promise<UnlistenFn> {
  return listen<LiveSpikeEvent>("live://spike", (e) => handler(e.payload));
}
