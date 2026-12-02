use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnvironmentStatus {
    pub yt_dlp_found: bool,
    pub yt_dlp_path: Option<String>,
    pub yt_dlp_version: Option<String>,
    pub ffmpeg_found: bool,
    pub ffmpeg_path: Option<String>,
    pub ffmpeg_version: Option<String>,
    pub ffprobe_found: bool,
    pub ffprobe_path: Option<String>,
    pub node_found: bool,
    pub node_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoFormatSummary {
    pub height: u32,
    pub fps: Option<f64>,
    pub ext: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChapterInfo {
    pub title: String,
    pub start_time: f64,
    pub end_time: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HeatmapSegment {
    pub start_time: f64,
    pub end_time: f64,
    pub value: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoMetadata {
    pub id: String,
    pub url: String,
    pub title: String,
    pub channel: String,
    pub duration: f64,
    pub thumbnail: Option<String>,
    pub is_live: bool,
    pub was_live: bool,
    pub available_heights: Vec<u32>,
    pub formats: Vec<VideoFormatSummary>,
    pub chapters: Vec<ChapterInfo>,
    #[serde(default)]
    pub heatmap: Vec<HeatmapSegment>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CutMode {
    Fast,
    Precise,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum QualityPreset {
    Best,
    P2160,
    P1440,
    P1080,
    P720,
    P480,
    AudioOnly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VideoContainer {
    Mp4,
    Mkv,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AudioFormat {
    Mp3,
    M4a,
    Opus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CookiesSource {
    None,
    Chrome,
    Edge,
    Firefox,
    Brave,
    File,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    pub output_dir: String,
    pub quality: QualityPreset,
    pub video_container: VideoContainer,
    pub audio_format: AudioFormat,
    pub cut_mode: CutMode,
    pub max_concurrent: usize,
    pub filename_template: String,
    pub cookies_source: CookiesSource,
    pub cookies_file: Option<String>,
    pub custom_ytdlp_path: Option<String>,
    pub custom_ffmpeg_path: Option<String>,
    pub prefer_hls_for_vod: bool,
    #[serde(default)]
    pub twitch_client_id: Option<String>,
    #[serde(default)]
    pub twitch_token: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipInput {
    pub id: String,
    pub url: String,
    pub video_title: String,
    pub video_duration: Option<f64>,
    pub start_secs: f64,
    pub end_secs: f64,
    pub label: String,
    pub index: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClipStatusKind {
    Pending,
    Downloading,
    Processing,
    Done,
    Cancelled,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipProgressEvent {
    pub job_id: String,
    pub percent: f64,
    pub speed: Option<String>,
    pub eta: Option<String>,
    pub downloaded_bytes: Option<u64>,
    pub stage: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipStatusEvent {
    pub job_id: String,
    pub status: ClipStatusKind,
    pub output_path: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClipLogEvent {
    pub job_id: String,
    pub line: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoSplitParams {
    pub total_duration: f64,
    pub range_start: Option<f64>,
    pub range_end: Option<f64>,
    pub chunk_secs: f64,
    pub overlap_secs: f64,
    pub prefix: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct GeneratedClip {
    pub start_secs: f64,
    pub end_secs: f64,
    pub label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BulkParseLineError {
    pub line_number: usize,
    pub raw: String,
    pub error: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BulkParseResult {
    pub clips: Vec<GeneratedClip>,
    pub errors: Vec<BulkParseLineError>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrendItem {
    pub platform: String,
    pub id: String,
    pub title: String,
    pub channel: String,
    pub url: String,
    pub thumbnail: Option<String>,
    pub views: u64,
    pub age_hours: f64,
    pub views_per_hour: f64,
    pub duration_sec: f64,
    pub has_heatmap: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrendSearchResponse {
    pub query: String,
    pub hours: f64,
    pub cached: bool,
    pub items: Vec<TrendItem>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamItem {
    pub platform: String,
    pub channel: String,
    pub title: String,
    pub url: String,
    pub viewers: u64,
    pub live_for_secs: Option<u64>,
    pub preview_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamSearchResponse {
    pub query: String,
    pub cached: bool,
    pub items: Vec<StreamItem>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSpikeMoment {
    pub start_secs: f64,
    pub end_secs: f64,
    pub peak_secs: f64,
    pub score: f64,
    pub message_count: usize,
    pub hype_count: usize,
    pub sample_messages: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSpikeAnalysisResult {
    pub total_messages: usize,
    pub hype_messages: usize,
    pub duration_secs: f64,
    pub moments: Vec<ChatSpikeMoment>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LiveRecordingStatusKind {
    Idle,
    Recording,
    Stopping,
    Stopped,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveSpikeEvent {
    pub id: String,
    pub offset_secs: f64,
    pub score: f64,
    pub source: String,
    pub label: String,
    pub sample_messages: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveChatMessageEvent {
    pub offset_secs: f64,
    pub user: String,
    pub text: String,
    pub is_hype: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveSessionState {
    pub session_id: Option<String>,
    pub status: LiveRecordingStatusKind,
    pub stream_url: Option<String>,
    pub channel_login: Option<String>,
    pub output_path: Option<String>,
    pub chat_log_path: Option<String>,
    pub elapsed_secs: f64,
    pub irc_connected: bool,
    pub irc_mode: Option<String>,
    pub total_chat_messages: usize,
    pub hype_chat_messages: usize,
    pub spikes: Vec<LiveSpikeEvent>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalCutRequest {
    pub source_path: String,
    pub start_secs: f64,
    pub end_secs: f64,
    pub label: String,
    pub vertical_1080x1920: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalCutResult {
    pub output_path: String,
    pub duration_secs: f64,
    pub vertical: bool,
}
