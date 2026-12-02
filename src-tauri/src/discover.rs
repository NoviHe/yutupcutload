use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use reqwest::Client;
use serde_json::{json, Value};
use tokio::process::Command;
use tokio::sync::{RwLock, Semaphore};
use url::form_urlencoded;

use crate::models::{
    AppSettings, StreamItem, StreamSearchResponse, TrendItem, TrendSearchResponse,
};
use crate::process::configure_background_command;
use crate::ytdlp::push_common_auth_and_runtime_args;

const CACHE_TTL: Duration = Duration::from_secs(600);
const PER_VIDEO_TIMEOUT: Duration = Duration::from_secs(15);
const TRENDS_TOTAL_TIMEOUT: Duration = Duration::from_secs(45);
const YT_STREAMS_TOTAL_TIMEOUT: Duration = Duration::from_secs(35);
const PLAYLIST_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_PARALLEL_YTDLP: usize = 5;
const TWITCH_GQL_URL: &str = "https://gql.twitch.tv/gql";
const TWITCH_PUBLIC_CLIENT_ID: &str = "kimne78kx3ncx6brgo4mv6wki5h1ko";
const BROWSER_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";

pub struct DiscoverCache {
    http: Client,
    trends_cache: RwLock<HashMap<String, (Instant, TrendSearchResponse)>>,
    streams_cache: RwLock<HashMap<String, (Instant, StreamSearchResponse)>>,
}

impl Default for DiscoverCache {
    fn default() -> Self {
        Self::new()
    }
}

impl DiscoverCache {
    pub fn new() -> Self {
        let http = Client::builder()
            .timeout(Duration::from_secs(12))
            .user_agent(BROWSER_UA)
            .build()
            .unwrap_or_else(|_| Client::new());

        Self {
            http,
            trends_cache: RwLock::new(HashMap::new()),
            streams_cache: RwLock::new(HashMap::new()),
        }
    }
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn encode_query(query: &str) -> String {
    form_urlencoded::byte_serialize(query.as_bytes()).collect()
}

async fn run_ytdlp_json(
    ytdlp_path: &Path,
    args: &[String],
    timeout_dur: Duration,
) -> Result<Value, String> {
    let mut cmd = Command::new(ytdlp_path);
    cmd.args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    configure_background_command(&mut cmd);

    let output = tokio::time::timeout(timeout_dur, cmd.output())
        .await
        .map_err(|_| format!("yt-dlp timeout ({}s)", timeout_dur.as_secs()))?
        .map_err(|e| format!("Gagal menjalankan yt-dlp: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("yt-dlp gagal (exit {:?})", output.status.code())
        } else {
            stderr
        });
    }

    let raw = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str::<Value>(&raw)
        .map_err(|e| format!("Gagal parse output JSON yt-dlp: {e}"))
}

fn build_flat_playlist_args(
    search_url: &str,
    limit: usize,
    settings: &AppSettings,
    use_node_js_runtime: bool,
) -> Vec<String> {
    let mut args = vec![
        "--flat-playlist".to_string(),
        "--dump-single-json".to_string(),
        "--playlist-end".to_string(),
        limit.to_string(),
        "--no-warnings".to_string(),
    ];
    push_common_auth_and_runtime_args(&mut args, settings, use_node_js_runtime);
    args.push(search_url.to_string());
    args
}

fn build_detail_args(
    video_url: &str,
    settings: &AppSettings,
    use_node_js_runtime: bool,
) -> Vec<String> {
    let mut args = vec![
        "--skip-download".to_string(),
        "--dump-single-json".to_string(),
        "--no-playlist".to_string(),
        "--no-warnings".to_string(),
    ];
    push_common_auth_and_runtime_args(&mut args, settings, use_node_js_runtime);
    args.push(video_url.to_string());
    args
}

fn extract_youtube_candidate_urls(playlist_val: &Value, skip_live: bool) -> Vec<String> {
    let mut urls = Vec::new();
    let Some(entries) = playlist_val.get("entries").and_then(|v| v.as_array()) else {
        return urls;
    };

    for entry in entries {
        if skip_live {
            let live_status = entry
                .get("live_status")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if live_status == "is_live" {
                continue;
            }
        }

        let raw_url = entry.get("url").and_then(|v| v.as_str()).unwrap_or("");
        if raw_url.contains("/shorts/") {
            continue;
        }

        if raw_url.starts_with("http://") || raw_url.starts_with("https://") {
            if !urls.iter().any(|u| u == raw_url) {
                urls.push(raw_url.to_string());
            }
        } else if let Some(id) = entry.get("id").and_then(|v| v.as_str()) {
            let trimmed = id.trim();
            if !trimmed.is_empty() {
                let normalized = format!("https://www.youtube.com/watch?v={trimmed}");
                if !urls.iter().any(|u| u == &normalized) {
                    urls.push(normalized);
                }
            }
        }
    }

    urls
}

async fn fetch_yt_details_parallel<T, F>(
    ytdlp_path: &Path,
    candidate_urls: Vec<String>,
    settings: &AppSettings,
    use_node_js_runtime: bool,
    total_budget: Duration,
    mapper: F,
) -> (Vec<T>, usize, bool)
where
    T: Send + 'static,
    F: Fn(&Value) -> Option<T> + Send + Sync + 'static,
{
    let semaphore = Arc::new(Semaphore::new(MAX_PARALLEL_YTDLP));
    let mapper = Arc::new(mapper);
    let ytdlp_path = Arc::new(ytdlp_path.to_path_buf());
    let settings = Arc::new(settings.clone());

    let total_candidates = candidate_urls.len();
    let mut handles = Vec::with_capacity(total_candidates);

    for url in candidate_urls {
        let sem = semaphore.clone();
        let mapper = mapper.clone();
        let ytdlp = ytdlp_path.clone();
        let cfg = settings.clone();

        handles.push(tokio::spawn(async move {
            let Ok(_permit) = sem.acquire_owned().await else {
                return Err("Semaphore closed".to_string());
            };
            let args = build_detail_args(&url, &cfg, use_node_js_runtime);
            let val = run_ytdlp_json(&ytdlp, &args, PER_VIDEO_TIMEOUT).await?;
            Ok(mapper(&val))
        }));
    }

    let collect_fut = async {
        let mut items = Vec::new();
        let mut failed = 0usize;
        for handle in handles {
            match handle.await {
                Ok(Ok(Some(item))) => items.push(item),
                Ok(Ok(None)) => {}
                Ok(Err(_)) | Err(_) => failed += 1,
            }
        }
        (items, failed)
    };

    match tokio::time::timeout(total_budget, collect_fut).await {
        Ok((items, failed)) => (items, failed, false),
        Err(_) => (Vec::new(), total_candidates, true),
    }
}

pub fn parse_trend_item(val: &Value, now_unix: i64, max_age_hours: f64) -> Option<TrendItem> {
    if val.get("is_live").and_then(|v| v.as_bool()).unwrap_or(false) {
        return None;
    }

    let ts = val
        .get("timestamp")
        .and_then(|v| v.as_i64())
        .or_else(|| val.get("release_timestamp").and_then(|v| v.as_i64()))?;

    let age_hours = ((now_unix - ts) as f64 / 3600.0).max(0.25);
    if age_hours > max_age_hours {
        return None;
    }

    let id = val.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let url = val
        .get("webpage_url")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("https://www.youtube.com/watch?v={id}"));

    if url.contains("/shorts/") {
        return None;
    }

    let views = val.get("view_count").and_then(|v| v.as_u64()).unwrap_or(0);
    let views_per_hour = (views as f64) / age_hours;
    let has_heatmap = val
        .get("heatmap")
        .and_then(|v| v.as_array())
        .map(|a| !a.is_empty())
        .unwrap_or(false);

    Some(TrendItem {
        platform: "youtube".to_string(),
        id,
        title: val
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("Untitled Video")
            .to_string(),
        channel: val
            .get("channel")
            .or_else(|| val.get("uploader"))
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown Channel")
            .to_string(),
        url,
        thumbnail: val
            .get("thumbnail")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        views,
        age_hours: (age_hours * 10.0).round() / 10.0,
        views_per_hour: (views_per_hour * 10.0).round() / 10.0,
        duration_sec: val.get("duration").and_then(|v| v.as_f64()).unwrap_or(0.0),
        has_heatmap,
    })
}

fn parse_yt_live_item(val: &Value, now_unix: i64) -> Option<StreamItem> {
    if !val.get("is_live").and_then(|v| v.as_bool()).unwrap_or(false) {
        return None;
    }

    let id = val.get("id").and_then(|v| v.as_str()).unwrap_or("");
    let url = val
        .get("webpage_url")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("https://www.youtube.com/watch?v={id}"));

    let ts = val
        .get("release_timestamp")
        .and_then(|v| v.as_i64())
        .or_else(|| val.get("timestamp").and_then(|v| v.as_i64()));
    let live_for_secs = ts.map(|t| (now_unix - t).max(0) as u64);

    Some(StreamItem {
        platform: "YouTube".to_string(),
        channel: val
            .get("channel")
            .or_else(|| val.get("uploader"))
            .and_then(|v| v.as_str())
            .unwrap_or("Unknown Channel")
            .to_string(),
        title: val
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("Untitled Stream")
            .to_string(),
        url,
        viewers: val
            .get("concurrent_view_count")
            .and_then(|v| v.as_u64())
            .unwrap_or(0),
        live_for_secs,
        preview_url: val
            .get("thumbnail")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
    })
}

pub async fn discover_trends(
    cache: &DiscoverCache,
    ytdlp_path: &Path,
    settings: &AppSettings,
    use_node_js_runtime: bool,
    query: String,
    hours: Option<f64>,
    limit: Option<usize>,
    force_refresh: bool,
) -> Result<TrendSearchResponse, String> {
    let trimmed_query = query.trim().to_string();
    if trimmed_query.is_empty() {
        return Err("Kata kunci pencarian tidak boleh kosong".to_string());
    }

    let clamped_hours = hours.unwrap_or(24.0).clamp(1.0, 168.0);
    let clamped_limit = limit.unwrap_or(20).clamp(1, 30);
    let cache_key = format!(
        "{}|{}|{}",
        trimmed_query.to_lowercase(),
        clamped_hours,
        clamped_limit
    );

    if !force_refresh {
        let guard = cache.trends_cache.read().await;
        if let Some((stored_at, resp)) = guard.get(&cache_key) {
            if stored_at.elapsed() < CACHE_TTL {
                let mut cached_resp = resp.clone();
                cached_resp.cached = true;
                return Ok(cached_resp);
            }
        }
    }

    // Single-encoded sp=CAI%3D (Upload date sort) verified against yt-dlp.exe
    let search_url = format!(
        "https://www.youtube.com/results?search_query={}&sp=CAI%3D",
        encode_query(&trimmed_query)
    );
    let playlist_args =
        build_flat_playlist_args(&search_url, clamped_limit, settings, use_node_js_runtime);
    let playlist_val = run_ytdlp_json(ytdlp_path, &playlist_args, PLAYLIST_TIMEOUT).await?;
    let candidates = extract_youtube_candidate_urls(&playlist_val, true);

    let mut warnings = Vec::new();
    if candidates.is_empty() {
        let resp = TrendSearchResponse {
            query: trimmed_query,
            hours: clamped_hours,
            cached: false,
            items: Vec::new(),
            warnings,
        };
        return Ok(resp);
    }

    let now_unix = now_unix_secs();
    let (mut items, failed_count, timed_out) = fetch_yt_details_parallel(
        ytdlp_path,
        candidates,
        settings,
        use_node_js_runtime,
        TRENDS_TOTAL_TIMEOUT,
        move |val| parse_trend_item(val, now_unix, clamped_hours),
    )
    .await;

    if timed_out {
        warnings.push("Pencarian detail YouTube melewati batas waktu 45 detik.".to_string());
    } else if failed_count > 0 {
        warnings.push(format!(
            "{failed_count} video gagal diambil detailnya (timeout/rate-limit)."
        ));
    }

    items.sort_by(|a, b| {
        b.views_per_hour
            .partial_cmp(&a.views_per_hour)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let resp = TrendSearchResponse {
        query: trimmed_query,
        hours: clamped_hours,
        cached: false,
        items,
        warnings,
    };

    {
        let mut guard = cache.trends_cache.write().await;
        guard.insert(cache_key, (Instant::now(), resp.clone()));
    }

    Ok(resp)
}

pub fn parse_rfc3339_utc_to_unix(ts: &str) -> Option<i64> {
    // Expected format: YYYY-MM-DDTHH:MM:SSZ (or with fractional seconds)
    let clean = ts.trim().trim_end_matches('Z');
    let (date_part, time_part) = clean.split_once('T')?;
    let mut d_it = date_part.split('-');
    let year: i64 = d_it.next()?.parse().ok()?;
    let month: i64 = d_it.next()?.parse().ok()?;
    let day: i64 = d_it.next()?.parse().ok()?;

    let time_no_frac = time_part.split('.').next()?;
    let mut t_it = time_no_frac.split(':');
    let hour: i64 = t_it.next()?.parse().ok()?;
    let min: i64 = t_it.next()?.parse().ok()?;
    let sec: i64 = t_it.next()?.parse().ok()?;

    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }

    // Howard Hinnant civil-from-days inverse algorithm (days since 1970-01-01)
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let m = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * m + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;

    Some(days * 86_400 + hour * 3600 + min * 60 + sec)
}

async fn fetch_youtube_live_streams(
    ytdlp_path: Option<PathBuf>,
    settings: AppSettings,
    use_node_js_runtime: bool,
    query: String,
    limit: usize,
) -> (Vec<StreamItem>, Option<String>) {
    let Some(ytdlp) = ytdlp_path else {
        return (
            Vec::new(),
            Some("YouTube Live dilewati: yt-dlp.exe tidak ditemukan.".to_string()),
        );
    };

    // Single-encoded sp=EgJAAQ%3D%3D (Live filter) verified against yt-dlp.exe
    let search_url = format!(
        "https://www.youtube.com/results?search_query={}&sp=EgJAAQ%3D%3D",
        encode_query(&query)
    );
    let playlist_args =
        build_flat_playlist_args(&search_url, limit.min(12), &settings, use_node_js_runtime);
    let playlist_val = match run_ytdlp_json(&ytdlp, &playlist_args, PLAYLIST_TIMEOUT).await {
        Ok(v) => v,
        Err(e) => return (Vec::new(), Some(format!("YouTube Live gagal: {e}"))),
    };

    let candidates = extract_youtube_candidate_urls(&playlist_val, false);
    if candidates.is_empty() {
        return (Vec::new(), None);
    }

    let now_unix = now_unix_secs();
    let (items, failed_count, timed_out) = fetch_yt_details_parallel(
        &ytdlp,
        candidates,
        &settings,
        use_node_js_runtime,
        YT_STREAMS_TOTAL_TIMEOUT,
        move |val| parse_yt_live_item(val, now_unix),
    )
    .await;

    let warning = if timed_out {
        Some("YouTube Live detail melewati batas waktu 35 detik.".to_string())
    } else if failed_count > 0 {
        Some(format!(
            "YouTube Live: {failed_count} stream gagal diambil detailnya."
        ))
    } else {
        None
    };

    (items, warning)
}

async fn fetch_twitch_streams(
    http: &Client,
    settings: &AppSettings,
    query: &str,
    limit: usize,
) -> (Vec<StreamItem>, Option<String>) {
    if let (Some(cid), Some(tok)) = (
        settings
            .twitch_client_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
        settings
            .twitch_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty()),
    ) {
        if let Ok(items) = fetch_twitch_helix(http, cid, tok, query, limit).await {
            return (items, None);
        }
    }

    match fetch_twitch_web_gql(http, query, limit).await {
        Ok(items) => (items, None),
        Err(e) => (Vec::new(), Some(format!("Twitch gagal: {e}"))),
    }
}

async fn fetch_twitch_helix(
    http: &Client,
    client_id: &str,
    token: &str,
    query: &str,
    limit: usize,
) -> Result<Vec<StreamItem>, String> {
    let clean_token = token.strip_prefix("Bearer ").unwrap_or(token);
    let game_url = format!(
        "https://api.twitch.tv/helix/games?name={}",
        encode_query(query)
    );
    let game_resp: Value = http
        .get(&game_url)
        .header("Client-Id", client_id)
        .bearer_auth(clean_token)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    let game_id = game_resp
        .get("data")
        .and_then(|d| d.as_array())
        .and_then(|arr| arr.first())
        .and_then(|g| g.get("id"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| "Kategori tidak ditemukan di Twitch Helix".to_string())?;

    let streams_url = format!(
        "https://api.twitch.tv/helix/streams?game_id={}&first={}",
        encode_query(game_id),
        limit.min(20)
    );
    let streams_resp: Value = http
        .get(&streams_url)
        .header("Client-Id", client_id)
        .bearer_auth(clean_token)
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?
        .json()
        .await
        .map_err(|e| e.to_string())?;

    let now_unix = now_unix_secs();
    let mut items = Vec::new();
    if let Some(arr) = streams_resp.get("data").and_then(|v| v.as_array()) {
        for s in arr {
            let login = s
                .get("user_login")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if login.is_empty() {
                continue;
            }
            let channel = s
                .get("user_name")
                .and_then(|v| v.as_str())
                .unwrap_or(&login)
                .to_string();
            let title = s
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let viewers = s.get("viewer_count").and_then(|v| v.as_u64()).unwrap_or(0);
            let live_for_secs = s
                .get("started_at")
                .and_then(|v| v.as_str())
                .and_then(parse_rfc3339_utc_to_unix)
                .map(|t| (now_unix - t).max(0) as u64);
            let preview_url = s
                .get("thumbnail_url")
                .and_then(|v| v.as_str())
                .map(|u| u.replace("{width}", "640").replace("{height}", "360"));

            items.push(StreamItem {
                platform: "Twitch".to_string(),
                channel,
                title,
                url: format!("https://www.twitch.tv/{login}"),
                viewers,
                live_for_secs,
                preview_url,
            });
        }
    }
    Ok(items)
}

async fn post_twitch_gql(http: &Client, query: &str, variables: Value) -> Result<Value, String> {
    let resp = http
        .post(TWITCH_GQL_URL)
        .header("Client-Id", TWITCH_PUBLIC_CLIENT_ID)
        .json(&json!({
            "query": query,
            "variables": variables
        }))
        .send()
        .await
        .map_err(|e| format!("Request Twitch GQL gagal: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!("Twitch GQL status {}", resp.status()));
    }

    resp.json::<Value>()
        .await
        .map_err(|e| format!("Gagal parse JSON Twitch GQL: {e}"))
}

async fn fetch_twitch_web_gql(
    http: &Client,
    query: &str,
    limit: usize,
) -> Result<Vec<StreamItem>, String> {
    let search_gql = r#"
        query($q: String!) {
          searchCategories(userQuery: $q, first: 5) {
            edges { node { ... on Game { name displayName } } }
          }
        }
    "#;

    let cat_json = post_twitch_gql(http, search_gql, json!({ "q": query })).await?;
    let mut candidate_names: Vec<String> = cat_json
        .pointer("/data/searchCategories/edges")
        .and_then(|v| v.as_array())
        .map(|edges| {
            edges
                .iter()
                .filter_map(|e| e.pointer("/node/name").and_then(|n| n.as_str()))
                .map(|s| s.to_string())
                .collect()
        })
        .unwrap_or_default();

    let lower = query.to_lowercase();
    if candidate_names.is_empty() && (lower.contains("gta 6") || lower.contains("gta vi")) {
        candidate_names.push("Grand Theft Auto VI".to_string());
        candidate_names.push("GTA VI".to_string());
    }
    if candidate_names.is_empty() {
        candidate_names.push(query.to_string());
    }

    let streams_gql = r#"
        query($name: String!, $n: Int!) {
          game(name: $name) {
            displayName
            streams(first: $n) {
              edges {
                node {
                  title
                  viewersCount
                  createdAt
                  previewImageURL(width: 640, height: 360)
                  broadcaster { login displayName }
                }
              }
            }
          }
        }
    "#;

    let now_unix = now_unix_secs();
    for cat_name in candidate_names.into_iter().take(3) {
        let res = post_twitch_gql(
            http,
            streams_gql,
            json!({ "name": cat_name, "n": limit.min(20) }),
        )
        .await?;

        let Some(edges) = res
            .pointer("/data/game/streams/edges")
            .and_then(|v| v.as_array())
        else {
            continue;
        };

        let mut items = Vec::new();
        for edge in edges {
            let Some(node) = edge.get("node") else {
                continue;
            };
            let login = node
                .pointer("/broadcaster/login")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if login.is_empty() {
                continue;
            }
            let channel = node
                .pointer("/broadcaster/displayName")
                .and_then(|v| v.as_str())
                .unwrap_or(&login)
                .to_string();
            let title = node
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let viewers = node
                .get("viewersCount")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let live_for_secs = node
                .get("createdAt")
                .and_then(|v| v.as_str())
                .and_then(parse_rfc3339_utc_to_unix)
                .map(|t| (now_unix - t).max(0) as u64);
            let preview_url = node
                .get("previewImageURL")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());

            items.push(StreamItem {
                platform: "Twitch".to_string(),
                channel,
                title,
                url: format!("https://www.twitch.tv/{login}"),
                viewers,
                live_for_secs,
                preview_url,
            });
        }

        if !items.is_empty() {
            return Ok(items);
        }
    }

    Ok(Vec::new())
}

async fn fetch_kick_streams(
    http: &Client,
    query: &str,
    limit: usize,
) -> (Vec<StreamItem>, Option<String>) {
    let url = format!(
        "https://kick.com/api/v2/channels?query={}",
        encode_query(query)
    );
    let resp = match http.get(&url).send().await {
        Ok(r) => r,
        Err(e) => return (Vec::new(), Some(format!("Kick dilewati: {e}"))),
    };

    if !resp.status().is_success() {
        return (
            Vec::new(),
            Some(format!(
                "Kick dilewati (HTTP {} - kemungkinan proteksi Cloudflare).",
                resp.status().as_u16()
            )),
        );
    }

    let val: Value = match resp.json().await {
        Ok(v) => v,
        Err(e) => {
            return (
                Vec::new(),
                Some(format!("Kick gagal parse JSON (Cloudflare/HTML): {e}")),
            )
        }
    };

    let arr = val
        .as_array()
        .or_else(|| val.get("data").and_then(|v| v.as_array()));
    let Some(list) = arr else {
        return (Vec::new(), None);
    };

    let mut items = Vec::new();
    for entry in list {
        let Some(ls) = entry.get("livestream").filter(|v| !v.is_null()) else {
            continue;
        };
        let slug = entry
            .get("slug")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if slug.is_empty() {
            continue;
        }
        let title = ls
            .get("session_title")
            .and_then(|v| v.as_str())
            .unwrap_or("Kick Livestream")
            .to_string();
        let viewers = ls
            .get("viewer_count")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        let preview_url = ls
            .pointer("/thumbnail/url")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());

        items.push(StreamItem {
            platform: "Kick".to_string(),
            channel: slug.clone(),
            title,
            url: format!("https://kick.com/{slug}"),
            viewers,
            live_for_secs: None,
            preview_url,
        });
        if items.len() >= limit {
            break;
        }
    }

    (items, None)
}

pub async fn discover_streams(
    cache: &DiscoverCache,
    ytdlp_path: Option<PathBuf>,
    settings: &AppSettings,
    use_node_js_runtime: bool,
    query: String,
    limit: Option<usize>,
    include_kick: bool,
    force_refresh: bool,
) -> Result<StreamSearchResponse, String> {
    let trimmed_query = query.trim().to_string();
    if trimmed_query.is_empty() {
        return Err("Kata kunci pencarian tidak boleh kosong".to_string());
    }

    let clamped_limit = limit.unwrap_or(15).clamp(1, 20);
    let cache_key = format!(
        "{}|{}|{}",
        trimmed_query.to_lowercase(),
        clamped_limit,
        include_kick
    );

    if !force_refresh {
        let guard = cache.streams_cache.read().await;
        if let Some((stored_at, resp)) = guard.get(&cache_key) {
            if stored_at.elapsed() < CACHE_TTL {
                let mut cached_resp = resp.clone();
                cached_resp.cached = true;
                return Ok(cached_resp);
            }
        }
    }

    let yt_fut = fetch_youtube_live_streams(
        ytdlp_path,
        settings.clone(),
        use_node_js_runtime,
        trimmed_query.clone(),
        clamped_limit,
    );
    let twitch_fut = fetch_twitch_streams(&cache.http, settings, &trimmed_query, clamped_limit);
    let kick_fut = async {
        if include_kick {
            fetch_kick_streams(&cache.http, &trimmed_query, clamped_limit).await
        } else {
            (Vec::new(), None)
        }
    };

    let ((yt_items, yt_warn), (tw_items, tw_warn), (kick_items, kick_warn)) =
        tokio::join!(yt_fut, twitch_fut, kick_fut);

    let mut warnings = Vec::new();
    if let Some(w) = yt_warn {
        warnings.push(w);
    }
    if let Some(w) = tw_warn {
        warnings.push(w);
    }
    if let Some(w) = kick_warn {
        warnings.push(w);
    }

    let mut items = Vec::with_capacity(yt_items.len() + tw_items.len() + kick_items.len());
    items.extend(yt_items);
    items.extend(tw_items);
    items.extend(kick_items);
    items.sort_by(|a, b| b.viewers.cmp(&a.viewers));

    let resp = StreamSearchResponse {
        query: trimmed_query,
        cached: false,
        items,
        warnings,
    };

    {
        let mut guard = cache.streams_cache.write().await;
        guard.insert(cache_key, (Instant::now(), resp.clone()));
    }

    Ok(resp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_trend_item_valid_and_heatmap() {
        let now = 1_700_000_000;
        let val = json!({
            "id": "abc123",
            "title": "GTA 6 Breakdown",
            "channel": "CreatorA",
            "webpage_url": "https://www.youtube.com/watch?v=abc123",
            "view_count": 36000,
            "timestamp": now - 7200,
            "duration": 600.0,
            "is_live": false,
            "heatmap": [{"start_time": 0.0, "end_time": 10.0, "value": 0.9}]
        });

        let item = parse_trend_item(&val, now, 24.0).expect("should parse valid trend");
        assert_eq!(item.age_hours, 2.0);
        assert_eq!(item.views_per_hour, 18000.0);
        assert!(item.has_heatmap);
        assert_eq!(item.platform, "youtube");
    }

    #[test]
    fn test_parse_trend_item_filters_live_old_and_shorts() {
        let now = 1_700_000_000;

        let live = json!({
            "id": "live1",
            "is_live": true,
            "timestamp": now - 600,
            "view_count": 5000
        });
        assert!(parse_trend_item(&live, now, 24.0).is_none());

        let old = json!({
            "id": "old1",
            "is_live": false,
            "timestamp": now - (30 * 3600),
            "view_count": 50000
        });
        assert!(parse_trend_item(&old, now, 24.0).is_none());

        let shorts = json!({
            "id": "sh1",
            "webpage_url": "https://www.youtube.com/shorts/sh1",
            "is_live": false,
            "timestamp": now - 3600,
            "view_count": 50000
        });
        assert!(parse_trend_item(&shorts, now, 24.0).is_none());
    }

    #[test]
    fn test_parse_rfc3339_utc_to_unix() {
        assert_eq!(parse_rfc3339_utc_to_unix("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(
            parse_rfc3339_utc_to_unix("2024-03-01T12:30:45Z"),
            Some(1709296245)
        );
        assert_eq!(
            parse_rfc3339_utc_to_unix("2024-03-01T12:30:45.123Z"),
            Some(1709296245)
        );
        assert!(parse_rfc3339_utc_to_unix("invalid").is_none());
    }
}
