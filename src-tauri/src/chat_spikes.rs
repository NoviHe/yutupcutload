use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::Duration;

use regex::Regex;
use serde_json::Value;
use tokio::process::Command;

use crate::models::{AppSettings, ChatSpikeAnalysisResult, ChatSpikeMoment};
use crate::process::configure_background_command;
use crate::ytdlp::push_common_auth_and_runtime_args;

const MAX_VOD_SECS: usize = 86_400; // 24 hours cap against malformed offsets
const CHAT_DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(180);

const HYPE_KEYWORDS: &[&str] = &[
    "kekw",
    "lmao",
    "clip",
    "omg",
    "no way",
    "wkwk",
    "gila",
    "ngakak",
];

const HYPE_EMOJIS: &[&str] = &["🔥", "💀", "😂"];

fn w_spam_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\bw{2,}\b").expect("valid w-spam regex"))
}

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn is_hype_message(text: &str) -> bool {
    if text.trim().is_empty() {
        return false;
    }
    if HYPE_EMOJIS.iter().any(|emoji| text.contains(emoji)) {
        return true;
    }
    let lower = text.to_lowercase();
    if HYPE_KEYWORDS.iter().any(|kw| lower.contains(kw)) {
        return true;
    }
    w_spam_regex().is_match(&lower)
}

fn truncate_sample(text: &str, max_chars: usize) -> String {
    let trimmed = text.trim();
    if trimmed.chars().count() <= max_chars {
        trimmed.to_string()
    } else {
        let mut s: String = trimmed.chars().take(max_chars.saturating_sub(1)).collect();
        s.push('…');
        s
    }
}

pub(crate) fn extract_runs_text(message_obj: &Value) -> String {
    if let Some(simple) = message_obj.get("simpleText").and_then(|v| v.as_str()) {
        return simple.trim().to_string();
    }
    let Some(runs) = message_obj.get("runs").and_then(|v| v.as_array()) else {
        return String::new();
    };
    let mut out = String::new();
    for run in runs {
        if let Some(txt) = run.get("text").and_then(|v| v.as_str()) {
            out.push_str(txt);
        } else if let Some(emoji) = run.get("emoji") {
            let shortcut = emoji
                .get("shortcuts")
                .and_then(|s| s.as_array())
                .and_then(|a| a.first())
                .and_then(|v| v.as_str());
            let emoji_id = emoji.get("emojiId").and_then(|v| v.as_str());
            if let Some(s) = shortcut.or(emoji_id) {
                if !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
                out.push_str(s);
            }
        }
    }
    out.trim().to_string()
}

pub struct ParsedChat {
    pub weighted_per_sec: Vec<f64>,
    pub msg_count_per_sec: Vec<u32>,
    pub hype_count_per_sec: Vec<u32>,
    pub samples_by_10s: HashMap<usize, Vec<String>>,
    pub total_messages: usize,
    pub hype_messages: usize,
    pub max_sec: usize,
}

impl ParsedChat {
    fn ensure_len(&mut self, sec: usize) {
        if sec >= self.weighted_per_sec.len() {
            let new_len = sec + 1;
            self.weighted_per_sec.resize(new_len, 0.0);
            self.msg_count_per_sec.resize(new_len, 0);
            self.hype_count_per_sec.resize(new_len, 0);
        }
    }
}

pub fn parse_live_chat_reader<R: BufRead>(reader: R) -> ParsedChat {
    let mut parsed = ParsedChat {
        weighted_per_sec: Vec::new(),
        msg_count_per_sec: Vec::new(),
        hype_count_per_sec: Vec::new(),
        samples_by_10s: HashMap::new(),
        total_messages: 0,
        hype_messages: 0,
        max_sec: 0,
    };

    for line_res in reader.lines() {
        let Ok(line) = line_res else { continue };
        let trimmed_line = line.trim();
        if trimmed_line.is_empty() {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed_line) else {
            continue;
        };

        let Some(replay_action) = val.get("replayChatItemAction") else {
            continue;
        };

        let offset_msec = match replay_action.get("videoOffsetTimeMsec") {
            Some(Value::String(s)) => s.trim().parse::<i64>().ok(),
            Some(Value::Number(n)) => n.as_i64(),
            _ => None,
        };
        let Some(msec) = offset_msec else { continue };
        if msec < 0 {
            continue;
        }

        let sec = (msec / 1000) as usize;
        if sec >= MAX_VOD_SECS {
            continue;
        }

        let Some(actions) = replay_action.get("actions").and_then(|v| v.as_array()) else {
            continue;
        };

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

            let text = renderer
                .get("message")
                .map(extract_runs_text)
                .unwrap_or_default();

            let hype = is_paid || is_hype_message(&text);
            let weight = if hype { 2.0 } else { 1.0 };

            parsed.ensure_len(sec);
            parsed.weighted_per_sec[sec] += weight;
            parsed.msg_count_per_sec[sec] = parsed.msg_count_per_sec[sec].saturating_add(1);
            if hype {
                parsed.hype_count_per_sec[sec] = parsed.hype_count_per_sec[sec].saturating_add(1);
                parsed.hype_messages += 1;
            }
            parsed.total_messages += 1;
            if sec > parsed.max_sec {
                parsed.max_sec = sec;
            }

            if !text.is_empty() {
                let bucket = sec / 10;
                let entry = parsed.samples_by_10s.entry(bucket).or_default();
                if entry.len() < 3 {
                    let short = truncate_sample(&text, 90);
                    if !entry.iter().any(|existing| existing == &short) {
                        entry.push(short);
                    }
                }
            }
        }
    }

    parsed
}

pub fn moving_average(data: &[f64], window: usize) -> Vec<f64> {
    if data.is_empty() || window <= 1 {
        return data.to_vec();
    }
    let n = data.len();
    let half_left = window / 2;
    let half_right = window - 1 - half_left;

    let mut prefix = Vec::with_capacity(n + 1);
    prefix.push(0.0);
    for &v in data {
        prefix.push(prefix[prefix.len() - 1] + v);
    }

    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let start = i.saturating_sub(half_left);
        let end = (i + half_right + 1).min(n);
        let sum = prefix[end] - prefix[start];
        out.push(sum / (end - start) as f64);
    }
    out
}

pub fn score_and_extract_moments(
    parsed: &ParsedChat,
    video_duration_secs: Option<f64>,
    pre_pad_secs: f64,
    post_pad_secs: f64,
    min_z_score: f64,
    max_moments: usize,
) -> ChatSpikeAnalysisResult {
    let effective_duration = video_duration_secs
        .filter(|d| d.is_finite() && *d > 0.0)
        .unwrap_or_else(|| (parsed.max_sec + 1) as f64);

    if parsed.total_messages == 0 || parsed.weighted_per_sec.is_empty() {
        return ChatSpikeAnalysisResult {
            total_messages: 0,
            hype_messages: 0,
            duration_secs: effective_duration,
            moments: Vec::new(),
        };
    }

    let smooth_10 = moving_average(&parsed.weighted_per_sec, 10);
    let n = smooth_10.len() as f64;
    let mean = smooth_10.iter().sum::<f64>() / n;
    let variance = smooth_10
        .iter()
        .map(|&v| {
            let diff = v - mean;
            diff * diff
        })
        .sum::<f64>()
        / n;
    let std_dev = variance.sqrt();

    let z_pos: Vec<f64> = smooth_10
        .iter()
        .map(|&v| {
            if std_dev > 1e-9 {
                ((v - mean) / std_dev).max(0.0)
            } else {
                0.0
            }
        })
        .collect();

    let smoothed_z = moving_average(&z_pos, 3);

    let mut candidates: Vec<(usize, f64)> = Vec::new();
    for i in 0..smoothed_z.len() {
        let cur = smoothed_z[i];
        if cur < min_z_score {
            continue;
        }
        let prev = if i > 0 { smoothed_z[i - 1] } else { -1.0 };
        let next = if i + 1 < smoothed_z.len() {
            smoothed_z[i + 1]
        } else {
            -1.0
        };
        if cur >= prev && cur >= next {
            candidates.push((i, cur));
        }
    }

    candidates.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

    let min_gap = (pre_pad_secs + post_pad_secs).max(30.0);
    let mut selected_peaks: Vec<(usize, f64)> = Vec::new();
    for (sec, score) in candidates {
        let too_close = selected_peaks
            .iter()
            .any(|&(picked, _)| ((picked as f64) - (sec as f64)).abs() < min_gap);
        if too_close {
            continue;
        }
        selected_peaks.push((sec, score));
        if selected_peaks.len() >= max_moments {
            break;
        }
    }

    let mut moments = Vec::with_capacity(selected_peaks.len());
    for (peak_sec, score) in selected_peaks {
        let peak_f = peak_sec as f64;
        let start_secs = ((peak_f - pre_pad_secs).max(0.0) * 10.0).round() / 10.0;
        let end_secs = ((peak_f + post_pad_secs).min(effective_duration) * 10.0).round() / 10.0;
        if end_secs <= start_secs + 1.0 {
            continue;
        }

        let start_idx = (start_secs.floor() as usize).min(parsed.msg_count_per_sec.len() - 1);
        let end_idx = (end_secs.ceil() as usize).min(parsed.msg_count_per_sec.len() - 1);
        let mut message_count = 0usize;
        let mut hype_count = 0usize;
        for idx in start_idx..=end_idx {
            message_count += parsed.msg_count_per_sec[idx] as usize;
            hype_count += parsed.hype_count_per_sec[idx] as usize;
        }

        let center_bucket = peak_sec / 10;
        let mut sample_messages = Vec::new();
        for offset in [0isize, -1, 1] {
            if let Some(b) = center_bucket.checked_add_signed(offset) {
                if let Some(samples) = parsed.samples_by_10s.get(&b) {
                    for s in samples {
                        if sample_messages.len() >= 3 {
                            break;
                        }
                        if !sample_messages.contains(s) {
                            sample_messages.push(s.clone());
                        }
                    }
                }
            }
            if sample_messages.len() >= 3 {
                break;
            }
        }

        moments.push(ChatSpikeMoment {
            start_secs,
            end_secs,
            peak_secs: peak_f,
            score: (score * 100.0).round() / 100.0,
            message_count,
            hype_count,
            sample_messages,
        });
    }

    ChatSpikeAnalysisResult {
        total_messages: parsed.total_messages,
        hype_messages: parsed.hype_messages,
        duration_secs: effective_duration,
        moments,
    }
}

fn find_live_chat_json(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if name.ends_with(".live_chat.json") && path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

pub async fn analyze_vod_chat_spikes(
    ytdlp_path: &Path,
    settings: &AppSettings,
    use_node_js_runtime: bool,
    url: &str,
    duration_secs: Option<f64>,
    pre_pad_secs: Option<f64>,
    post_pad_secs: Option<f64>,
    min_z_score: Option<f64>,
    max_moments: Option<usize>,
) -> Result<ChatSpikeAnalysisResult, String> {
    let trimmed_url = url.trim();
    if trimmed_url.is_empty() {
        return Err("URL video tidak boleh kosong".to_string());
    }

    let pre_pad = pre_pad_secs.unwrap_or(15.0).clamp(2.0, 120.0);
    let post_pad = post_pad_secs.unwrap_or(20.0).clamp(2.0, 120.0);
    let min_z = min_z_score.unwrap_or(1.5).clamp(0.5, 6.0);
    let limit = max_moments.unwrap_or(15).clamp(1, 50);

    let temp_dir = std::env::temp_dir().join(format!("ycl_live_chat_{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&temp_dir)
        .map_err(|e| format!("Gagal membuat folder sementara live chat: {e}"))?;
    let _guard = TempDirGuard(temp_dir.clone());

    let out_prefix = temp_dir.join("chat");
    let mut args = vec![
        "--skip-download".to_string(),
        "--write-subs".to_string(),
        "--sub-langs".to_string(),
        "live_chat".to_string(),
        "--no-playlist".to_string(),
        "--no-warnings".to_string(),
        "-o".to_string(),
        out_prefix.to_string_lossy().to_string(),
    ];
    push_common_auth_and_runtime_args(&mut args, settings, use_node_js_runtime);
    args.push(trimmed_url.to_string());

    let mut cmd = Command::new(ytdlp_path);
    cmd.args(&args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    configure_background_command(&mut cmd);

    let output = tokio::time::timeout(CHAT_DOWNLOAD_TIMEOUT, cmd.output())
        .await
        .map_err(|_| "Download live chat timeout (180 detik).".to_string())?
        .map_err(|e| format!("Gagal menjalankan yt-dlp untuk live chat: {e}"))?;

    let Some(chat_file) = find_live_chat_json(&temp_dir) else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        if !output.status.success() && !stderr.is_empty() {
            return Err(format!(
                "Live chat replay tidak tersedia atau gagal diunduh: {stderr}"
            ));
        }
        return Err(
            "Live chat replay tidak tersedia untuk video ini (biasanya hanya ada pada VOD bekas livestream YouTube)."
                .to_string(),
        );
    };

    let parsed = tokio::task::spawn_blocking(move || -> Result<ParsedChat, String> {
        let file = File::open(&chat_file)
            .map_err(|e| format!("Gagal membuka file live_chat.json: {e}"))?;
        let reader = BufReader::new(file);
        Ok(parse_live_chat_reader(reader))
    })
    .await
    .map_err(|e| format!("Task parse live chat gagal: {e}"))??;

    Ok(score_and_extract_moments(
        &parsed,
        duration_secs,
        pre_pad,
        post_pad,
        min_z,
        limit,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn test_is_hype_message() {
        assert!(is_hype_message("KEKW that was insane"));
        assert!(is_hype_message("wkwkwk ngakak banget"));
        assert!(is_hype_message("NO WAY CLIP IT"));
        assert!(is_hype_message("lets go 🔥"));
        assert!(is_hype_message("wwwwww"));
        assert!(!is_hype_message("hello everyone how are you"));
        assert!(!is_hype_message("nice stream"));
    }

    #[test]
    fn test_moving_average_and_empty_input() {
        let empty = parse_live_chat_reader(Cursor::new(""));
        let res = score_and_extract_moments(&empty, Some(300.0), 15.0, 20.0, 1.5, 10);
        assert_eq!(res.total_messages, 0);
        assert!(res.moments.is_empty());

        let avg = moving_average(&[0.0, 3.0, 6.0, 3.0, 0.0], 3);
        assert_eq!(avg.len(), 5);
        assert!((avg[2] - 4.0).abs() < 1e-9);
    }

    #[test]
    fn test_parse_live_chat_jsonl_and_spike_detection() {
        let mut lines = Vec::new();
        // Pre-stream negative offset should be ignored
        lines.push(
            r#"{"replayChatItemAction":{"videoOffsetTimeMsec":"-5000","actions":[{"addChatItemAction":{"item":{"liveChatTextMessageRenderer":{"message":{"runs":[{"text":"early KEKW"}]}}}}}]}}"#
                .to_string(),
        );

        // Steady background chatter: 1 normal message every 4 seconds from t=0..240s
        for sec in (0..=240).step_by(4) {
            let ms = sec * 1000;
            lines.push(format!(
                r#"{{"replayChatItemAction":{{"videoOffsetTimeMsec":"{ms}","actions":[{{"addChatItemAction":{{"item":{{"liveChatTextMessageRenderer":{{"message":{{"runs":[{{"text":"chill stream"}}]}} }}}}}}}}]}}}}"#
            ));
        }

        // Hype burst around t=118..122s (35 hype messages)
        for offset in 0..35 {
            let ms = (118 * 1000) + (offset * 120);
            lines.push(format!(
                r#"{{"replayChatItemAction":{{"videoOffsetTimeMsec":"{ms}","actions":[{{"addChatItemAction":{{"item":{{"liveChatTextMessageRenderer":{{"message":{{"runs":[{{"text":"KEKW OMG NO WAY #{offset}"}}]}}}}}}}}}}]}}}}"#
            ));
        }

        let payload = lines.join("\n");
        let parsed = parse_live_chat_reader(Cursor::new(payload));
        assert_eq!(parsed.total_messages, 61 + 35);
        assert_eq!(parsed.hype_messages, 35);

        let res = score_and_extract_moments(&parsed, Some(250.0), 15.0, 20.0, 1.5, 5);
        assert!(!res.moments.is_empty(), "should detect the t=120s spike");
        let top = &res.moments[0];
        assert!(
            (top.peak_secs - 120.0).abs() <= 6.0,
            "expected peak near 120s, got {}",
            top.peak_secs
        );
        assert!(top.start_secs < top.peak_secs && top.end_secs > top.peak_secs);
        assert!(top.hype_count >= 30);
        assert!(!top.sample_messages.is_empty());
    }
}
