pub mod chat_spikes;
pub mod commands;
pub mod config;
pub mod discover;
pub mod live_recorder;
pub mod models;
pub mod process;
pub mod queue;
pub mod splitter;
pub mod ytdlp;

use std::sync::Arc;
use tauri::{Manager, RunEvent};

use crate::discover::DiscoverCache;
use crate::live_recorder::LiveRecorderManager;
use crate::queue::QueueManager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = tokio_rustls::rustls::crypto::ring::default_provider().install_default();
    let initial_settings = config::load_settings();
    let queue_manager = Arc::new(QueueManager::new(initial_settings.max_concurrent));
    let discover_cache = Arc::new(DiscoverCache::new());
    let live_recorder = Arc::new(LiveRecorderManager::new());

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(queue_manager)
        .manage(discover_cache)
        .manage(live_recorder)
        .invoke_handler(tauri::generate_handler![
            commands::check_environment,
            commands::get_settings,
            commands::save_settings,
            commands::fetch_video_info,
            commands::resolve_stream_url,
            commands::generate_auto_split,
            commands::parse_bulk_clips,
            commands::enqueue_clips,
            commands::cancel_clip,
            commands::cancel_all_clips,
            commands::retry_clip,
            commands::discover_trends,
            commands::discover_streams,
            commands::analyze_vod_chat_spikes,
            commands::start_live_recording,
            commands::stop_live_recording,
            commands::get_live_session,
            commands::add_live_bookmark,
            commands::cut_local_clip,
        ])
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(|app_handle, event| {
        if let RunEvent::ExitRequested { .. } | RunEvent::Exit = event {
            if let Some(queue) = app_handle.try_state::<Arc<QueueManager>>() {
                let q = queue.inner().clone();
                tauri::async_runtime::block_on(async move {
                    q.cancel_all().await;
                });
            }
            if let Some(recorder) = app_handle.try_state::<Arc<LiveRecorderManager>>() {
                let r = recorder.inner().clone();
                tauri::async_runtime::block_on(async move {
                    r.stop_recording(None).await;
                });
            }
        }
    });
}
