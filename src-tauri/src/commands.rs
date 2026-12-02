use std::path::PathBuf;
use std::sync::Arc;

use tauri::{AppHandle, State};

use crate::chat_spikes;
use crate::config;
use crate::discover::{self, DiscoverCache};
use crate::live_recorder::{self, LiveRecorderManager};
use crate::models::{
    AppSettings, AutoSplitParams, BulkParseResult, ChatSpikeAnalysisResult, ClipInput,
    EnvironmentStatus, GeneratedClip, LiveSessionState, LiveSpikeEvent, LocalCutRequest,
    LocalCutResult, StreamSearchResponse, TrendSearchResponse, VideoMetadata,
};
use crate::queue::QueueManager;
use crate::splitter;
use crate::ytdlp;

#[tauri::command]
pub fn check_environment() -> EnvironmentStatus {
    let settings = config::load_settings();
    config::check_environment(&settings)
}

#[tauri::command]
pub fn get_settings() -> AppSettings {
    config::load_settings()
}

#[tauri::command]
pub fn save_settings(settings: AppSettings) -> Result<AppSettings, String> {
    config::save_settings(&settings)
}

#[tauri::command]
pub async fn fetch_video_info(url: String) -> Result<VideoMetadata, String> {
    let settings = config::load_settings();
    let env = config::check_environment(&settings);
    let ytdlp_path = env
        .yt_dlp_path
        .as_deref()
        .map(PathBuf::from)
        .ok_or_else(|| "yt-dlp.exe tidak ditemukan. Periksa folder bin/ atau Settings.".to_string())?;

    ytdlp::fetch_metadata(&ytdlp_path, &url, &settings, env.node_found).await
}

#[tauri::command]
pub async fn resolve_stream_url(url: String) -> Result<String, String> {
    let settings = config::load_settings();
    let env = config::check_environment(&settings);
    let ytdlp_path = env
        .yt_dlp_path
        .as_deref()
        .map(PathBuf::from)
        .ok_or_else(|| "yt-dlp.exe tidak ditemukan. Periksa folder bin/ atau Settings.".to_string())?;

    ytdlp::resolve_fallback_stream_url(&ytdlp_path, &url, &settings, env.node_found).await
}

#[tauri::command]
pub fn generate_auto_split(params: AutoSplitParams) -> Result<Vec<GeneratedClip>, String> {
    splitter::generate_auto_splits(&params)
}

#[tauri::command]
pub fn parse_bulk_clips(text: String, total_duration: Option<f64>) -> BulkParseResult {
    splitter::parse_bulk_timestamps(&text, total_duration)
}

#[tauri::command]
pub async fn enqueue_clips(
    app: AppHandle,
    queue: State<'_, Arc<QueueManager>>,
    clips: Vec<ClipInput>,
    settings: AppSettings,
) -> Result<(), String> {
    let saved = config::save_settings(&settings)?;
    queue.enqueue(app, clips, saved).await
}

#[tauri::command]
pub async fn cancel_clip(
    queue: State<'_, Arc<QueueManager>>,
    job_id: String,
) -> Result<(), String> {
    queue.cancel_job(&job_id).await;
    Ok(())
}

#[tauri::command]
pub async fn cancel_all_clips(queue: State<'_, Arc<QueueManager>>) -> Result<(), String> {
    queue.cancel_all().await;
    Ok(())
}

#[tauri::command]
pub async fn retry_clip(
    app: AppHandle,
    queue: State<'_, Arc<QueueManager>>,
    job_id: String,
) -> Result<(), String> {
    queue.retry_job(app, &job_id).await
}

#[tauri::command]
pub async fn discover_trends(
    cache: State<'_, Arc<DiscoverCache>>,
    query: String,
    hours: Option<f64>,
    limit: Option<usize>,
    force_refresh: Option<bool>,
) -> Result<TrendSearchResponse, String> {
    let settings = config::load_settings();
    let env = config::check_environment(&settings);
    let ytdlp_path = env
        .yt_dlp_path
        .as_deref()
        .map(PathBuf::from)
        .ok_or_else(|| "yt-dlp.exe tidak ditemukan. Periksa folder bin/ atau Settings.".to_string())?;

    discover::discover_trends(
        &cache,
        &ytdlp_path,
        &settings,
        env.node_found,
        query,
        hours,
        limit,
        force_refresh.unwrap_or(false),
    )
    .await
}

#[tauri::command]
pub async fn discover_streams(
    cache: State<'_, Arc<DiscoverCache>>,
    query: String,
    limit: Option<usize>,
    include_kick: Option<bool>,
    force_refresh: Option<bool>,
) -> Result<StreamSearchResponse, String> {
    let settings = config::load_settings();
    let env = config::check_environment(&settings);
    let ytdlp_path = env.yt_dlp_path.as_deref().map(PathBuf::from);

    discover::discover_streams(
        &cache,
        ytdlp_path,
        &settings,
        env.node_found,
        query,
        limit,
        include_kick.unwrap_or(false),
        force_refresh.unwrap_or(false),
    )
    .await
}

#[tauri::command]
pub async fn analyze_vod_chat_spikes(
    url: String,
    duration_secs: Option<f64>,
    pre_pad_secs: Option<f64>,
    post_pad_secs: Option<f64>,
    min_z_score: Option<f64>,
    max_moments: Option<usize>,
) -> Result<ChatSpikeAnalysisResult, String> {
    let settings = config::load_settings();
    let env = config::check_environment(&settings);
    let ytdlp_path = env
        .yt_dlp_path
        .as_deref()
        .map(PathBuf::from)
        .ok_or_else(|| "yt-dlp.exe tidak ditemukan. Periksa folder bin/ atau Settings.".to_string())?;

    chat_spikes::analyze_vod_chat_spikes(
        &ytdlp_path,
        &settings,
        env.node_found,
        &url,
        duration_secs,
        pre_pad_secs,
        post_pad_secs,
        min_z_score,
        max_moments,
    )
    .await
}

#[tauri::command]
pub async fn start_live_recording(
    app: AppHandle,
    recorder: State<'_, Arc<LiveRecorderManager>>,
    url: String,
    twitch_channel: Option<String>,
) -> Result<LiveSessionState, String> {
    recorder.start_recording(app, url, twitch_channel).await
}

#[tauri::command]
pub async fn stop_live_recording(
    app: AppHandle,
    recorder: State<'_, Arc<LiveRecorderManager>>,
) -> Result<LiveSessionState, String> {
    Ok(recorder.stop_recording(Some(&app)).await)
}

#[tauri::command]
pub async fn get_live_session(
    recorder: State<'_, Arc<LiveRecorderManager>>,
) -> Result<LiveSessionState, String> {
    Ok(recorder.get_state().await)
}

#[tauri::command]
pub async fn add_live_bookmark(
    app: AppHandle,
    recorder: State<'_, Arc<LiveRecorderManager>>,
    label: Option<String>,
) -> Result<LiveSpikeEvent, String> {
    recorder.add_manual_bookmark(&app, label).await
}

#[tauri::command]
pub async fn cut_local_clip(request: LocalCutRequest) -> Result<LocalCutResult, String> {
    let settings = config::load_settings();
    live_recorder::cut_local_clip(request, &settings).await
}
