use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use regex::Regex;
use reqwest::Client;
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::process::Command;
use tokio::sync::Mutex;
use tokio_rustls::rustls;
use tokio_rustls::TlsConnector;
use url::Url;

use crate::chat_spikes::{extract_runs_text, is_hype_message};
use crate::config;
use crate::models::{
    AppSettings, LiveChatMessageEvent, LiveRecordingStatusKind, LiveSessionState,
    LiveSpikeEvent, LocalCutRequest, LocalCutResult,
};
use crate::process::{configure_background_command, ProcessGuard};
use crate::splitter::{
    format_filename_timestamp, format_timestamp, resolve_non_colliding_path, sanitize_filename,
    validate_range,
};
use crate::ytdlp::push_common_auth_and_runtime_args;

const TWITCH_IRC_HOST: &str = "irc.chat.twitch.tv";
const TWITCH_IRC_TLS_PORT: u16 = 6697;
const TWITCH_IRC_PLAIN_PORT: u16 = 6667;
const SPIKE_COOLDOWN_SECS: f64 = 25.0;

struct LiveRecorderInner {
    state: LiveSessionState,
    started_at: Option<Instant>,
    stop_flag: Option<Arc<AtomicBool>>,
    process_guard: Option<Arc<ProcessGuard>>,
}

pub struct LiveRecorderManager {
    inner: Mutex<LiveRecorderInner>,
}

impl Default for LiveRecorderManager {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveRecorderManager {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(LiveRecorderInner {
                state: idle_session_state(),
                started_at: None,
                stop_flag: None,
                process_guard: None,
            }),
        }
    }

    pub async fn get_state(&self) -> LiveSessionState {
        let mut guard = self.inner.lock().await;
        if guard.state.status == LiveRecordingStatusKind::Recording {
            if let Some(started) = guard.started_at {
                guard.state.elapsed_secs = started.elapsed().as_secs_f64();
            }
        }
        guard.state.clone()
    }

    pub async fn start_recording(
        self: &Arc<Self>,
        app: AppHandle,
        stream_url: String,
        twitch_channel_override: Option<String>,
    ) -> Result<LiveSessionState, String> {
        let trimmed_url = stream_url.trim().to_string();
        if trimmed_url.is_empty() {
            return Err("URL live stream tidak boleh kosong".to_string());
        }

        {
            let guard = self.inner.lock().await;
            if guard.state.status == LiveRecordingStatusKind::Recording {
                return Err("Perekaman live sedang berjalan. Hentikan terlebih dahulu.".to_string());
            }
        }

        let settings = config::load_settings();
        let env = config::check_environment(&settings);
        let ytdlp_path = env
            .yt_dlp_path
            .as_deref()
            .map(PathBuf::from)
            .ok_or_else(|| "yt-dlp.exe tidak ditemukan. Periksa folder bin/ atau Settings.".to_string())?;
        if !env.ffmpeg_found {
            return Err("ffmpeg.exe tidak ditemukan. Periksa folder bin/ atau Settings.".to_string());
        }
        let ffmpeg_dir = env
            .ffmpeg_path
            .as_deref()
            .and_then(|p| Path::new(p).parent())
            .map(|p| p.to_path_buf());

        let out_dir = PathBuf::from(settings.output_dir.trim());
        if settings.output_dir.trim().is_empty() {
            return Err("Folder output belum dipilih".to_string());
        }
        std::fs::create_dir_all(&out_dir)
            .map_err(|e| format!("Gagal membuat folder output '{}': {e}", out_dir.display()))?;

        let channel_login = twitch_channel_override
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.trim_start_matches('#').to_lowercase())
            .or_else(|| extract_twitch_channel_login(&trimmed_url));
        let yt_video_id = if channel_login.is_none() {
            extract_youtube_video_id(&trimmed_url)
        } else {
            None
        };

        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let base_label_owned = channel_login
            .clone()
            .or_else(|| yt_video_id.as_ref().map(|id| format!("yt_{id}")))
            .unwrap_or_else(|| "stream".to_string());
        let safe_stem = format!("live_{}_{}", sanitize_filename(&base_label_owned, 40), ts);
        let output_path = resolve_non_colliding_path(&out_dir, &safe_stem, "mkv");
        let output_stem = output_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&safe_stem)
            .to_string();
        let output_template = out_dir.join(format!("{output_stem}.%(ext)s"));
        let chat_log_path = if channel_login.is_some() || yt_video_id.is_some() {
            Some(out_dir.join(format!("{output_stem}.chat.jsonl")))
        } else {
            None
        };

        let args = build_live_record_args(
            &trimmed_url,
            &output_template,
            ffmpeg_dir.as_deref(),
            &settings,
            env.node_found,
        );

        let mut cmd = Command::new(&ytdlp_path);
        cmd.args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        configure_background_command(&mut cmd);

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("Gagal memulai perekaman yt-dlp: {e}"))?;
        let proc_guard = Arc::new(ProcessGuard::attach(&child));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let session_id = uuid::Uuid::new_v4().to_string();
        let started_at = Instant::now();

        let new_state = LiveSessionState {
            session_id: Some(session_id.clone()),
            status: LiveRecordingStatusKind::Recording,
            stream_url: Some(trimmed_url.clone()),
            channel_login: channel_login.clone(),
            output_path: Some(output_path.to_string_lossy().to_string()),
            chat_log_path: chat_log_path
                .as_ref()
                .map(|p| p.to_string_lossy().to_string()),
            elapsed_secs: 0.0,
            irc_connected: false,
            irc_mode: None,
            total_chat_messages: 0,
            hype_chat_messages: 0,
            spikes: Vec::new(),
            error: None,
        };

        {
            let mut guard = self.inner.lock().await;
            guard.state = new_state.clone();
            guard.started_at = Some(started_at);
            guard.stop_flag = Some(stop_flag.clone());
            guard.process_guard = Some(proc_guard.clone());
        }

        let _ = app.emit("live://status", &new_state);

        // Parse actual destination path from yt-dlp stdout while draining buffers
        if let Some(stdout) = child.stdout.take() {
            let mgr_for_out = self.clone();
            let app_for_out = app.clone();
            let sid_for_out = session_id.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stdout).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    let trimmed = line.trim();
                    let detected_path = trimmed
                        .strip_prefix("[download] Destination: ")
                        .or_else(|| trimmed.strip_prefix("[Merger] Merging formats into "))
                        .map(|p| p.trim().trim_matches('"').to_string())
                        .filter(|p| !p.is_empty());

                    if let Some(actual_path) = detected_path {
                        let mut guard = mgr_for_out.inner.lock().await;
                        if guard.state.session_id.as_deref() == Some(&sid_for_out)
                            && guard.state.output_path.as_deref() != Some(actual_path.as_str())
                        {
                            guard.state.output_path = Some(actual_path);
                            let snapshot = guard.state.clone();
                            drop(guard);
                            let _ = app_for_out.emit("live://status", &snapshot);
                        }
                    }
                }
            });
        }

        // Capture last 15 stderr lines so real yt-dlp errors are surfaced
        let stderr_lines = Arc::new(Mutex::new(VecDeque::<String>::with_capacity(15)));
        let stderr_task = child.stderr.take().map(|stderr| {
            let buf = stderr_lines.clone();
            tokio::spawn(async move {
                let mut reader = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    let trimmed = line.trim().to_string();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let mut guard = buf.lock().await;
                    if guard.len() >= 15 {
                        guard.pop_front();
                    }
                    guard.push_back(trimmed);
                }
            })
        });

        // Monitor yt-dlp process exit
        let mgr_for_proc = self.clone();
        let app_for_proc = app.clone();
        let stop_for_proc = stop_flag.clone();
        let sid_for_proc = session_id.clone();
        tokio::spawn(async move {
            let wait_res = child.wait().await;
            stop_for_proc.store(true, Ordering::SeqCst);
            if let Some(handle) = stderr_task {
                let _ = handle.await;
            }
            let error_detail = {
                let guard = stderr_lines.lock().await;
                guard
                    .iter()
                    .rev()
                    .find(|l| l.contains("ERROR:"))
                    .or_else(|| guard.back())
                    .cloned()
            };

            let snapshot = {
                let mut guard = mgr_for_proc.inner.lock().await;
                if guard.state.session_id.as_deref() != Some(&sid_for_proc) {
                    return;
                }
                if let Some(started) = guard.started_at {
                    guard.state.elapsed_secs = started.elapsed().as_secs_f64();
                }
                guard.state.irc_connected = false;
                guard.process_guard = None;

                if guard.state.status == LiveRecordingStatusKind::Recording
                    || guard.state.status == LiveRecordingStatusKind::Stopping
                {
                    match wait_res {
                        Ok(status) if status.success() || guard.state.status == LiveRecordingStatusKind::Stopping => {
                            guard.state.status = LiveRecordingStatusKind::Stopped;
                        }
                        Ok(status) => {
                            guard.state.status = LiveRecordingStatusKind::Error;
                            guard.state.error = Some(match error_detail {
                                Some(detail) => format!(
                                    "Perekaman live berhenti tidak terduga (exit {:?}): {detail}",
                                    status.code()
                                ),
                                None => format!(
                                    "Perekaman live berhenti tidak terduga (exit {:?})",
                                    status.code()
                                ),
                            });
                        }
                        Err(e) => {
                            guard.state.status = LiveRecordingStatusKind::Error;
                            guard.state.error = Some(format!("Proses perekaman error: {e}"));
                        }
                    }
                }
                guard.state.clone()
            };

            let _ = app_for_proc.emit("live://status", &snapshot);
        });

        // Start Twitch IRC or YouTube Live Chat watcher
        if let (Some(chan), Some(log_path)) = (channel_login, chat_log_path.clone()) {
            let mgr_for_irc = self.clone();
            let app_for_irc = app.clone();
            let stop_for_irc = stop_flag;
            let sid_for_irc = session_id;
            tokio::spawn(async move {
                run_twitch_irc_watcher(
                    mgr_for_irc,
                    app_for_irc,
                    sid_for_irc,
                    chan,
                    log_path,
                    started_at,
                    stop_for_irc,
                )
                .await;
            });
        } else if let (Some(vid), Some(log_path)) = (yt_video_id, chat_log_path) {
            let mgr_for_yt = self.clone();
            let app_for_yt = app.clone();
            let stop_for_yt = stop_flag;
            let sid_for_yt = session_id;
            tokio::spawn(async move {
                run_youtube_live_chat_watcher(
                    mgr_for_yt,
                    app_for_yt,
                    sid_for_yt,
                    vid,
                    log_path,
                    started_at,
                    stop_for_yt,
                )
                .await;
            });
        }

        Ok(new_state)
    }

    pub async fn stop_recording(&self, app: Option<&AppHandle>) -> LiveSessionState {
        let (proc_guard, stop_flag) = {
            let mut guard = self.inner.lock().await;
            if guard.state.status == LiveRecordingStatusKind::Recording {
                guard.state.status = LiveRecordingStatusKind::Stopping;
                if let Some(started) = guard.started_at {
                    guard.state.elapsed_secs = started.elapsed().as_secs_f64();
                }
            }
            (guard.process_guard.clone(), guard.stop_flag.clone())
        };

        if let Some(flag) = stop_flag {
            flag.store(true, Ordering::SeqCst);
        }
        if let Some(pg) = proc_guard {
            pg.terminate();
        }

        let snapshot = {
            let mut guard = self.inner.lock().await;
            if guard.state.status == LiveRecordingStatusKind::Stopping {
                guard.state.status = LiveRecordingStatusKind::Stopped;
            }
            guard.state.irc_connected = false;
            guard.process_guard = None;
            guard.state.clone()
        };

        if let Some(handle) = app {
            let _ = handle.emit("live://status", &snapshot);
        }
        snapshot
    }

    pub async fn add_manual_bookmark(
        &self,
        app: &AppHandle,
        label: Option<String>,
    ) -> Result<LiveSpikeEvent, String> {
        let (spike, snapshot) = {
            let mut guard = self.inner.lock().await;
            if guard.state.status != LiveRecordingStatusKind::Recording {
                return Err("Bookmark manual hanya bisa ditambahkan saat live recording aktif.".to_string());
            }
            let offset_secs = guard
                .started_at
                .map(|s| s.elapsed().as_secs_f64())
                .unwrap_or(guard.state.elapsed_secs);
            guard.state.elapsed_secs = offset_secs;

            let idx = guard.state.spikes.len() + 1;
            let clean_label = label
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("Bookmark {idx}"));

            let spike = LiveSpikeEvent {
                id: uuid::Uuid::new_v4().to_string(),
                offset_secs: (offset_secs * 10.0).round() / 10.0,
                score: 10.0,
                source: "manual".to_string(),
                label: clean_label,
                sample_messages: Vec::new(),
            };
            guard.state.spikes.push(spike.clone());
            (spike, guard.state.clone())
        };

        let _ = app.emit("live://spike", &spike);
        let _ = app.emit("live://status", &snapshot);
        Ok(spike)
    }
}

fn idle_session_state() -> LiveSessionState {
    LiveSessionState {
        session_id: None,
        status: LiveRecordingStatusKind::Idle,
        stream_url: None,
        channel_login: None,
        output_path: None,
        chat_log_path: None,
        elapsed_secs: 0.0,
        irc_connected: false,
        irc_mode: None,
        total_chat_messages: 0,
        hype_chat_messages: 0,
        spikes: Vec::new(),
        error: None,
    }
}

pub fn extract_twitch_channel_login(raw_url: &str) -> Option<String> {
    let parsed = Url::parse(raw_url.trim()).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    if host != "twitch.tv" && host != "www.twitch.tv" && host != "m.twitch.tv" {
        return None;
    }
    let seg = parsed.path_segments()?.find(|s| !s.is_empty())?;
    let lower = seg.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "videos" | "directory" | "downloads" | "jobs" | "p" | "settings" | "subscriptions"
    ) {
        return None;
    }
    if lower
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        Some(lower)
    } else {
        None
    }
}

pub fn parse_irc_privmsg(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    let without_tags = if trimmed.starts_with('@') {
        trimmed.split_once(' ')?.1
    } else {
        trimmed
    };

    let rest = without_tags.strip_prefix(':')?;
    let (prefix, after_prefix) = rest.split_once(' ')?;
    let user = prefix.split('!').next()?.trim();
    if user.is_empty() {
        return None;
    }

    let after_cmd = after_prefix.strip_prefix("PRIVMSG ")?;
    let (_target, msg) = after_cmd.split_once(" :")?;
    Some((user.to_string(), msg.to_string()))
}

struct RollingSpikeDetector {
    weights_by_sec: HashMap<u64, f64>,
    recent_samples: VecDeque<(u64, String)>,
    last_spike_offset: f64,
}

impl RollingSpikeDetector {
    fn new() -> Self {
        Self {
            weights_by_sec: HashMap::new(),
            recent_samples: VecDeque::new(),
            last_spike_offset: -100.0,
        }
    }

    fn record(&mut self, offset_secs: f64, weight: f64, text: &str) -> Option<(f64, Vec<String>)> {
        let cur_sec = offset_secs.max(0.0).floor() as u64;
        *self.weights_by_sec.entry(cur_sec).or_insert(0.0) += weight;

        let cutoff = cur_sec.saturating_sub(70);
        self.weights_by_sec.retain(|&sec, _| sec >= cutoff);

        let clean = text.trim();
        if !clean.is_empty() {
            let short: String = clean.chars().take(80).collect();
            self.recent_samples.push_back((cur_sec, short));
            while let Some(&(s, _)) = self.recent_samples.front() {
                if s + 8 < cur_sec || self.recent_samples.len() > 24 {
                    self.recent_samples.pop_front();
                } else {
                    break;
                }
            }
        }

        if cur_sec < 20 || (offset_secs - self.last_spike_offset) < SPIKE_COOLDOWN_SECS {
            return None;
        }

        let burst_start = cur_sec.saturating_sub(4);
        let burst_5s: f64 = (burst_start..=cur_sec)
            .filter_map(|s| self.weights_by_sec.get(&s))
            .sum();

        if burst_5s < 4.0 {
            return None;
        }

        // Compute up to 12 previous 5s windows for baseline mean/std
        let mut buckets = Vec::with_capacity(12);
        for b in 0..12u64 {
            let end_b = burst_start.checked_sub(1 + b * 5);
            let Some(eb) = end_b else { break };
            let sb = eb.saturating_sub(4);
            let sum: f64 = (sb..=eb).filter_map(|s| self.weights_by_sec.get(&s)).sum();
            buckets.push(sum);
        }

        if buckets.len() < 3 {
            return None;
        }

        let n = buckets.len() as f64;
        let mean = buckets.iter().sum::<f64>() / n;
        let var = buckets
            .iter()
            .map(|&v| {
                let d = v - mean;
                d * d
            })
            .sum::<f64>()
            / n;
        let std_dev = var.sqrt();

        let threshold = mean + (2.0 * std_dev).max(2.5);
        if burst_5s <= threshold {
            return None;
        }

        let z_score = if std_dev > 1e-6 {
            (burst_5s - mean) / std_dev
        } else {
            burst_5s - mean
        };

        self.last_spike_offset = offset_secs;
        let mut samples = Vec::new();
        for (_, msg) in self.recent_samples.iter().rev() {
            if samples.len() >= 3 {
                break;
            }
            if !samples.contains(msg) {
                samples.push(msg.clone());
            }
        }
        samples.reverse();
        Some(((z_score * 100.0).round() / 100.0, samples))
    }
}

async fn connect_twitch_irc(
    channel_login: &str,
) -> Result<
    (
        Box<dyn tokio::io::AsyncRead + Unpin + Send>,
        Box<dyn tokio::io::AsyncWrite + Unpin + Send>,
        &'static str,
    ),
    String,
> {
    let nick_num = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| (d.subsec_nanos() % 90_000) + 10_000)
        .unwrap_or(12345);
    let login_cmd = format!("NICK justinfan{nick_num}\r\nJOIN #{channel_login}\r\n");

    // Ensure rustls CryptoProvider is installed when both ring and aws-lc-rs are present
    let _ = rustls::crypto::ring::default_provider().install_default();

    // Primary: TLS 6697
    let mut root_store = rustls::RootCertStore::empty();
    root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let tls_cfg = rustls::ClientConfig::builder()
        .with_root_certificates(root_store)
        .with_no_client_auth();
    let connector = TlsConnector::from(Arc::new(tls_cfg));

    if let Ok(Ok(tcp)) = tokio::time::timeout(
        Duration::from_secs(8),
        TcpStream::connect((TWITCH_IRC_HOST, TWITCH_IRC_TLS_PORT)),
    )
    .await
    {
        if let Ok(server_name) = rustls::pki_types::ServerName::try_from(TWITCH_IRC_HOST.to_string())
        {
            if let Ok(mut tls_stream) = connector.connect(server_name, tcp).await {
                if tls_stream.write_all(login_cmd.as_bytes()).await.is_ok() {
                    let (rd, wr) = tokio::io::split(tls_stream);
                    return Ok((Box::new(rd), Box::new(wr), "TLS :6697"));
                }
            }
        }
    }

    // Fallback: Plain TCP 6667
    let mut plain = tokio::time::timeout(
        Duration::from_secs(8),
        TcpStream::connect((TWITCH_IRC_HOST, TWITCH_IRC_PLAIN_PORT)),
    )
    .await
    .map_err(|_| "Twitch IRC timeout".to_string())?
    .map_err(|e| format!("Gagal terhubung ke Twitch IRC: {e}"))?;

    plain
        .write_all(login_cmd.as_bytes())
        .await
        .map_err(|e| format!("Gagal kirim login Twitch IRC: {e}"))?;
    let (rd, wr) = tokio::io::split(plain);
    Ok((Box::new(rd), Box::new(wr), "TCP :6667"))
}

async fn run_twitch_irc_watcher(
    mgr: Arc<LiveRecorderManager>,
    app: AppHandle,
    session_id: String,
    channel_login: String,
    chat_log_path: PathBuf,
    started_at: Instant,
    stop_flag: Arc<AtomicBool>,
) {
    let conn = match connect_twitch_irc(&channel_login).await {
        Ok(c) => c,
        Err(_) => return,
    };
    let (reader_half, mut writer_half, mode) = conn;

    {
        let mut guard = mgr.inner.lock().await;
        if guard.state.session_id.as_deref() != Some(&session_id) {
            return;
        }
        guard.state.irc_connected = true;
        guard.state.irc_mode = Some(mode.to_string());
        let snapshot = guard.state.clone();
        let _ = app.emit("live://status", &snapshot);
    }

    let mut chat_file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&chat_log_path)
        .ok();

    let mut lines = BufReader::new(reader_half).lines();
    let mut detector = RollingSpikeDetector::new();

    while !stop_flag.load(Ordering::SeqCst) {
        let next_line = tokio::time::timeout(Duration::from_secs(1), lines.next_line()).await;
        let line = match next_line {
            Ok(Ok(Some(l))) => l,
            Ok(Ok(None)) | Ok(Err(_)) => break,
            Err(_) => continue, // 1s tick to re-check stop_flag
        };

        if let Some(ping_payload) = line.strip_prefix("PING ") {
            let pong = format!("PONG {ping_payload}\r\n");
            let _ = writer_half.write_all(pong.as_bytes()).await;
            continue;
        }

        let Some((user, text)) = parse_irc_privmsg(&line) else {
            continue;
        };

        let hype = is_hype_message(&text);
        if !record_live_chat_message(
            &mgr,
            &app,
            &session_id,
            started_at,
            chat_file.as_mut(),
            &mut detector,
            user,
            text,
            hype,
            "irc",
            "IRC Spike",
            true,
        )
        .await
        {
            break;
        }
    }

    let mut guard = mgr.inner.lock().await;
    if guard.state.session_id.as_deref() == Some(&session_id) {
        guard.state.irc_connected = false;
        let snapshot = guard.state.clone();
        let _ = app.emit("live://status", &snapshot);
    }
}

async fn record_live_chat_message(
    mgr: &Arc<LiveRecorderManager>,
    app: &AppHandle,
    session_id: &str,
    started_at: Instant,
    chat_file: Option<&mut File>,
    detector: &mut RollingSpikeDetector,
    user: String,
    text: String,
    hype: bool,
    spike_source: &str,
    spike_label_prefix: &str,
    allow_spike: bool,
) -> bool {
    let offset_secs = (started_at.elapsed().as_secs_f64() * 10.0).round() / 10.0;
    let unix_ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    if let Some(file) = chat_file {
        let json_line = json!({
            "t": unix_ts,
            "offset": offset_secs,
            "user": user,
            "text": text,
            "hype": hype
        });
        let _ = writeln!(file, "{json_line}");
    }

    let chat_ev = LiveChatMessageEvent {
        offset_secs,
        user,
        text: text.clone(),
        is_hype: hype,
    };
    let _ = app.emit("live://chat", &chat_ev);

    let maybe_spike = if allow_spike {
        let weight = if hype { 2.0 } else { 1.0 };
        detector.record(offset_secs, weight, &text)
    } else {
        None
    };

    let mut emit_spike: Option<LiveSpikeEvent> = None;
    let mut emit_status: Option<LiveSessionState> = None;

    {
        let mut guard = mgr.inner.lock().await;
        if guard.state.session_id.as_deref() != Some(session_id) {
            return false;
        }
        guard.state.elapsed_secs = started_at.elapsed().as_secs_f64();
        guard.state.total_chat_messages += 1;
        if hype {
            guard.state.hype_chat_messages += 1;
        }

        if let Some((score, samples)) = maybe_spike {
            let idx = guard.state.spikes.len() + 1;
            let spike = LiveSpikeEvent {
                id: uuid::Uuid::new_v4().to_string(),
                offset_secs,
                score,
                source: spike_source.to_string(),
                label: format!("{spike_label_prefix} {idx}"),
                sample_messages: samples,
            };
            guard.state.spikes.push(spike.clone());
            emit_spike = Some(spike);
            emit_status = Some(guard.state.clone());
        } else if guard.state.total_chat_messages % 5 == 0 {
            emit_status = Some(guard.state.clone());
        }
    }

    if let Some(sp) = emit_spike {
        let _ = app.emit("live://spike", &sp);
    }
    if let Some(st) = emit_status {
        let _ = app.emit("live://status", &st);
    }
    true
}

pub fn extract_youtube_video_id(raw_url: &str) -> Option<String> {
    let parsed = Url::parse(raw_url.trim()).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    let is_valid_id = |s: &str| {
        s.len() == 11
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    };

    if host == "youtu.be" {
        let id = parsed.path_segments()?.find(|s| !s.is_empty())?;
        return is_valid_id(id).then(|| id.to_string());
    }
    if host == "youtube.com" || host.ends_with(".youtube.com") {
        if let Some((_, v)) = parsed.query_pairs().find(|(k, _)| k == "v") {
            if is_valid_id(&v) {
                return Some(v.into_owned());
            }
        }
        let segs: Vec<&str> = parsed.path_segments()?.filter(|s| !s.is_empty()).collect();
        if segs.len() >= 2 && matches!(segs[0], "live" | "embed" | "shorts") && is_valid_id(segs[1])
        {
            return Some(segs[1].to_string());
        }
    }
    None
}

pub fn extract_yt_bootstrap(html: &str) -> Option<(String, String, String)> {
    static KEY_RE: OnceLock<Regex> = OnceLock::new();
    static VER_RE: OnceLock<Regex> = OnceLock::new();
    static CONT_RE: OnceLock<Regex> = OnceLock::new();

    let key_re = KEY_RE
        .get_or_init(|| Regex::new(r#""INNERTUBE_API_KEY":"([^"]+)""#).expect("valid key regex"));
    let ver_re = VER_RE.get_or_init(|| {
        Regex::new(r#""INNERTUBE_CLIENT_VERSION":"([^"]+)""#).expect("valid ver regex")
    });
    let cont_re = CONT_RE
        .get_or_init(|| Regex::new(r#""continuation":"([^"]{40,})""#).expect("valid cont regex"));

    let api_key = key_re.captures(html)?.get(1)?.as_str().to_string();
    let client_ver = ver_re.captures(html)?.get(1)?.as_str().to_string();
    let continuation = cont_re.captures(html)?.get(1)?.as_str().to_string();
    Some((api_key, client_ver, continuation))
}

pub fn parse_yt_live_chat_response(
    val: &Value,
) -> (Vec<(String, String, String, bool)>, Option<(String, u64)>) {
    let mut messages = Vec::new();
    let lcc = val.pointer("/continuationContents/liveChatContinuation");

    if let Some(actions) = lcc.and_then(|v| v.get("actions")).and_then(|v| v.as_array()) {
        for action in actions {
            let Some(item) = action.pointer("/addChatItemAction/item") else {
                continue;
            };
            let (renderer, is_paid) = if let Some(r) = item.get("liveChatTextMessageRenderer") {
                (r, false)
            } else if let Some(r) = item.get("liveChatPaidMessageRenderer") {
                (r, true)
            } else {
                continue;
            };

            let msg_id = renderer
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let author = renderer
                .pointer("/authorName/simpleText")
                .and_then(|v| v.as_str())
                .unwrap_or("YouTubeUser")
                .to_string();
            let text = renderer
                .get("message")
                .map(extract_runs_text)
                .unwrap_or_default();

            if !text.is_empty() {
                messages.push((msg_id, author, text, is_paid));
            }
        }
    }

    let next_cont = lcc
        .and_then(|v| v.get("continuations"))
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .and_then(|c| {
            c.get("invalidationContinuationData")
                .or_else(|| c.get("timedContinuationData"))
                .or_else(|| c.get("reloadContinuationData"))
        })
        .and_then(|data| {
            let token = data.get("continuation")?.as_str()?.to_string();
            let timeout_ms = data
                .get("timeoutMs")
                .and_then(|v| v.as_u64())
                .unwrap_or(2000)
                .clamp(1000, 5000);
            Some((token, timeout_ms))
        });

    (messages, next_cont)
}

async fn run_youtube_live_chat_watcher(
    mgr: Arc<LiveRecorderManager>,
    app: AppHandle,
    session_id: String,
    video_id: String,
    chat_log_path: PathBuf,
    started_at: Instant,
    stop_flag: Arc<AtomicBool>,
) {
    let client = match Client::builder()
        .timeout(Duration::from_secs(10))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .build()
    {
        Ok(c) => c,
        Err(_) => return,
    };

    let page_url = format!("https://www.youtube.com/live_chat?is_popout=1&v={video_id}");
    let html = match client.get(&page_url).send().await {
        Ok(resp) if resp.status().is_success() => match resp.text().await {
            Ok(t) => t,
            Err(_) => return,
        },
        _ => return,
    };

    let Some((api_key, client_ver, mut continuation)) = extract_yt_bootstrap(&html) else {
        return;
    };

    {
        let mut guard = mgr.inner.lock().await;
        if guard.state.session_id.as_deref() != Some(&session_id) {
            return;
        }
        guard.state.irc_connected = true;
        guard.state.irc_mode = Some("YT Live Chat".to_string());
        let snapshot = guard.state.clone();
        let _ = app.emit("live://status", &snapshot);
    }

    let mut chat_file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&chat_log_path)
        .ok();
    let mut detector = RollingSpikeDetector::new();
    let mut seen_order: VecDeque<String> = VecDeque::with_capacity(600);
    let mut seen_set: HashSet<String> = HashSet::with_capacity(600);
    let mut first_poll = true;
    let endpoint = format!(
        "https://www.youtube.com/youtubei/v1/live_chat/get_live_chat?key={api_key}"
    );

    while !stop_flag.load(Ordering::SeqCst) {
        let body = json!({
            "context": {
                "client": {
                    "clientName": "WEB",
                    "clientVersion": client_ver
                }
            },
            "continuation": continuation
        });

        let val = match client.post(&endpoint).json(&body).send().await {
            Ok(resp) if resp.status().is_success() => match resp.json::<Value>().await {
                Ok(v) => v,
                Err(_) => break,
            },
            _ => break,
        };

        let (messages, next_cont) = parse_yt_live_chat_response(&val);
        let msg_total = messages.len();
        for (idx, (msg_id, author, text, is_paid)) in messages.into_iter().enumerate() {
            if !msg_id.is_empty() {
                if seen_set.contains(&msg_id) {
                    continue;
                }
                if seen_order.len() >= 600 {
                    if let Some(old) = seen_order.pop_front() {
                        seen_set.remove(&old);
                    }
                }
                seen_order.push_back(msg_id.clone());
                seen_set.insert(msg_id);
            }

            // On first poll, only show last 10 backlog messages and skip spike scoring
            if first_poll && idx + 10 < msg_total {
                continue;
            }

            let hype = is_paid || is_hype_message(&text);
            if !record_live_chat_message(
                &mgr,
                &app,
                &session_id,
                started_at,
                chat_file.as_mut(),
                &mut detector,
                author,
                text,
                hype,
                "yt-chat",
                "YT Spike",
                !first_poll,
            )
            .await
            {
                break;
            }
        }
        first_poll = false;

        let Some((next_token, timeout_ms)) = next_cont else {
            break;
        };
        continuation = next_token;

        let steps = (timeout_ms / 250).max(1);
        for _ in 0..steps {
            if stop_flag.load(Ordering::SeqCst) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    let mut guard = mgr.inner.lock().await;
    if guard.state.session_id.as_deref() == Some(&session_id) {
        guard.state.irc_connected = false;
        let snapshot = guard.state.clone();
        let _ = app.emit("live://status", &snapshot);
    }
}

pub fn build_live_record_args(
    stream_url: &str,
    output_template: &Path,
    ffmpeg_dir: Option<&Path>,
    settings: &AppSettings,
    use_node_js_runtime: bool,
) -> Vec<String> {
    let mut args = vec![
        "--no-playlist".to_string(),
        "--no-color".to_string(),
        "--newline".to_string(),
        "--no-part".to_string(),
        "--hls-use-mpegts".to_string(),
        "--merge-output-format".to_string(),
        "mkv".to_string(),
        "-f".to_string(),
        "best[height<=1080]/bestvideo[height<=1080]+bestaudio/best".to_string(),
    ];
    if let Some(dir) = ffmpeg_dir {
        args.push("--ffmpeg-location".to_string());
        args.push(dir.to_string_lossy().to_string());
    }
    push_common_auth_and_runtime_args(&mut args, settings, use_node_js_runtime);
    args.push("-o".to_string());
    args.push(output_template.to_string_lossy().to_string());
    args.push(stream_url.to_string());
    args
}

pub fn build_local_cut_args(
    source_path: &Path,
    start_secs: f64,
    duration_secs: f64,
    vertical_1080x1920: bool,
    output_path: &Path,
) -> Vec<String> {
    let mut args = vec![
        "-y".to_string(),
        "-ss".to_string(),
        format_timestamp(start_secs),
        "-i".to_string(),
        source_path.to_string_lossy().to_string(),
        "-t".to_string(),
        format!("{duration_secs:.3}"),
    ];

    if vertical_1080x1920 {
        args.push("-vf".to_string());
        args.push(
            "scale=1080:1920:force_original_aspect_ratio=increase,crop=1080:1920,setsar=1"
                .to_string(),
        );
    }

    args.extend([
        "-c:v".to_string(),
        "libx264".to_string(),
        "-preset".to_string(),
        "veryfast".to_string(),
        "-crf".to_string(),
        "20".to_string(),
        "-c:a".to_string(),
        "aac".to_string(),
        "-b:a".to_string(),
        "160k".to_string(),
        "-movflags".to_string(),
        "+faststart".to_string(),
        output_path.to_string_lossy().to_string(),
    ]);

    args
}

pub async fn cut_local_clip(
    request: LocalCutRequest,
    settings: &AppSettings,
) -> Result<LocalCutResult, String> {
    let source = PathBuf::from(request.source_path.trim());
    if !source.is_file() {
        return Err(format!("File rekaman sumber tidak ditemukan: {}", source.display()));
    }
    if source.metadata().map(|m| m.len()).unwrap_or(0) == 0 {
        return Err(
            "File rekaman masih kosong (0 bytes). Tunggu beberapa detik setelah perekaman dimulai."
                .to_string(),
        );
    }

    validate_range(request.start_secs, request.end_secs, None)?;
    let duration_secs = request.end_secs - request.start_secs;

    let env = config::check_environment(settings);
    let ffmpeg_path = env
        .ffmpeg_path
        .as_deref()
        .map(PathBuf::from)
        .ok_or_else(|| "ffmpeg.exe tidak ditemukan. Periksa folder bin/ atau Settings.".to_string())?;

    let out_dir = PathBuf::from(settings.output_dir.trim());
    if settings.output_dir.trim().is_empty() {
        return Err("Folder output belum dipilih".to_string());
    }
    std::fs::create_dir_all(&out_dir)
        .map_err(|e| format!("Gagal membuat folder output '{}': {e}", out_dir.display()))?;

    let source_stem = source
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("live");
    let label_part = if request.label.trim().is_empty() {
        "clip".to_string()
    } else {
        sanitize_filename(&request.label, 40)
    };
    let ratio_suffix = if request.vertical_1080x1920 {
        "_9x16"
    } else {
        ""
    };
    let stem = format!(
        "{}_{}_{}-{}{}",
        sanitize_filename(source_stem, 40),
        label_part,
        format_filename_timestamp(request.start_secs),
        format_filename_timestamp(request.end_secs),
        ratio_suffix
    );
    let output_path = resolve_non_colliding_path(&out_dir, &stem, "mp4");

    let args = build_local_cut_args(
        &source,
        request.start_secs,
        duration_secs,
        request.vertical_1080x1920,
        &output_path,
    );

    let mut cmd = Command::new(&ffmpeg_path);
    cmd.args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    configure_background_command(&mut cmd);

    let output = cmd
        .output()
        .await
        .map_err(|e| format!("Gagal menjalankan ffmpeg: {e}"))?;

    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if err.is_empty() {
            format!("ffmpeg gagal memotong klip (exit {:?})", output.status.code())
        } else {
            err
        });
    }

    Ok(LocalCutResult {
        output_path: output_path.to_string_lossy().to_string(),
        duration_secs: (duration_secs * 100.0).round() / 100.0,
        vertical: request.vertical_1080x1920,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_extract_twitch_channel_login() {
        assert_eq!(
            extract_twitch_channel_login("https://www.twitch.tv/xQc"),
            Some("xqc".to_string())
        );
        assert_eq!(
            extract_twitch_channel_login("https://twitch.tv/tarik?referrer=raid"),
            Some("tarik".to_string())
        );
        assert_eq!(
            extract_twitch_channel_login("https://www.twitch.tv/directory/all"),
            None
        );
        assert_eq!(
            extract_twitch_channel_login("https://www.youtube.com/watch?v=123"),
            None
        );
    }

    #[test]
    fn test_parse_irc_privmsg() {
        let line = ":viewer123!viewer123@viewer123.tmi.twitch.tv PRIVMSG #xqc :KEKW NO WAY\r\n";
        assert_eq!(
            parse_irc_privmsg(line),
            Some(("viewer123".to_string(), "KEKW NO WAY".to_string()))
        );

        let ping = "PING :tmi.twitch.tv\r\n";
        assert_eq!(parse_irc_privmsg(ping), None);
    }

    #[test]
    fn test_build_local_cut_args_vertical_and_standard() {
        let src = PathBuf::from("D:\\Clips\\live.ts");
        let out = PathBuf::from("D:\\Clips\\out.mp4");

        let v_args = build_local_cut_args(&src, 65.0, 35.0, true, &out);
        assert!(v_args.windows(2).any(|w| w == ["-ss", "00:01:05"]));
        assert!(v_args.iter().any(|a| a.contains("crop=1080:1920")));

        let s_args = build_local_cut_args(&src, 65.0, 35.0, false, &out);
        assert!(!s_args.iter().any(|a| a.contains("crop=1080:1920")));
    }

    #[test]
    fn test_build_live_record_args() {
        let settings = config::default_settings();
        let out = PathBuf::from("D:\\Clips\\live.%(ext)s");
        let args = build_live_record_args(
            "https://www.youtube.com/watch?v=abc",
            &out,
            Some(Path::new("E:\\bin")),
            &settings,
            true,
        );
        assert!(args.contains(&"--no-part".to_string()));
        assert!(args.contains(&"--hls-use-mpegts".to_string()));
        assert!(args.windows(2).any(|w| w == ["--merge-output-format", "mkv"]));
        assert!(args
            .iter()
            .any(|a| a == "best[height<=1080]/bestvideo[height<=1080]+bestaudio/best"));
        assert!(args.windows(2).any(|w| w == ["--js-runtimes", "node"]));
    }

    #[test]
    fn test_extract_youtube_video_id() {
        assert_eq!(
            extract_youtube_video_id("https://www.youtube.com/watch?v=rFZHOHl-L8A"),
            Some("rFZHOHl-L8A".to_string())
        );
        assert_eq!(
            extract_youtube_video_id("https://www.youtube.com/live/rFZHOHl-L8A?feature=share"),
            Some("rFZHOHl-L8A".to_string())
        );
        assert_eq!(
            extract_youtube_video_id("https://youtu.be/rFZHOHl-L8A"),
            Some("rFZHOHl-L8A".to_string())
        );
        assert_eq!(
            extract_youtube_video_id("https://www.twitch.tv/xqc"),
            None
        );
    }

    #[test]
    fn test_parse_yt_live_chat_response() {
        let payload = json!({
            "continuationContents": {
                "liveChatContinuation": {
                    "actions": [
                        {
                            "addChatItemAction": {
                                "item": {
                                    "liveChatTextMessageRenderer": {
                                        "id": "m1",
                                        "authorName": { "simpleText": "UserOne" },
                                        "message": { "runs": [{ "text": "KEKW epic!" }] }
                                    }
                                }
                            }
                        },
                        {
                            "addChatItemAction": {
                                "item": {
                                    "liveChatPaidMessageRenderer": {
                                        "id": "m2",
                                        "authorName": { "simpleText": "Donor" },
                                        "message": { "runs": [{ "text": "GG" }] }
                                    }
                                }
                            }
                        }
                    ],
                    "continuations": [
                        {
                            "invalidationContinuationData": {
                                "continuation": "NEXT_TOKEN_ABC",
                                "timeoutMs": 1500
                            }
                        }
                    ]
                }
            }
        });

        let (msgs, next) = parse_yt_live_chat_response(&payload);
        assert_eq!(msgs.len(), 2);
        assert_eq!(
            msgs[0],
            (
                "m1".to_string(),
                "UserOne".to_string(),
                "KEKW epic!".to_string(),
                false
            )
        );
        assert_eq!(
            msgs[1],
            ("m2".to_string(), "Donor".to_string(), "GG".to_string(), true)
        );
        assert_eq!(next, Some(("NEXT_TOKEN_ABC".to_string(), 1500)));
    }
}
