use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use url::Url;

const MAX_SESSIONS: usize = 4;
const SESSION_IDLE_SECS: u64 = 600;
const TARGET_COPY_SEG_SECS: f64 = 4.0;
const TARGET_TRANSCODE_SEG_SECS: f64 = 6.0;
const MAX_CUES_FETCH_BYTES: u64 = 4 * 1024 * 1024; // 4 MB safety cap for Matroska Cues

#[derive(Debug, Clone)]
struct MediaTools {
    ffmpeg: PathBuf,
    ffprobe: PathBuf,
}

fn find_executable(name: &str) -> Option<PathBuf> {
    // 1. Check alongside the current executable / macOS app bundle Resources
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let direct = dir.join(name);
            if direct.is_file() {
                return Some(direct);
            }
            if let Some(contents) = dir.parent() {
                let res = contents.join("Resources").join(name);
                if res.is_file() {
                    return Some(res);
                }
            }
        }
    }

    // 2. Check standard macOS Homebrew / system paths (GUI apps launched from Finder often have minimal PATH)
    for prefix in [
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/opt/local/bin",
        "/usr/bin",
    ] {
        let p = Path::new(prefix).join(name);
        if p.is_file() {
            return Some(p);
        }
    }

    // 3. Fall back to PATH
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let p = dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn discover_media_tools() -> Option<MediaTools> {
    let ffmpeg = find_executable("ffmpeg")?;
    let ffprobe = find_executable("ffprobe")?;
    Some(MediaTools { ffmpeg, ffprobe })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(dead_code)]
enum VideoMode {
    CopyH264,
    CopyHevc,
    TranscodeVideoToolbox,
    TranscodeLibx264,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AudioMode {
    None,
    CopyAac,
    TranscodeAac,
}

#[derive(Debug, Clone)]
struct SegmentSpec {
    index: usize,
    start_secs: f64,
    duration_secs: f64,
}

#[derive(Debug, Clone)]
enum PlaylistMode {
    /// Full VOD playlist with known duration & exact segment boundaries (Cues-backed or transcode-backed)
    Vod {
        segments: Vec<SegmentSpec>,
        target_duration: u64,
    },
    /// Live-growing EVENT playlist directly mirroring ffmpeg's live.m3u8 (fallback when copying without Cues)
    Event,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct MediaTrackInfo {
    pub index: usize,
    pub codec: String,
    pub language: String,
    pub title: String,
    pub channels: u32,
    pub is_default: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct MediaTracksResponse {
    audio_tracks: Vec<MediaTrackInfo>,
    active_audio_index: Option<usize>,
    subtitle_tracks: Vec<MediaTrackInfo>,
}

#[derive(Debug, Clone)]
struct ProbePlan {
    resolved_url: String,
    video_stream_index: usize,
    audio_stream_index: Option<usize>,
    video_mode: VideoMode,
    audio_mode: AudioMode,
    playlist_mode: PlaylistMode,
    audio_tracks: Vec<MediaTrackInfo>,
    subtitle_tracks: Vec<MediaTrackInfo>,
}

struct ActiveWorker {
    generation: u64,
    dir: PathBuf,
    start_seg_idx: usize,
    child: Child,
}

impl ActiveWorker {
    fn kill_and_wait(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for ActiveWorker {
    fn drop(&mut self) {
        self.kill_and_wait();
    }
}

struct RemuxSession {
    id: String,
    tab_id: String,
    original_url: String,
    referer: Option<String>,
    cookie_header: Option<String>,
    user_agent: String,
    base_dir: PathBuf,
    cached_segs_dir: PathBuf,
    probe_lock: tokio::sync::Mutex<()>,
    plan: Mutex<Option<ProbePlan>>,
    worker_lock: tokio::sync::Mutex<()>,
    worker: Mutex<Option<ActiveWorker>>,
    sub_lock: tokio::sync::Mutex<()>,
    next_gen: Mutex<u64>,
    last_access: Mutex<Instant>,
}

impl RemuxSession {
    fn cache_dir_for_audio(&self, audio_idx: Option<usize>) -> PathBuf {
        let key = match audio_idx {
            Some(i) => format!("a_{i}"),
            None => "a_none".to_string(),
        };
        let dir = self.cached_segs_dir.join(key);
        let _ = std::fs::create_dir_all(&dir);
        dir
    }
    fn touch(&self) {
        *self.last_access.lock().unwrap() = Instant::now();
    }

    fn is_idle(&self) -> bool {
        self.last_access.lock().unwrap().elapsed() > Duration::from_secs(SESSION_IDLE_SECS)
    }

    fn shutdown(&self) {
        if let Some(mut w) = self.worker.lock().unwrap().take() {
            w.kill_and_wait();
        }
        let _ = std::fs::remove_dir_all(&self.base_dir);
    }

    fn build_ffmpeg_headers_for(&self, target_url: &str) -> String {
        let mut hdrs = String::new();
        if !self.user_agent.trim().is_empty() {
            hdrs.push_str("User-Agent: ");
            hdrs.push_str(self.user_agent.trim());
            hdrs.push_str("\r\n");
        }
        if let Some(ref r) = self.referer {
            if !r.trim().is_empty() {
                hdrs.push_str("Referer: ");
                hdrs.push_str(r.trim());
                hdrs.push_str("\r\n");
            }
        }
        let same_host = match (Url::parse(&self.original_url), Url::parse(target_url)) {
            (Ok(orig), Ok(dest)) => orig
                .host_str()
                .zip(dest.host_str())
                .map(|(a, b)| a.eq_ignore_ascii_case(b))
                .unwrap_or(false),
            _ => false,
        };
        if same_host {
            if let Some(ref c) = self.cookie_header {
                if !c.trim().is_empty() {
                    hdrs.push_str("Cookie: ");
                    hdrs.push_str(c.trim());
                    hdrs.push_str("\r\n");
                }
            }
        }
        hdrs
    }
}

impl Drop for RemuxSession {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub struct MediaRemuxServer {
    client: reqwest::Client,
    tools: Option<MediaTools>,
    secret: String,
    root_dir: PathBuf,
    port: Mutex<Option<u16>>,
    start_lock: tokio::sync::Mutex<()>,
    sessions: Mutex<HashMap<String, Arc<RemuxSession>>>,
}

impl MediaRemuxServer {
    pub fn new(client: reqwest::Client) -> Arc<Self> {
        let secret = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let root_dir = std::env::temp_dir().join(format!(
            "navigator-media-remux-{}",
            std::process::id()
        ));
        Arc::new(Self {
            client,
            tools: discover_media_tools(),
            secret,
            root_dir,
            port: Mutex::new(None),
            start_lock: tokio::sync::Mutex::new(()),
            sessions: Mutex::new(HashMap::new()),
        })
    }

    pub fn is_available(&self) -> bool {
        self.tools.is_some()
    }

    pub async fn ensure_started(self: &Arc<Self>) -> Result<u16, String> {
        if let Some(p) = *self.port.lock().unwrap() {
            return Ok(p);
        }
        let _guard = self.start_lock.lock().await;
        if let Some(p) = *self.port.lock().unwrap() {
            return Ok(p);
        }
        if self.tools.is_none() {
            return Err("ffmpeg/ffprobe not found on this Mac.".to_string());
        }
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|e| format!("Failed to bind local media remux server: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("Failed to inspect media remux port: {e}"))?
            .port();
        *self.port.lock().unwrap() = Some(port);

        let _ = std::fs::create_dir_all(&self.root_dir);

        let server_arc = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                match listener.accept().await {
                    Ok((stream, _)) => {
                        let srv = Arc::clone(&server_arc);
                        tokio::spawn(async move {
                            let _ = handle_http_connection(srv, stream).await;
                        });
                    }
                    Err(_) => {
                        tokio::time::sleep(Duration::from_millis(25)).await;
                    }
                }
            }
        });

        // Periodic idle session sweeper
        let sweeper_arc = Arc::clone(self);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(60));
            loop {
                interval.tick().await;
                sweeper_arc.evict_idle_sessions();
            }
        });

        Ok(port)
    }

    fn evict_idle_sessions(&self) {
        let to_drop: Vec<Arc<RemuxSession>> = {
            let mut map = self.sessions.lock().unwrap();
            let idle_ids: Vec<String> = map
                .iter()
                .filter(|(_, s)| s.is_idle())
                .map(|(id, _)| id.clone())
                .collect();
            idle_ids
                .into_iter()
                .filter_map(|id| map.remove(&id))
                .collect()
        };
        for s in to_drop {
            s.shutdown();
        }
    }

    pub async fn create_session(
        self: &Arc<Self>,
        tab_id: String,
        raw_url: String,
        referer: Option<String>,
        cookie_header: Option<String>,
        user_agent: String,
    ) -> Result<String, String> {
        let trimmed = raw_url.trim().to_string();
        let parsed = Url::parse(&trimmed).map_err(|_| "Invalid media URL.".to_string())?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err("Only http/https media URLs are supported.".to_string());
        }
        // Never proxy our own loopback media server (prevents recursion)
        if let Some(host) = parsed.host_str() {
            if (host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost"))
                && parsed.path().starts_with("/wb-media/")
            {
                return Err("URL is already being remuxed.".to_string());
            }
        }

        let port = self.ensure_started().await?;

        // Check if this tab already has a live session for the exact same URL
        {
            let map = self.sessions.lock().unwrap();
            if let Some(existing) = map
                .values()
                .find(|s| s.tab_id == tab_id && s.original_url == trimmed)
            {
                existing.touch();
                return Ok(format!(
                    "http://127.0.0.1:{}/wb-media/{}/{}/master.m3u8",
                    port, self.secret, existing.id
                ));
            }
        }

        let sid = uuid::Uuid::new_v4().simple().to_string();
        let base_dir = self.root_dir.join(&sid);
        let cached_segs_dir = base_dir.join("cache");
        std::fs::create_dir_all(&cached_segs_dir)
            .map_err(|e| format!("Failed to create remux workspace: {e}"))?;

        let session = Arc::new(RemuxSession {
            id: sid.clone(),
            tab_id: tab_id.clone(),
            original_url: trimmed,
            referer,
            cookie_header,
            user_agent,
            base_dir,
            cached_segs_dir,
            probe_lock: tokio::sync::Mutex::new(()),
            plan: Mutex::new(None),
            worker_lock: tokio::sync::Mutex::new(()),
            worker: Mutex::new(None),
            sub_lock: tokio::sync::Mutex::new(()),
            next_gen: Mutex::new(0),
            last_access: Mutex::new(Instant::now()),
        });

        let evicted: Vec<Arc<RemuxSession>> = {
            let mut map = self.sessions.lock().unwrap();
            let mut removed = Vec::new();
            // Evict previous sessions belonging to this same tab (e.g. user switched episodes)
            let same_tab: Vec<String> = map
                .iter()
                .filter(|(_, s)| s.tab_id == tab_id)
                .map(|(k, _)| k.clone())
                .collect();
            for k in same_tab {
                if let Some(old) = map.remove(&k) {
                    removed.push(old);
                }
            }
            // Enforce global max concurrent sessions by LRU
            while map.len() >= MAX_SESSIONS {
                let oldest_key = map
                    .iter()
                    .min_by_key(|(_, s)| *s.last_access.lock().unwrap())
                    .map(|(k, _)| k.clone());
                if let Some(k) = oldest_key {
                    if let Some(old) = map.remove(&k) {
                        removed.push(old);
                    }
                } else {
                    break;
                }
            }
            map.insert(sid.clone(), Arc::clone(&session));
            removed
        };

        for old in evicted {
            old.shutdown();
        }

        Ok(format!(
            "http://127.0.0.1:{}/wb-media/{}/{}/master.m3u8",
            port, self.secret, sid
        ))
    }

    pub fn has_active_session_for_tab(&self, tab_id: &str) -> bool {
        self.sessions
            .lock()
            .unwrap()
            .values()
            .any(|s| s.tab_id == tab_id)
    }

    pub fn active_session_count(&self) -> usize {
        self.sessions.lock().unwrap().len()
    }

    pub fn cleanup_tab(&self, tab_id: &str) {
        let removed: Vec<Arc<RemuxSession>> = {
            let mut map = self.sessions.lock().unwrap();
            let keys: Vec<String> = map
                .iter()
                .filter(|(_, s)| s.tab_id == tab_id)
                .map(|(k, _)| k.clone())
                .collect();
            keys.into_iter().filter_map(|k| map.remove(&k)).collect()
        };
        for s in removed {
            s.shutdown();
        }
    }

    pub fn shutdown_all(&self) {
        let all: Vec<Arc<RemuxSession>> = {
            let mut map = self.sessions.lock().unwrap();
            map.drain().map(|(_, s)| s).collect()
        };
        for s in all {
            s.shutdown();
        }
        let _ = std::fs::remove_dir_all(&self.root_dir);
    }

    fn get_session(&self, sid: &str) -> Option<Arc<RemuxSession>> {
        let s = self.sessions.lock().unwrap().get(sid).cloned();
        if let Some(ref sess) = s {
            sess.touch();
        }
        s
    }

    async fn resolve_redirect_and_head(
        &self,
        session: &RemuxSession,
    ) -> Result<(String, Vec<u8>, Option<u64>), String> {
        let mut req = self
            .client
            .get(&session.original_url)
            .header("Range", "bytes=0-65535");
        if !session.user_agent.trim().is_empty() {
            req = req.header("User-Agent", session.user_agent.trim());
        }
        if let Some(ref r) = session.referer {
            if !r.trim().is_empty() {
                req = req.header("Referer", r.trim());
            }
        }
        if let Some(ref c) = session.cookie_header {
            if !c.trim().is_empty() {
                req = req.header("Cookie", c.trim());
            }
        }

        let mut resp = req
            .send()
            .await
            .map_err(|e| format!("Failed to reach media URL: {e}"))?;

        if !resp.status().is_success() && resp.status().as_u16() != 206 {
            return Err(format!("Media server returned HTTP {}", resp.status().as_u16()));
        }

        let final_url = resp.url().to_string();
        let total_size = parse_total_size_from_headers(resp.headers());

        // Read up to 64 KB (in case server ignored Range and returned 200 OK)
        let mut head = Vec::with_capacity(65536);
        while head.len() < 65536 {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    let take = chunk.len().min(65536 - head.len());
                    head.extend_from_slice(&chunk[..take]);
                }
                Ok(None) => break,
                Err(_) => break,
            }
        }
        Ok((final_url, head, total_size))
    }

    async fn fetch_range_bytes(
        &self,
        session: &RemuxSession,
        url: &str,
        start: u64,
        len: u64,
    ) -> Result<Vec<u8>, String> {
        let clamped_len = len.min(MAX_CUES_FETCH_BYTES);
        if clamped_len == 0 {
            return Ok(Vec::new());
        }
        let end = start.saturating_add(clamped_len).saturating_sub(1);
        let mut req = self
            .client
            .get(url)
            .header("Range", format!("bytes={start}-{end}"));
        if !session.user_agent.trim().is_empty() {
            req = req.header("User-Agent", session.user_agent.trim());
        }
        if let Some(ref r) = session.referer {
            if !r.trim().is_empty() {
                req = req.header("Referer", r.trim());
            }
        }
        let same_host = match (Url::parse(&session.original_url), Url::parse(url)) {
            (Ok(orig), Ok(dest)) => orig
                .host_str()
                .zip(dest.host_str())
                .map(|(a, b)| a.eq_ignore_ascii_case(b))
                .unwrap_or(false),
            _ => false,
        };
        if same_host {
            if let Some(ref c) = session.cookie_header {
                if !c.trim().is_empty() {
                    req = req.header("Cookie", c.trim());
                }
            }
        }
        let mut resp = req.send().await.map_err(|e| e.to_string())?;
        if resp.status().as_u16() != 206 && !resp.status().is_success() {
            return Err(format!("Range fetch returned HTTP {}", resp.status().as_u16()));
        }
        let mut buf = Vec::with_capacity(clamped_len as usize);
        while (buf.len() as u64) < clamped_len {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    let take = chunk.len().min((clamped_len as usize) - buf.len());
                    buf.extend_from_slice(&chunk[..take]);
                }
                Ok(None) => break,
                Err(e) => return Err(e.to_string()),
            }
        }
        Ok(buf)
    }

    async fn ensure_probed(&self, session: &RemuxSession) -> Result<ProbePlan, String> {
        if let Some(plan) = session.plan.lock().unwrap().clone() {
            return Ok(plan);
        }
        let _guard = session.probe_lock.lock().await;
        if let Some(plan) = session.plan.lock().unwrap().clone() {
            return Ok(plan);
        }

        let tools = self
            .tools
            .as_ref()
            .ok_or_else(|| "ffmpeg/ffprobe unavailable.".to_string())?;

        // 1. Resolve any 3xx redirect (e.g. Torrentio -> TorBox CDN) and peek first 64 KB
        let (resolved_url, head_bytes, total_size) = match self
            .resolve_redirect_and_head(session)
            .await
        {
            Ok(v) => v,
            Err(_) => (session.original_url.clone(), Vec::new(), None),
        };

        // 2. Run ffprobe on the resolved URL
        let ffprobe_path = tools.ffprobe.clone();
        let probe_url = resolved_url.clone();
        let headers = session.build_ffmpeg_headers_for(&resolved_url);
        let probe_out = tokio::task::spawn_blocking(move || {
            let mut cmd = Command::new(&ffprobe_path);
            cmd.arg("-v")
                .arg("error")
                .arg("-print_format")
                .arg("json")
                .arg("-show_format")
                .arg("-show_streams")
                .arg("-analyzeduration")
                .arg("8000000")
                .arg("-probesize")
                .arg("8000000");
            if !headers.is_empty() {
                cmd.arg("-headers").arg(&headers);
            }
            cmd.arg("-i").arg(&probe_url);
            cmd.output()
        })
        .await
        .map_err(|e| format!("ffprobe task failed: {e}"))?
        .map_err(|e| format!("Failed to spawn ffprobe: {e}"))?;

        if !probe_out.status.success() {
            let stderr = String::from_utf8_lossy(&probe_out.stderr);
            return Err(format!("ffprobe failed: {}", stderr.trim()));
        }

        let parsed: FfprobeOutput = serde_json::from_slice(&probe_out.stdout)
            .map_err(|e| format!("Failed to parse ffprobe output: {e}"))?;

        let (video_idx, video_stream) = parsed
            .streams
            .iter()
            .filter(|s| s.codec_type.as_deref() == Some("video"))
            .filter(|s| s.disposition.as_ref().and_then(|d| d.attached_pic).unwrap_or(0) == 0)
            .enumerate()
            .next()
            .ok_or_else(|| "No playable video stream found.".to_string())?;

        let audio_pick = pick_best_audio_stream(&parsed.streams);
        let (audio_tracks, subtitle_tracks) = extract_track_lists(&parsed.streams);

        let duration_secs = parsed
            .format
            .as_ref()
            .and_then(|f| f.duration.as_deref())
            .and_then(|d| d.parse::<f64>().ok())
            .filter(|d| d.is_finite() && *d > 0.5)
            .or_else(|| {
                video_stream
                    .duration
                    .as_deref()
                    .and_then(|d| d.parse::<f64>().ok())
                    .filter(|d| d.is_finite() && *d > 0.5)
            });

        let video_mode = choose_video_mode(
            video_stream.codec_name.as_deref().unwrap_or(""),
            video_stream.pix_fmt.as_deref().unwrap_or(""),
        );
        let audio_mode = match audio_pick {
            None => AudioMode::None,
            Some((_, astream)) => choose_audio_mode(
                astream.codec_name.as_deref().unwrap_or(""),
                astream.channels.unwrap_or(2),
            ),
        };

        // 3. Determine playlist mode (VOD with exact Matroska Cues or fixed transcode grid, else Event)
        let playlist_mode = match (video_mode, duration_secs) {
            (VideoMode::TranscodeVideoToolbox | VideoMode::TranscodeLibx264, Some(dur)) => {
                let segs = build_fixed_segments(dur, TARGET_TRANSCODE_SEG_SECS);
                PlaylistMode::Vod {
                    target_duration: TARGET_TRANSCODE_SEG_SECS.ceil() as u64,
                    segments: segs,
                }
            }
            (VideoMode::CopyH264 | VideoMode::CopyHevc, Some(dur)) => {
                // Attempt fast Matroska Cues extraction for instant VOD seeking with -c:v copy
                let cues_times = self
                    .extract_mkv_cue_times(session, &resolved_url, &head_bytes, total_size)
                    .await;
                if let Some(times) = cues_times {
                    let segs = build_cues_segments(&times, dur, TARGET_COPY_SEG_SECS);
                    if !segs.is_empty() {
                        let max_d = segs
                            .iter()
                            .map(|s| s.duration_secs.ceil() as u64)
                            .max()
                            .unwrap_or(6)
                            .max(1);
                        PlaylistMode::Vod {
                            segments: segs,
                            target_duration: max_d,
                        }
                    } else {
                        PlaylistMode::Event
                    }
                } else {
                    PlaylistMode::Event
                }
            }
            _ => PlaylistMode::Event,
        };

        let plan = ProbePlan {
            resolved_url,
            video_stream_index: video_idx,
            audio_stream_index: audio_pick.map(|(i, _)| i),
            video_mode,
            audio_mode,
            playlist_mode,
            audio_tracks,
            subtitle_tracks,
        };

        *session.plan.lock().unwrap() = Some(plan.clone());
        Ok(plan)
    }

    async fn extract_mkv_cue_times(
        &self,
        session: &RemuxSession,
        url: &str,
        head_bytes: &[u8],
        total_size: Option<u64>,
    ) -> Option<Vec<f64>> {
        if !head_bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
            return None;
        }
        let header_info = parse_mkv_header_locations(head_bytes)?;
        let ts_scale = header_info.timestamp_scale_ns.unwrap_or(1_000_000);

        let cues_offset = if let Some(off) = header_info.cues_abs_offset {
            off
        } else if let Some(sec_sh_off) = header_info.secondary_seekhead_abs_offset {
            // Follow a secondary SeekHead (often at the end of the file)
            let sh_bytes = self
                .fetch_range_bytes(session, url, sec_sh_off, 65536)
                .await
                .ok()?;
            let rel_cues = parse_seekhead_for_cues(&sh_bytes)?;
            header_info.segment_data_offset.checked_add(rel_cues)?
        } else {
            return None;
        };

        // Determine how many bytes to fetch for Cues
        let fetch_len = if let Some(tot) = total_size {
            if cues_offset >= tot {
                return None;
            }
            (tot - cues_offset).min(MAX_CUES_FETCH_BYTES)
        } else {
            512 * 1024
        };

        // First peek if Cues is already inside head_bytes
        let cues_buf: Vec<u8> =
            if (cues_offset as usize) < head_bytes.len() && (cues_offset as usize) + 16 < head_bytes.len() {
                if let Some(elem_total) = ebml_element_total_size(&head_bytes[cues_offset as usize..]) {
                    if (cues_offset as usize) + elem_total <= head_bytes.len() {
                        head_bytes[cues_offset as usize..(cues_offset as usize) + elem_total].to_vec()
                    } else {
                        self.fetch_range_bytes(session, url, cues_offset, elem_total as u64)
                            .await
                            .ok()?
                    }
                } else {
                    self.fetch_range_bytes(session, url, cues_offset, fetch_len)
                        .await
                        .ok()?
                }
            } else {
                self.fetch_range_bytes(session, url, cues_offset, fetch_len)
                    .await
                    .ok()?
            };

        let times = parse_mkv_cues_timestamps(&cues_buf, ts_scale);
        if times.len() >= 2 {
            Some(times)
        } else {
            None
        }
    }

    fn spawn_ffmpeg_worker(
        &self,
        session: &RemuxSession,
        plan: &ProbePlan,
        start_seg_idx: usize,
        start_time_secs: f64,
    ) -> Result<(), String> {
        let tools = self
            .tools
            .as_ref()
            .ok_or_else(|| "ffmpeg unavailable.".to_string())?;

        // Kill previous worker if running
        if let Some(mut prev) = session.worker.lock().unwrap().take() {
            prev.kill_and_wait();
        }

        let gen = {
            let mut g = session.next_gen.lock().unwrap();
            *g += 1;
            *g
        };
        let gen_dir = session.base_dir.join(format!("gen_{gen}"));
        std::fs::create_dir_all(&gen_dir)
            .map_err(|e| format!("Failed to create ffmpeg generation dir: {e}"))?;

        let mut cmd = Command::new(&tools.ffmpeg);
        cmd.arg("-hide_banner")
            .arg("-loglevel")
            .arg("error")
            .arg("-y");

        let headers = session.build_ffmpeg_headers_for(&plan.resolved_url);
        if !headers.is_empty() {
            cmd.arg("-headers").arg(&headers);
        }

        cmd.arg("-reconnect")
            .arg("1")
            .arg("-reconnect_streamed")
            .arg("1")
            .arg("-reconnect_delay_max")
            .arg("5");

        let is_seek = start_seg_idx > 0 && start_time_secs > 0.05;
        let is_copy = matches!(plan.video_mode, VideoMode::CopyH264 | VideoMode::CopyHevc);

        if is_seek {
            if is_copy {
                cmd.arg("-noaccurate_seek");
                // Slight +50ms nudge ensures -ss lands directly on the target CueTime keyframe
                cmd.arg("-ss").arg(format!("{:.3}", start_time_secs + 0.05));
            } else {
                cmd.arg("-ss").arg(format!("{:.3}", start_time_secs));
            }
        }

        cmd.arg("-i").arg(&plan.resolved_url);

        cmd.arg("-map")
            .arg(format!("0:v:{}", plan.video_stream_index));
        if let Some(aidx) = plan.audio_stream_index {
            cmd.arg("-map").arg(format!("0:a:{aidx}?"));
        }

        // Video codec configuration
        match plan.video_mode {
            VideoMode::CopyH264 => {
                cmd.arg("-c:v").arg("copy");
            }
            VideoMode::CopyHevc => {
                cmd.arg("-c:v").arg("copy").arg("-tag:v").arg("hvc1");
            }
            VideoMode::TranscodeVideoToolbox => {
                cmd.arg("-c:v")
                    .arg("h264_videotoolbox")
                    .arg("-pix_fmt")
                    .arg("yuv420p")
                    .arg("-b:v")
                    .arg("8000k")
                    .arg("-maxrate")
                    .arg("12000k")
                    .arg("-bufsize")
                    .arg("16000k")
                    .arg("-force_key_frames")
                    .arg(format!("expr:gte(t,n_forced*{})", TARGET_TRANSCODE_SEG_SECS as u64));
            }
            VideoMode::TranscodeLibx264 => {
                cmd.arg("-c:v")
                    .arg("libx264")
                    .arg("-preset")
                    .arg("veryfast")
                    .arg("-crf")
                    .arg("22")
                    .arg("-pix_fmt")
                    .arg("yuv420p")
                    .arg("-force_key_frames")
                    .arg(format!("expr:gte(t,n_forced*{})", TARGET_TRANSCODE_SEG_SECS as u64));
            }
        }

        // Audio codec configuration
        match plan.audio_mode {
            AudioMode::None => {
                cmd.arg("-an");
            }
            AudioMode::CopyAac => {
                cmd.arg("-c:a").arg("copy");
            }
            AudioMode::TranscodeAac => {
                cmd.arg("-c:a")
                    .arg("aac")
                    .arg("-ac")
                    .arg("2")
                    .arg("-b:a")
                    .arg("192k")
                    .arg("-ar")
                    .arg("48000");
            }
        }

        if is_seek {
            cmd.arg("-copyts").arg("-avoid_negative_ts").arg("disabled");
        }

        let hls_time = if is_copy {
            TARGET_COPY_SEG_SECS
        } else {
            TARGET_TRANSCODE_SEG_SECS
        };

        let seg_pattern = gen_dir.join("chunk_%d.m4s");
        let live_m3u8 = gen_dir.join("live.m3u8");

        cmd.arg("-f")
            .arg("hls")
            .arg("-hls_time")
            .arg(format!("{hls_time:.0}"))
            .arg("-hls_list_size")
            .arg("0")
            .arg("-hls_playlist_type")
            .arg("event")
            .arg("-hls_segment_type")
            .arg("fmp4")
            .arg("-hls_fmp4_init_filename")
            .arg("init.mp4")
            .arg("-hls_segment_options")
            .arg("movflags=+frag_discont")
            .arg("-hls_flags")
            .arg("temp_file+independent_segments")
            .arg("-hls_segment_filename")
            .arg(&seg_pattern)
            .arg(&live_m3u8);

        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());

        let child = cmd
            .spawn()
            .map_err(|e| format!("Failed to spawn ffmpeg remuxer: {e}"))?;

        *session.worker.lock().unwrap() = Some(ActiveWorker {
            generation: gen,
            dir: gen_dir,
            start_seg_idx,
            child,
        });

        Ok(())
    }

    async fn ensure_audio_selected(
        &self,
        session: &RemuxSession,
        audio_idx: usize,
    ) -> Result<ProbePlan, String> {
        let mut plan = self.ensure_probed(session).await?;
        let track = plan
            .audio_tracks
            .iter()
            .find(|t| t.index == audio_idx)
            .cloned()
            .ok_or_else(|| format!("Audio track {audio_idx} not found."))?;

        if plan.audio_stream_index == Some(audio_idx) {
            return Ok(plan);
        }

        let _wguard = session.worker_lock.lock().await;
        // Re-check under worker lock
        {
            let mut locked = session.plan.lock().unwrap();
            if let Some(ref mut cur) = *locked {
                if cur.audio_stream_index == Some(audio_idx) {
                    return Ok(cur.clone());
                }
                cur.audio_stream_index = Some(audio_idx);
                cur.audio_mode = choose_audio_mode(&track.codec, track.channels);
                plan = cur.clone();
            }
        }
        // Kill worker spawned for previous audio stream so next segment/init uses the new stream
        if let Some(mut prev) = session.worker.lock().unwrap().take() {
            prev.kill_and_wait();
        }
        Ok(plan)
    }

    async fn get_tracks_json(&self, session: &RemuxSession) -> Result<String, String> {
        let plan = self.ensure_probed(session).await?;
        let resp = MediaTracksResponse {
            audio_tracks: plan.audio_tracks,
            active_audio_index: plan.audio_stream_index,
            subtitle_tracks: plan.subtitle_tracks,
        };
        serde_json::to_string(&resp).map_err(|e| format!("Failed to serialize tracks: {e}"))
    }

    async fn extract_subtitle_vtt(
        &self,
        session: &RemuxSession,
        sub_idx: usize,
    ) -> Result<PathBuf, String> {
        let plan = self.ensure_probed(session).await?;
        if !plan.subtitle_tracks.iter().any(|t| t.index == sub_idx) {
            return Err(format!("Subtitle track {sub_idx} not found."));
        }
        let target_path = session.base_dir.join(format!("sub_{sub_idx}.vtt"));
        if target_path.is_file() {
            return Ok(target_path);
        }

        let _sguard = session.sub_lock.lock().await;
        if target_path.is_file() {
            return Ok(target_path);
        }

        let tools = self
            .tools
            .as_ref()
            .ok_or_else(|| "ffmpeg unavailable.".to_string())?;
        let ffmpeg_path = tools.ffmpeg.clone();
        let input_url = plan.resolved_url.clone();
        let headers = session.build_ffmpeg_headers_for(&input_url);
        let tmp_path = session.base_dir.join(format!("sub_{sub_idx}.tmp.vtt"));
        let tmp_clone = tmp_path.clone();

        let out = tokio::task::spawn_blocking(move || {
            let mut cmd = Command::new(&ffmpeg_path);
            cmd.arg("-hide_banner")
                .arg("-loglevel")
                .arg("error")
                .arg("-y");
            if !headers.is_empty() {
                cmd.arg("-headers").arg(&headers);
            }
            cmd.arg("-i")
                .arg(&input_url)
                .arg("-map")
                .arg(format!("0:s:{sub_idx}"))
                .arg("-c:s")
                .arg("webvtt")
                .arg("-f")
                .arg("webvtt")
                .arg(&tmp_clone);
            cmd.output()
        })
        .await
        .map_err(|e| format!("Subtitle extraction task failed: {e}"))?
        .map_err(|e| format!("Failed to spawn ffmpeg for subtitles: {e}"))?;

        if !out.status.success() || !tmp_path.is_file() {
            let _ = std::fs::remove_file(&tmp_path);
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(format!(
                "Failed to extract subtitle track {sub_idx}: {}",
                stderr.trim()
            ));
        }

        std::fs::rename(&tmp_path, &target_path)
            .map_err(|e| format!("Failed to finalize subtitle file: {e}"))?;
        Ok(target_path)
    }

    async fn ensure_init_mp4(
        &self,
        session: &RemuxSession,
        requested_audio_idx: Option<usize>,
    ) -> Result<PathBuf, String> {
        let plan = if let Some(aidx) = requested_audio_idx {
            self.ensure_audio_selected(session, aidx).await?
        } else {
            self.ensure_probed(session).await?
        };
        let cache_dir = session.cache_dir_for_audio(plan.audio_stream_index);
        let cached_init = cache_dir.join("init.mp4");
        if cached_init.is_file() {
            return Ok(cached_init);
        }

        let gen_dir = {
            let _wguard = session.worker_lock.lock().await;
            let existing_dir = session
                .worker
                .lock()
                .unwrap()
                .as_ref()
                .map(|w| w.dir.clone());
            if let Some(d) = existing_dir {
                d
            } else {
                self.spawn_ffmpeg_worker(session, &plan, 0, 0.0)?;
                session
                    .worker
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map(|w| w.dir.clone())
                    .ok_or_else(|| "Worker did not start.".to_string())?
            }
        };

        let init_path = gen_dir.join("init.mp4");
        let first_chunk = gen_dir.join("chunk_0.m4s");
        let deadline = Instant::now() + Duration::from_secs(25);

        loop {
            // Wait until chunk_0.m4s exists (guaranteeing init.mp4 is completely flushed)
            // OR init.mp4 is non-empty and live.m3u8 exists.
            if init_path.is_file()
                && (first_chunk.is_file() || gen_dir.join("live.m3u8").is_file())
            {
                let _ = std::fs::hard_link(&init_path, &cached_init)
                    .or_else(|_| std::fs::copy(&init_path, &cached_init).map(|_| ()));
                return Ok(if cached_init.is_file() {
                    cached_init
                } else {
                    init_path
                });
            }
            if Instant::now() >= deadline {
                return Err("Timed out waiting for fMP4 init segment.".to_string());
            }
            // Check if ffmpeg died prematurely
            {
                let mut w = session.worker.lock().unwrap();
                if let Some(worker) = w.as_mut() {
                    if let Ok(Some(status)) = worker.child.try_wait() {
                        if !init_path.is_file() {
                            return Err(format!("ffmpeg exited before init.mp4 ({status})"));
                        }
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(60)).await;
        }
    }

    async fn get_playlist_for_audio(
        &self,
        session: &RemuxSession,
        requested_audio_idx: Option<usize>,
    ) -> Result<String, String> {
        let plan = if let Some(aidx) = requested_audio_idx {
            self.ensure_audio_selected(session, aidx).await?
        } else {
            self.ensure_probed(session).await?
        };

        // Kick off ffmpeg at t=0 immediately so init.mp4 & seg_0 are already warming up!
        {
            let _wguard = session.worker_lock.lock().await;
            if session.worker.lock().unwrap().is_none() {
                self.spawn_ffmpeg_worker(session, &plan, 0, 0.0)?;
            }
        }

        let init_uri = match requested_audio_idx {
            Some(aidx) => format!("a{aidx}_init.mp4"),
            None => "init.mp4".to_string(),
        };
        let seg_prefix = match requested_audio_idx {
            Some(aidx) => format!("a{aidx}_seg_"),
            None => "seg_".to_string(),
        };

        match &plan.playlist_mode {
            PlaylistMode::Vod {
                segments,
                target_duration,
            } => {
                let mut out = String::with_capacity(segments.len() * 32 + 256);
                out.push_str("#EXTM3U\n");
                out.push_str("#EXT-X-VERSION:7\n");
                out.push_str(&format!("#EXT-X-TARGETDURATION:{target_duration}\n"));
                out.push_str("#EXT-X-MEDIA-SEQUENCE:0\n");
                out.push_str("#EXT-X-PLAYLIST-TYPE:VOD\n");
                out.push_str("#EXT-X-INDEPENDENT-SEGMENTS\n");
                out.push_str(&format!("#EXT-X-MAP:URI=\"{init_uri}\"\n"));
                for seg in segments {
                    out.push_str(&format!("#EXTINF:{:.6},\n", seg.duration_secs.max(0.1)));
                    out.push_str(&format!("{seg_prefix}{}.m4s\n", seg.index));
                }
                out.push_str("#EXT-X-ENDLIST\n");
                Ok(out)
            }
            PlaylistMode::Event => {
                // Wait for live.m3u8 with at least 1 segment from active gen
                let gen_dir = session
                    .worker
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map(|w| w.dir.clone())
                    .ok_or_else(|| "Remux worker unavailable.".to_string())?;
                let live_path = gen_dir.join("live.m3u8");
                let deadline = Instant::now() + Duration::from_secs(25);
                loop {
                    if let Ok(raw) = std::fs::read_to_string(&live_path) {
                        if raw.contains("chunk_0.m4s") {
                            let rewritten = raw
                                .replace("URI=\"init.mp4\"", &format!("URI=\"{init_uri}\""))
                                .replace("chunk_", &seg_prefix);
                            return Ok(rewritten);
                        }
                    }
                    if Instant::now() >= deadline {
                        return Err("Timed out waiting for initial HLS playlist.".to_string());
                    }
                    tokio::time::sleep(Duration::from_millis(80)).await;
                }
            }
        }
    }

    async fn get_segment_file(
        &self,
        session: &RemuxSession,
        seg_idx: usize,
        requested_audio_idx: Option<usize>,
    ) -> Result<PathBuf, String> {
        let plan = if let Some(aidx) = requested_audio_idx {
            self.ensure_audio_selected(session, aidx).await?
        } else {
            self.ensure_probed(session).await?
        };
        let cache_dir = session.cache_dir_for_audio(plan.audio_stream_index);

        // 1. Event mode: serve directly from worker's gen directory
        if matches!(plan.playlist_mode, PlaylistMode::Event) {
            let gen_dir = {
                let _wguard = session.worker_lock.lock().await;
                if session.worker.lock().unwrap().is_none() {
                    self.spawn_ffmpeg_worker(session, &plan, 0, 0.0)?;
                }
                session
                    .worker
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map(|w| w.dir.clone())
                    .ok_or_else(|| "Remux worker unavailable.".to_string())?
            };
            let chunk_path = gen_dir.join(format!("chunk_{seg_idx}.m4s"));
            let deadline = Instant::now() + Duration::from_secs(30);
            loop {
                if chunk_path.is_file() {
                    return Ok(chunk_path);
                }
                if Instant::now() >= deadline {
                    return Err("Timed out waiting for segment.".to_string());
                }
                tokio::time::sleep(Duration::from_millis(60)).await;
            }
        }

        // 2. VOD mode
        let PlaylistMode::Vod { ref segments, .. } = plan.playlist_mode else {
            unreachable!();
        };
        let seg_spec = segments
            .get(seg_idx)
            .ok_or_else(|| format!("Segment {seg_idx} out of range."))?
            .clone();

        // Check disk cache first
        let cached_path = cache_dir.join(format!("seg_{seg_idx}.m4s"));
        if cached_path.is_file() {
            return Ok(cached_path);
        }

        // Decide whether the active worker is already producing seg_idx (or shortly will),
        // or whether the user seeked and we should restart ffmpeg at seg_spec.start_secs.
        let (worker_gen, worker_dir, worker_start_idx) = {
            let _wguard = session.worker_lock.lock().await;
            let need_restart = {
                let w = session.worker.lock().unwrap();
                match w.as_ref() {
                    None => true,
                    Some(worker) => {
                        if seg_idx < worker.start_seg_idx {
                            true
                        } else {
                            let rel = seg_idx - worker.start_seg_idx;
                            // Inspect how many chunks this worker has already emitted
                            let ready_count = count_ready_chunks(&worker.dir);
                            // If requested segment is more than 4 chunks ahead of current output, seek!
                            rel > ready_count + 4
                        }
                    }
                }
            };

            if need_restart {
                self.spawn_ffmpeg_worker(session, &plan, seg_idx, seg_spec.start_secs)?;
            }

            let w = session.worker.lock().unwrap();
            let worker = w
                .as_ref()
                .ok_or_else(|| "Failed to acquire active remux worker.".to_string())?;
            (worker.generation, worker.dir.clone(), worker.start_seg_idx)
        };

        let rel_idx = seg_idx.saturating_sub(worker_start_idx);
        let target_chunk = worker_dir.join(format!("chunk_{rel_idx}.m4s"));
        let live_path = worker_dir.join("live.m3u8");
        let deadline = Instant::now() + Duration::from_secs(30);

        loop {
            // Another seek superseded this worker?
            {
                let cur_gen = session
                    .worker
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map(|w| w.generation)
                    .unwrap_or(0);
                if cur_gen != worker_gen && !target_chunk.is_file() {
                    return Err("Superseded by newer seek.".to_string());
                }
            }

            if target_chunk.is_file() {
                // Verify chunk is listed in live.m3u8 (or next chunk exists) to be 100% certain it's finalized
                let next_chunk = worker_dir.join(format!("chunk_{}.m4s", rel_idx + 1));
                let listed = next_chunk.is_file()
                    || std::fs::read_to_string(&live_path)
                        .map(|s| s.contains(&format!("chunk_{rel_idx}.m4s")))
                        .unwrap_or(false);
                if listed {
                    let _ = std::fs::hard_link(&target_chunk, &cached_path)
                        .or_else(|_| std::fs::copy(&target_chunk, &cached_path).map(|_| ()));
                    return Ok(if cached_path.is_file() {
                        cached_path
                    } else {
                        target_chunk
                    });
                }
            }

            // If ffmpeg exited cleanly (EOF) before producing rel_idx (e.g. slight tail rounding),
            // serve the last chunk if it's within 1 index of EOF, else return error.
            let exited = {
                let mut w = session.worker.lock().unwrap();
                match w.as_mut() {
                    Some(worker) if worker.generation == worker_gen => {
                        worker.child.try_wait().ok().flatten().is_some()
                    }
                    _ => true,
                }
            };
            if exited {
                if target_chunk.is_file() {
                    let _ = std::fs::hard_link(&target_chunk, &cached_path)
                        .or_else(|_| std::fs::copy(&target_chunk, &cached_path).map(|_| ()));
                    return Ok(if cached_path.is_file() {
                        cached_path
                    } else {
                        target_chunk
                    });
                }
                if rel_idx > 0 {
                    let prev = worker_dir.join(format!("chunk_{}.m4s", rel_idx - 1));
                    if prev.is_file() && seg_idx + 1 >= segments.len() {
                        return Ok(prev);
                    }
                }
                return Err(format!("ffmpeg exited before producing segment {seg_idx}."));
            }

            if Instant::now() >= deadline {
                return Err(format!("Timed out waiting for segment {seg_idx}."));
            }
            tokio::time::sleep(Duration::from_millis(55)).await;
        }
    }
}

fn count_ready_chunks(dir: &Path) -> usize {
    let live = dir.join("live.m3u8");
    if let Ok(text) = std::fs::read_to_string(live) {
        text.lines()
            .filter(|l| l.starts_with("chunk_") && l.ends_with(".m4s"))
            .count()
    } else {
        0
    }
}

// ── Minimal HTTP/1.1 Server with CORS + Byte-Range ───────────────────────────

async fn handle_http_connection(
    server: Arc<MediaRemuxServer>,
    mut stream: TcpStream,
) -> Result<(), String> {
    let _ = stream.set_nodelay(true);
    let mut reader = BufReader::new(&mut stream);

    let mut request_line = String::new();
    let n = tokio::time::timeout(Duration::from_secs(10), reader.read_line(&mut request_line))
        .await
        .map_err(|_| "Request timeout".to_string())?
        .map_err(|e| e.to_string())?;
    if n == 0 {
        return Ok(());
    }

    let mut parts = request_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("");

    let mut range_header: Option<String> = None;
    loop {
        let mut line = String::new();
        let read = tokio::time::timeout(Duration::from_secs(5), reader.read_line(&mut line))
            .await
            .map_err(|_| "Header timeout".to_string())?
            .map_err(|e| e.to_string())?;
        if read == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("range") {
                range_header = Some(v.trim().to_string());
            }
        }
    }

    let stream = reader.into_inner();

    if method.eq_ignore_ascii_case("OPTIONS") {
        write_cors_empty(stream, 204, "No Content").await?;
        return Ok(());
    }

    let is_head = method.eq_ignore_ascii_case("HEAD");
    if !method.eq_ignore_ascii_case("GET") && !is_head {
        write_text_response(stream, 405, "Method Not Allowed", "Method Not Allowed").await?;
        return Ok(());
    }

    let path = target.split('?').next().unwrap_or("");
    let segs: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    if segs.len() != 4 || segs[0] != "wb-media" || segs[1] != server.secret {
        write_text_response(stream, 404, "Not Found", "Not Found").await?;
        return Ok(());
    }

    let sid = segs[2];
    let file_name = segs[3];

    let Some(session) = server.get_session(sid) else {
        write_text_response(stream, 404, "Not Found", "Session not found").await?;
        return Ok(());
    };

    if file_name == "tracks.json" {
        match server.get_tracks_json(&session).await {
            Ok(json) => {
                write_bytes_response(
                    stream,
                    "application/json; charset=utf-8",
                    json.as_bytes(),
                    None,
                    is_head,
                )
                .await?;
            }
            Err(err) => {
                write_text_response(stream, 502, "Bad Gateway", &err).await?;
            }
        }
        return Ok(());
    }

    if let Some(sub_str) = file_name
        .strip_prefix("sub_")
        .and_then(|s| s.strip_suffix(".vtt"))
    {
        if let Ok(sub_idx) = sub_str.parse::<usize>() {
            match server.extract_subtitle_vtt(&session, sub_idx).await {
                Ok(path) => {
                    serve_file_with_range(
                        stream,
                        &path,
                        "text/vtt; charset=utf-8",
                        range_header.as_deref(),
                        is_head,
                    )
                    .await?;
                }
                Err(err) => {
                    write_text_response(stream, 502, "Bad Gateway", &err).await?;
                }
            }
            return Ok(());
        }
    }

    if file_name == "master.m3u8" {
        match server.get_playlist_for_audio(&session, None).await {
            Ok(playlist) => {
                write_bytes_response(
                    stream,
                    "application/vnd.apple.mpegurl; charset=utf-8",
                    playlist.as_bytes(),
                    None,
                    is_head,
                )
                .await?;
            }
            Err(err) => {
                write_text_response(stream, 502, "Bad Gateway", &err).await?;
            }
        }
        return Ok(());
    }

    if let Some(a_str) = file_name
        .strip_prefix("audio_")
        .and_then(|s| s.strip_suffix(".m3u8"))
    {
        if let Ok(a_idx) = a_str.parse::<usize>() {
            match server.get_playlist_for_audio(&session, Some(a_idx)).await {
                Ok(playlist) => {
                    write_bytes_response(
                        stream,
                        "application/vnd.apple.mpegurl; charset=utf-8",
                        playlist.as_bytes(),
                        None,
                        is_head,
                    )
                    .await?;
                }
                Err(err) => {
                    write_text_response(stream, 502, "Bad Gateway", &err).await?;
                }
            }
            return Ok(());
        }
    }

    if file_name == "init.mp4" {
        match server.ensure_init_mp4(&session, None).await {
            Ok(path) => {
                serve_file_with_range(stream, &path, "video/mp4", range_header.as_deref(), is_head)
                    .await?;
            }
            Err(err) => {
                write_text_response(stream, 502, "Bad Gateway", &err).await?;
            }
        }
        return Ok(());
    }

    if let Some(a_str) = file_name
        .strip_prefix('a')
        .and_then(|s| s.strip_suffix("_init.mp4"))
    {
        if let Ok(a_idx) = a_str.parse::<usize>() {
            match server.ensure_init_mp4(&session, Some(a_idx)).await {
                Ok(path) => {
                    serve_file_with_range(
                        stream,
                        &path,
                        "video/mp4",
                        range_header.as_deref(),
                        is_head,
                    )
                    .await?;
                }
                Err(err) => {
                    write_text_response(stream, 502, "Bad Gateway", &err).await?;
                }
            }
            return Ok(());
        }
    }

    if let Some(num_str) = file_name
        .strip_prefix("seg_")
        .and_then(|s| s.strip_suffix(".m4s"))
    {
        if let Ok(idx) = num_str.parse::<usize>() {
            match server.get_segment_file(&session, idx, None).await {
                Ok(path) => {
                    serve_file_with_range(
                        stream,
                        &path,
                        "video/iso.segment",
                        range_header.as_deref(),
                        is_head,
                    )
                    .await?;
                }
                Err(err) => {
                    write_text_response(stream, 502, "Bad Gateway", &err).await?;
                }
            }
            return Ok(());
        }
    }

    if let Some(rest) = file_name
        .strip_prefix('a')
        .and_then(|s| s.strip_suffix(".m4s"))
    {
        if let Some((a_str, seg_str)) = rest.split_once("_seg_") {
            if let (Ok(a_idx), Ok(seg_idx)) = (a_str.parse::<usize>(), seg_str.parse::<usize>()) {
                match server.get_segment_file(&session, seg_idx, Some(a_idx)).await {
                    Ok(path) => {
                        serve_file_with_range(
                            stream,
                            &path,
                            "video/iso.segment",
                            range_header.as_deref(),
                            is_head,
                        )
                        .await?;
                    }
                    Err(err) => {
                        write_text_response(stream, 502, "Bad Gateway", &err).await?;
                    }
                }
                return Ok(());
            }
        }
    }

    write_text_response(stream, 404, "Not Found", "Unknown media resource").await?;
    Ok(())
}

async fn write_cors_empty(stream: &mut TcpStream, code: u16, reason: &str) -> Result<(), String> {
    let resp = format!(
        "HTTP/1.1 {code} {reason}\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Allow-Methods: GET, HEAD, OPTIONS\r\n\
         Access-Control-Allow-Headers: Range, Origin, Accept\r\n\
         Access-Control-Expose-Headers: Content-Length, Content-Range, Accept-Ranges\r\n\
         Content-Length: 0\r\n\
         Connection: close\r\n\r\n"
    );
    stream
        .write_all(resp.as_bytes())
        .await
        .map_err(|e| e.to_string())
}

async fn write_text_response(
    stream: &mut TcpStream,
    code: u16,
    reason: &str,
    body: &str,
) -> Result<(), String> {
    let bytes = body.as_bytes();
    let header = format!(
        "HTTP/1.1 {code} {reason}\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Cache-Control: no-store\r\n\
         Connection: close\r\n\r\n",
        bytes.len()
    );
    stream
        .write_all(header.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    stream.write_all(bytes).await.map_err(|e| e.to_string())
}

async fn write_bytes_response(
    stream: &mut TcpStream,
    content_type: &str,
    data: &[u8],
    range: Option<&str>,
    is_head: bool,
) -> Result<(), String> {
    let total = data.len() as u64;
    if let Some((start, end)) = range.and_then(|r| parse_byte_range(r, total)) {
        let slice = &data[start as usize..=end as usize];
        let header = format!(
            "HTTP/1.1 206 Partial Content\r\n\
             Content-Type: {content_type}\r\n\
             Content-Length: {}\r\n\
             Content-Range: bytes {start}-{end}/{total}\r\n\
             Accept-Ranges: bytes\r\n\
             Access-Control-Allow-Origin: *\r\n\
             Access-Control-Expose-Headers: Content-Length, Content-Range, Accept-Ranges\r\n\
             Cache-Control: no-store\r\n\
             Connection: close\r\n\r\n",
            slice.len()
        );
        stream
            .write_all(header.as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        if !is_head {
            stream.write_all(slice).await.map_err(|e| e.to_string())?;
        }
        return Ok(());
    }

    let header = format!(
        "HTTP/1.1 200 OK\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {total}\r\n\
         Accept-Ranges: bytes\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Expose-Headers: Content-Length, Content-Range, Accept-Ranges\r\n\
         Cache-Control: no-store\r\n\
         Connection: close\r\n\r\n"
    );
    stream
        .write_all(header.as_bytes())
        .await
        .map_err(|e| e.to_string())?;
    if !is_head {
        stream.write_all(data).await.map_err(|e| e.to_string())?;
    }
    Ok(())
}

async fn serve_file_with_range(
    stream: &mut TcpStream,
    path: &Path,
    content_type: &str,
    range: Option<&str>,
    is_head: bool,
) -> Result<(), String> {
    let mut file = tokio::fs::File::open(path)
        .await
        .map_err(|e| format!("Failed to open segment: {e}"))?;
    let meta = file.metadata().await.map_err(|e| e.to_string())?;
    let total = meta.len();

    let (status_line, start, len, content_range_hdr) =
        if let Some((s, e)) = range.and_then(|r| parse_byte_range(r, total)) {
            (
                "HTTP/1.1 206 Partial Content",
                s,
                e - s + 1,
                format!("Content-Range: bytes {s}-{e}/{total}\r\n"),
            )
        } else {
            ("HTTP/1.1 200 OK", 0, total, String::new())
        };

    let header = format!(
        "{status_line}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {len}\r\n\
         {content_range_hdr}\
         Accept-Ranges: bytes\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Expose-Headers: Content-Length, Content-Range, Accept-Ranges\r\n\
         Cache-Control: public, max-age=3600\r\n\
         Connection: close\r\n\r\n"
    );
    stream
        .write_all(header.as_bytes())
        .await
        .map_err(|e| e.to_string())?;

    if is_head || len == 0 {
        return Ok(());
    }

    if start > 0 {
        use tokio::io::AsyncSeekExt;
        file.seek(std::io::SeekFrom::Start(start))
            .await
            .map_err(|e| e.to_string())?;
    }
    let mut limited = file.take(len);
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = limited.read(&mut buf).await.map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        stream
            .write_all(&buf[..n])
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn parse_byte_range(header: &str, total: u64) -> Option<(u64, u64)> {
    if total == 0 {
        return None;
    }
    let spec = header.trim().strip_prefix("bytes=")?;
    let first = spec.split(',').next()?.trim();
    let (s_str, e_str) = first.split_once('-')?;
    if s_str.is_empty() {
        let suffix: u64 = e_str.trim().parse().ok()?;
        if suffix == 0 {
            return None;
        }
        let start = total.saturating_sub(suffix);
        return Some((start, total - 1));
    }
    let start: u64 = s_str.trim().parse().ok()?;
    if start >= total {
        return None;
    }
    let end = if e_str.trim().is_empty() {
        total - 1
    } else {
        e_str.trim().parse::<u64>().ok()?.min(total - 1)
    };
    if end < start {
        return None;
    }
    Some((start, end))
}

fn parse_total_size_from_headers(headers: &reqwest::header::HeaderMap) -> Option<u64> {
    if let Some(cr) = headers.get("content-range").and_then(|v| v.to_str().ok()) {
        if let Some((_, tot)) = cr.rsplit_once('/') {
            if let Ok(n) = tot.trim().parse::<u64>() {
                if n > 0 {
                    return Some(n);
                }
            }
        }
    }
    headers
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|&n| n > 0)
}

// ── FFprobe JSON & Codec Selection ───────────────────────────────────────────

#[derive(Debug, Deserialize)]
struct FfprobeOutput {
    #[serde(default)]
    streams: Vec<FfprobeStream>,
    format: Option<FfprobeFormat>,
}

#[derive(Debug, Deserialize)]
struct FfprobeFormat {
    duration: Option<String>,
}

#[derive(Debug, Deserialize)]
struct FfprobeStream {
    codec_type: Option<String>,
    codec_name: Option<String>,
    pix_fmt: Option<String>,
    channels: Option<u32>,
    duration: Option<String>,
    disposition: Option<FfprobeDisposition>,
    tags: Option<HashMap<String, String>>,
}

#[derive(Debug, Deserialize)]
struct FfprobeDisposition {
    default: Option<i32>,
    attached_pic: Option<i32>,
}

fn is_text_subtitle_codec(codec_name: &str) -> bool {
    matches!(
        codec_name.trim().to_ascii_lowercase().as_str(),
        "subrip"
            | "srt"
            | "ass"
            | "ssa"
            | "webvtt"
            | "mov_text"
            | "text"
            | "utf8"
            | "ttml"
            | "sami"
            | "jacosub"
            | "microdvd"
            | "mpl2"
            | "pjs"
            | "realtext"
            | "stl"
            | "subviewer"
            | "subviewer1"
            | "vplayer"
    )
}

fn stream_tag_ci(stream: &FfprobeStream, key: &str) -> String {
    stream
        .tags
        .as_ref()
        .and_then(|tags| {
            tags.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v.trim().to_string())
        })
        .unwrap_or_default()
}

fn extract_track_lists(streams: &[FfprobeStream]) -> (Vec<MediaTrackInfo>, Vec<MediaTrackInfo>) {
    let audio_tracks: Vec<MediaTrackInfo> = streams
        .iter()
        .filter(|s| s.codec_type.as_deref() == Some("audio"))
        .enumerate()
        .map(|(idx, s)| MediaTrackInfo {
            index: idx,
            codec: s.codec_name.clone().unwrap_or_default(),
            language: stream_tag_ci(s, "language"),
            title: stream_tag_ci(s, "title"),
            channels: s.channels.unwrap_or(2),
            is_default: s.disposition.as_ref().and_then(|d| d.default).unwrap_or(0) != 0,
        })
        .collect();

    let subtitle_tracks: Vec<MediaTrackInfo> = streams
        .iter()
        .filter(|s| s.codec_type.as_deref() == Some("subtitle"))
        .enumerate()
        .filter(|(_, s)| is_text_subtitle_codec(s.codec_name.as_deref().unwrap_or("")))
        .map(|(idx, s)| MediaTrackInfo {
            index: idx,
            codec: s.codec_name.clone().unwrap_or_default(),
            language: stream_tag_ci(s, "language"),
            title: stream_tag_ci(s, "title"),
            channels: 0,
            is_default: s.disposition.as_ref().and_then(|d| d.default).unwrap_or(0) != 0,
        })
        .collect();

    (audio_tracks, subtitle_tracks)
}

fn pick_best_audio_stream(streams: &[FfprobeStream]) -> Option<(usize, &FfprobeStream)> {
    let audio_streams: Vec<(usize, &FfprobeStream)> = streams
        .iter()
        .filter(|s| s.codec_type.as_deref() == Some("audio"))
        .enumerate()
        .collect();
    if audio_streams.is_empty() {
        return None;
    }
    // Prefer default English, then English, then default, then first audio track
    let is_english = |s: &FfprobeStream| {
        s.tags
            .as_ref()
            .and_then(|t| t.get("language").or_else(|| t.get("LANGUAGE")))
            .map(|l| {
                let low = l.trim().to_ascii_lowercase();
                low == "eng" || low == "en" || low.starts_with("en-") || low == "english"
            })
            .unwrap_or(false)
    };
    let is_default = |s: &FfprobeStream| {
        s.disposition
            .as_ref()
            .and_then(|d| d.default)
            .unwrap_or(0)
            != 0
    };

    audio_streams
        .iter()
        .find(|(_, s)| is_default(s) && is_english(s))
        .or_else(|| audio_streams.iter().find(|(_, s)| is_english(s)))
        .or_else(|| audio_streams.iter().find(|(_, s)| is_default(s)))
        .or_else(|| audio_streams.first())
        .copied()
}

fn is_8bit_h264_pix_fmt(pix_fmt: &str) -> bool {
    let p = pix_fmt.trim().to_ascii_lowercase();
    p.is_empty() || matches!(p.as_str(), "yuv420p" | "yuvj420p" | "nv12")
}

fn choose_video_mode(codec_name: &str, pix_fmt: &str) -> VideoMode {
    let codec = codec_name.trim().to_ascii_lowercase();
    if codec == "h264" && is_8bit_h264_pix_fmt(pix_fmt) {
        return VideoMode::CopyH264;
    }
    if codec == "hevc" || codec == "h265" {
        // Apple Silicon & modern Intel Macs decode 8-bit & 10-bit HEVC in hardware via hvc1 fMP4 HLS
        return VideoMode::CopyHevc;
    }
    #[cfg(target_os = "macos")]
    {
        VideoMode::TranscodeVideoToolbox
    }
    #[cfg(not(target_os = "macos"))]
    {
        VideoMode::TranscodeLibx264
    }
}

fn choose_audio_mode(codec_name: &str, channels: u32) -> AudioMode {
    let codec = codec_name.trim().to_ascii_lowercase();
    if codec == "aac" && channels <= 2 {
        AudioMode::CopyAac
    } else {
        AudioMode::TranscodeAac
    }
}

fn build_fixed_segments(duration_secs: f64, seg_len: f64) -> Vec<SegmentSpec> {
    let mut out = Vec::new();
    let mut t = 0.0;
    let mut idx = 0usize;
    while t + 0.05 < duration_secs {
        let rem = duration_secs - t;
        let d = if rem < seg_len + 1.0 { rem } else { seg_len };
        out.push(SegmentSpec {
            index: idx,
            start_secs: t,
            duration_secs: d,
        });
        t += d;
        idx += 1;
        if idx > 10_000 {
            break;
        }
    }
    out
}

fn build_cues_segments(cue_times: &[f64], total_duration: f64, min_seg_secs: f64) -> Vec<SegmentSpec> {
    if cue_times.is_empty() || total_duration <= 0.5 {
        return Vec::new();
    }
    let mut starts: Vec<f64> = Vec::new();
    let first = cue_times[0].max(0.0);
    starts.push(first);
    let mut last = first;

    for &t in &cue_times[1..] {
        if t <= last || t + 0.25 >= total_duration {
            continue;
        }
        if t - last >= min_seg_secs {
            starts.push(t);
            last = t;
        }
    }

    let mut out = Vec::with_capacity(starts.len());
    for (idx, &start) in starts.iter().enumerate() {
        let end = starts
            .get(idx + 1)
            .copied()
            .unwrap_or(total_duration)
            .max(start + 0.1);
        out.push(SegmentSpec {
            index: idx,
            start_secs: start,
            duration_secs: end - start,
        });
    }
    out
}

// ── Lightweight Pure-Rust Matroska EBML SeekHead + Cues Parser ───────────────

#[derive(Debug, Default)]
struct MkvHeaderLocations {
    segment_data_offset: u64,
    timestamp_scale_ns: Option<u64>,
    cues_abs_offset: Option<u64>,
    secondary_seekhead_abs_offset: Option<u64>,
}

fn read_vint_id(buf: &[u8], pos: usize) -> Option<(u32, usize)> {
    let first = *buf.get(pos)?;
    if first == 0 {
        return None;
    }
    let len = first.leading_zeros() as usize + 1;
    if len > 4 || pos + len > buf.len() {
        return None;
    }
    let mut val = 0u32;
    for i in 0..len {
        val = (val << 8) | (buf[pos + i] as u32);
    }
    Some((val, pos + len))
}

fn read_vint_size(buf: &[u8], pos: usize) -> Option<(Option<u64>, usize)> {
    let first = *buf.get(pos)?;
    if first == 0 {
        return None;
    }
    let len = first.leading_zeros() as usize + 1;
    if len > 8 || pos + len > buf.len() {
        return None;
    }
    let mask = if len == 8 { 0u8 } else { (1u8 << (8 - len)) - 1 };
    let mut val = (first & mask) as u64;
    let mut all_ones = (first & mask) == mask;
    for i in 1..len {
        let b = buf[pos + i];
        if b != 0xFF {
            all_ones = false;
        }
        val = (val << 8) | (b as u64);
    }
    Some((if all_ones { None } else { Some(val) }, pos + len))
}

fn read_uint_be(buf: &[u8]) -> Option<u64> {
    if buf.is_empty() || buf.len() > 8 {
        return None;
    }
    let mut v = 0u64;
    for &b in buf {
        v = (v << 8) | (b as u64);
    }
    Some(v)
}

fn ebml_element_total_size(buf: &[u8]) -> Option<usize> {
    let (_, after_id) = read_vint_id(buf, 0)?;
    let (size_opt, data_start) = read_vint_size(buf, after_id)?;
    let size = size_opt?;
    data_start.checked_add(size as usize)
}

fn parse_mkv_header_locations(buf: &[u8]) -> Option<MkvHeaderLocations> {
    let mut pos = 0usize;
    let mut seg_data_offset: Option<u64> = None;

    // Scan top-level elements (EBML header -> Segment)
    while pos < buf.len() {
        let (id, after_id) = read_vint_id(buf, pos)?;
        let (size_opt, data_start) = read_vint_size(buf, after_id)?;
        if id == 0x18538067 {
            seg_data_offset = Some(data_start as u64);
            pos = data_start;
            break;
        }
        let size = size_opt? as usize;
        pos = data_start.checked_add(size)?;
    }

    let segment_data_offset = seg_data_offset?;
    let mut out = MkvHeaderLocations {
        segment_data_offset,
        ..Default::default()
    };

    // Scan Segment children available inside head_bytes
    while pos < buf.len() {
        let Some((id, after_id)) = read_vint_id(buf, pos) else {
            break;
        };
        let Some((size_opt, data_start)) = read_vint_size(buf, after_id) else {
            break;
        };
        let Some(size) = size_opt else {
            break;
        };
        let Some(end) = data_start.checked_add(size as usize) else {
            break;
        };
        if end > buf.len() {
            // Stop scanning once we hit the first element extending beyond our head slice (usually Cluster)
            break;
        }
        let slice = &buf[data_start..end];
        match id {
            0x114D9B74 => {
                // SeekHead
                parse_seekhead_entries(slice, segment_data_offset, &mut out);
            }
            0x1549A966 => {
                // Info -> look for TimestampScale (0x2AD7B1)
                if let Some(ts) = parse_info_timestamp_scale(slice) {
                    out.timestamp_scale_ns = Some(ts);
                }
            }
            0x1C53BB6B => {
                // Cues present right at the beginning of Segment
                out.cues_abs_offset = Some(pos as u64);
            }
            0x1F43B675 => {
                // Cluster reached; stop scanning
                break;
            }
            _ => {}
        }
        pos = end;
    }

    Some(out)
}

fn parse_seekhead_entries(
    buf: &[u8],
    segment_data_offset: u64,
    out: &mut MkvHeaderLocations,
) {
    let mut pos = 0usize;
    while pos < buf.len() {
        let Some((id, after_id)) = read_vint_id(buf, pos) else {
            break;
        };
        let Some((size_opt, data_start)) = read_vint_size(buf, after_id) else {
            break;
        };
        let Some(size) = size_opt else {
            break;
        };
        let Some(end) = data_start.checked_add(size as usize) else {
            break;
        };
        if end > buf.len() {
            break;
        }
        if id == 0x4DBB {
            // Seek entry
            if let Some((seek_id, seek_pos)) = parse_single_seek(&buf[data_start..end]) {
                if seek_id == 0x1C53BB6B && out.cues_abs_offset.is_none() {
                    out.cues_abs_offset = segment_data_offset.checked_add(seek_pos);
                } else if seek_id == 0x114D9B74 && out.secondary_seekhead_abs_offset.is_none() {
                    out.secondary_seekhead_abs_offset = segment_data_offset.checked_add(seek_pos);
                }
            }
        }
        pos = end;
    }
}

fn parse_seekhead_for_cues(buf: &[u8]) -> Option<u64> {
    let (id, after_id) = read_vint_id(buf, 0)?;
    if id != 0x114D9B74 {
        return None;
    }
    let (size_opt, data_start) = read_vint_size(buf, after_id)?;
    let size = size_opt? as usize;
    let end = data_start.checked_add(size)?.min(buf.len());
    let mut pos = data_start;
    while pos < end {
        let Some((eid, aid)) = read_vint_id(buf, pos) else {
            break;
        };
        let Some((sz, ds)) = read_vint_size(buf, aid) else {
            break;
        };
        let Some(sz) = sz else {
            break;
        };
        let Some(eend) = ds.checked_add(sz as usize) else {
            break;
        };
        if eend > end {
            break;
        }
        if eid == 0x4DBB {
            if let Some((seek_id, seek_pos)) = parse_single_seek(&buf[ds..eend]) {
                if seek_id == 0x1C53BB6B {
                    return Some(seek_pos);
                }
            }
        }
        pos = eend;
    }
    None
}

fn parse_single_seek(buf: &[u8]) -> Option<(u32, u64)> {
    let mut pos = 0usize;
    let mut seek_id: Option<u32> = None;
    let mut seek_pos: Option<u64> = None;
    while pos < buf.len() {
        let (id, after_id) = read_vint_id(buf, pos)?;
        let (size_opt, data_start) = read_vint_size(buf, after_id)?;
        let size = size_opt? as usize;
        let end = data_start.checked_add(size)?;
        if end > buf.len() {
            break;
        }
        match id {
            0x53AB => {
                // SeekID (binary big-endian element ID)
                if let Some(v) = read_uint_be(&buf[data_start..end]) {
                    seek_id = Some(v as u32);
                }
            }
            0x53AC => {
                // SeekPosition (relative to Segment payload)
                seek_pos = read_uint_be(&buf[data_start..end]);
            }
            _ => {}
        }
        pos = end;
    }
    Some((seek_id?, seek_pos?))
}

fn parse_info_timestamp_scale(buf: &[u8]) -> Option<u64> {
    let mut pos = 0usize;
    while pos < buf.len() {
        let (id, after_id) = read_vint_id(buf, pos)?;
        let (size_opt, data_start) = read_vint_size(buf, after_id)?;
        let size = size_opt? as usize;
        let end = data_start.checked_add(size)?;
        if end > buf.len() {
            break;
        }
        if id == 0x2AD7B1 {
            return read_uint_be(&buf[data_start..end]).filter(|&v| v > 0);
        }
        pos = end;
    }
    None
}

pub fn parse_mkv_cues_timestamps(buf: &[u8], timestamp_scale_ns: u64) -> Vec<f64> {
    let mut times = Vec::new();
    let Some((id, after_id)) = read_vint_id(buf, 0) else {
        return times;
    };
    if id != 0x1C53BB6B {
        return times;
    }
    let Some((size_opt, data_start)) = read_vint_size(buf, after_id) else {
        return times;
    };
    let end = size_opt
        .and_then(|s| data_start.checked_add(s as usize))
        .unwrap_or(buf.len())
        .min(buf.len());

    let scale = (timestamp_scale_ns as f64) / 1_000_000_000.0;
    let mut pos = data_start;
    while pos < end {
        let Some((cid, caid)) = read_vint_id(buf, pos) else {
            break;
        };
        let Some((csz_opt, cds)) = read_vint_size(buf, caid) else {
            break;
        };
        let Some(csz) = csz_opt else {
            break;
        };
        let Some(cend) = cds.checked_add(csz as usize) else {
            break;
        };
        if cend > end {
            break;
        }
        if cid == 0xBB {
            // CuePoint -> find CueTime (0xB3)
            let mut p = cds;
            while p < cend {
                let Some((fid, faid)) = read_vint_id(buf, p) else {
                    break;
                };
                let Some((fsz_opt, fds)) = read_vint_size(buf, faid) else {
                    break;
                };
                let Some(fsz) = fsz_opt else {
                    break;
                };
                let Some(fend) = fds.checked_add(fsz as usize) else {
                    break;
                };
                if fend > cend {
                    break;
                }
                if fid == 0xB3 {
                    if let Some(raw_t) = read_uint_be(&buf[fds..fend]) {
                        let secs = (raw_t as f64) * scale;
                        if secs.is_finite() && secs >= 0.0 {
                            times.push(secs);
                        }
                    }
                    break;
                }
                p = fend;
            }
        }
        pos = cend;
    }

    times.sort_by(|a, b| a.total_cmp(b));
    times.dedup_by(|a, b| (*a - *b).abs() < 0.001);
    times
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_byte_range_headers_correctly() {
        assert_eq!(parse_byte_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_byte_range("bytes=500-", 1000), Some((500, 999)));
        assert_eq!(parse_byte_range("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(parse_byte_range("bytes=0-5000", 1000), Some((0, 999)));
        assert_eq!(parse_byte_range("bytes=1000-1005", 1000), None);
        assert_eq!(parse_byte_range("bytes=50-10", 1000), None);
    }

    #[test]
    fn selects_optimal_video_and_audio_modes() {
        assert_eq!(choose_video_mode("h264", "yuv420p"), VideoMode::CopyH264);
        assert_eq!(choose_video_mode("hevc", "yuv420p10le"), VideoMode::CopyHevc);
        assert_eq!(choose_video_mode("h265", "yuv420p"), VideoMode::CopyHevc);
        // 10-bit H.264 (Hi10P) must transcode because WebKit doesn't decode it
        assert!(matches!(
            choose_video_mode("h264", "yuv420p10le"),
            VideoMode::TranscodeVideoToolbox | VideoMode::TranscodeLibx264
        ));
        assert!(matches!(
            choose_video_mode("vp9", "yuv420p"),
            VideoMode::TranscodeVideoToolbox | VideoMode::TranscodeLibx264
        ));
        assert_eq!(choose_audio_mode("aac", 2), AudioMode::CopyAac);
        assert_eq!(choose_audio_mode("ac3", 6), AudioMode::TranscodeAac);
        assert_eq!(choose_audio_mode("eac3", 6), AudioMode::TranscodeAac);
        assert_eq!(choose_audio_mode("dts", 6), AudioMode::TranscodeAac);
        assert_eq!(choose_audio_mode("opus", 2), AudioMode::TranscodeAac);
    }

    #[test]
    fn extracts_audio_and_text_subtitle_tracks_preserving_stream_ordinals() {
        let streams = vec![
            FfprobeStream {
                codec_type: Some("video".to_string()),
                codec_name: Some("hevc".to_string()),
                pix_fmt: Some("yuv420p10le".to_string()),
                channels: None,
                duration: None,
                disposition: None,
                tags: None,
            },
            FfprobeStream {
                codec_type: Some("audio".to_string()),
                codec_name: Some("eac3".to_string()),
                pix_fmt: None,
                channels: Some(6),
                duration: None,
                disposition: Some(FfprobeDisposition {
                    default: Some(1),
                    attached_pic: None,
                }),
                tags: Some(HashMap::from([
                    ("language".to_string(), "eng".to_string()),
                    ("title".to_string(), "English 5.1".to_string()),
                ])),
            },
            FfprobeStream {
                codec_type: Some("audio".to_string()),
                codec_name: Some("aac".to_string()),
                pix_fmt: None,
                channels: Some(2),
                duration: None,
                disposition: Some(FfprobeDisposition {
                    default: Some(0),
                    attached_pic: None,
                }),
                tags: Some(HashMap::from([
                    ("LANGUAGE".to_string(), "jpn".to_string()),
                    ("TITLE".to_string(), "Japanese Stereo".to_string()),
                ])),
            },
            // Subtitle 0 is bitmap PGS — should be excluded while preserving index 1 for subrip!
            FfprobeStream {
                codec_type: Some("subtitle".to_string()),
                codec_name: Some("hdmv_pgs_subtitle".to_string()),
                pix_fmt: None,
                channels: None,
                duration: None,
                disposition: None,
                tags: Some(HashMap::from([("language".to_string(), "eng".to_string())])),
            },
            FfprobeStream {
                codec_type: Some("subtitle".to_string()),
                codec_name: Some("subrip".to_string()),
                pix_fmt: None,
                channels: None,
                duration: None,
                disposition: Some(FfprobeDisposition {
                    default: Some(1),
                    attached_pic: None,
                }),
                tags: Some(HashMap::from([
                    ("language".to_string(), "eng".to_string()),
                    ("title".to_string(), "English SDH".to_string()),
                ])),
            },
            FfprobeStream {
                codec_type: Some("subtitle".to_string()),
                codec_name: Some("ass".to_string()),
                pix_fmt: None,
                channels: None,
                duration: None,
                disposition: None,
                tags: Some(HashMap::from([("language".to_string(), "spa".to_string())])),
            },
        ];

        let (audio, subs) = extract_track_lists(&streams);
        assert_eq!(audio.len(), 2);
        assert_eq!(audio[0].index, 0);
        assert_eq!(audio[0].language, "eng");
        assert_eq!(audio[0].channels, 6);
        assert!(audio[0].is_default);
        assert_eq!(audio[1].index, 1);
        assert_eq!(audio[1].language, "jpn");
        assert_eq!(audio[1].title, "Japanese Stereo");

        assert_eq!(subs.len(), 2);
        assert_eq!(subs[0].index, 1); // preserved ffmpeg 0:s:1 ordinal!
        assert_eq!(subs[0].codec, "subrip");
        assert_eq!(subs[0].title, "English SDH");
        assert_eq!(subs[1].index, 2);
        assert_eq!(subs[1].codec, "ass");
    }

    #[test]
    fn groups_cue_timestamps_into_exact_segments() {
        let cues = vec![0.0, 2.0, 4.1, 6.5, 10.4, 15.0, 20.0];
        let segs = build_cues_segments(&cues, 24.5, 4.0);
        assert_eq!(segs.len(), 5);
        assert!((segs[0].start_secs - 0.0).abs() < 1e-6);
        assert!((segs[0].duration_secs - 4.1).abs() < 1e-6);
        assert!((segs[1].start_secs - 4.1).abs() < 1e-6);
        assert!((segs[1].duration_secs - 6.3).abs() < 1e-6);
        assert!((segs[4].start_secs - 20.0).abs() < 1e-6);
        assert!((segs[4].duration_secs - 4.5).abs() < 1e-6);
    }

    #[test]
    fn extracts_cues_from_real_ffmpeg_mkv_when_available() {
        let Some(tools) = discover_media_tools() else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("wb-mkv-unit-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let mkv = dir.join("sample.mkv");
        let status = Command::new(&tools.ffmpeg)
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=duration=12:size=320x180:rate=24",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=12",
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-g",
                "48",
                "-keyint_min",
                "48",
                "-sc_threshold",
                "0",
                "-c:a",
                "ac3",
            ])
            .arg(&mkv)
            .status()
            .unwrap();
        assert!(status.success());

        let bytes = std::fs::read(&mkv).unwrap();
        let loc = parse_mkv_header_locations(&bytes[..bytes.len().min(65536)]).unwrap();
        let cues_off = loc.cues_abs_offset.expect("MKV should have Cues in SeekHead") as usize;
        let cues = parse_mkv_cues_timestamps(&bytes[cues_off..], loc.timestamp_scale_ns.unwrap_or(1_000_000));
        assert!(cues.len() >= 5, "Expected >=5 keyframes in 12s g=48 video, got {:?}", cues);
        assert!(cues[0] < 0.2);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn end_to_end_http_mkv_remux_serves_hls_vod_init_and_seeked_segments() {
        let Some(tools) = discover_media_tools() else {
            return;
        };
        let dir = std::env::temp_dir().join(format!("wb-mkv-e2e-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let mkv = dir.join("episode.mkv");
        let status = Command::new(&tools.ffmpeg)
            .args([
                "-y",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=duration=16:size=320x180:rate=24",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=16",
                "-c:v",
                "libx265",
                "-preset",
                "ultrafast",
                "-x265-params",
                "keyint=96:min-keyint=96",
                "-c:a",
                "ac3",
            ])
            .arg(&mkv)
            .status()
            .unwrap();
        assert!(status.success());
        let mkv_bytes = Arc::new(std::fs::read(&mkv).unwrap());

        // Spin up a tiny mock origin server supporting Range requests (simulating TorBox CDN)
        let origin_listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let origin_port = origin_listener.local_addr().unwrap().port();
        let origin_bytes = Arc::clone(&mkv_bytes);
        let origin_task = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = origin_listener.accept().await else {
                    break;
                };
                let data = Arc::clone(&origin_bytes);
                tokio::spawn(async move {
                    let mut r = BufReader::new(&mut sock);
                    let mut req_line = String::new();
                    if r.read_line(&mut req_line).await.unwrap_or(0) == 0 {
                        return;
                    }
                    let is_head = req_line.starts_with("HEAD ");
                    let mut range: Option<String> = None;
                    loop {
                        let mut l = String::new();
                        if r.read_line(&mut l).await.unwrap_or(0) == 0 || l == "\r\n" || l == "\n" {
                            break;
                        }
                        if let Some((k, v)) = l.split_once(':') {
                            if k.trim().eq_ignore_ascii_case("range") {
                                range = Some(v.trim().to_string());
                            }
                        }
                    }
                    let sock = r.into_inner();
                    let _ = write_bytes_response(
                        sock,
                        "video/x-matroska",
                        &data,
                        range.as_deref(),
                        is_head,
                    )
                    .await;
                });
            }
        });

        let client = reqwest::Client::builder().no_gzip().build().unwrap();
        let server = MediaRemuxServer::new(client.clone());
        let origin_url = format!("http://127.0.0.1:{origin_port}/Loki.S02E01.mkv");
        let master_url = server
            .create_session(
                "tab-e2e".to_string(),
                origin_url,
                Some("https://web.stremio.com/".to_string()),
                None,
                "Navigator-Test/1.0".to_string(),
            )
            .await
            .unwrap();

        let playlist_resp = client.get(&master_url).send().await.unwrap();
        assert!(playlist_resp.status().is_success());
        assert_eq!(
            playlist_resp
                .headers()
                .get("access-control-allow-origin")
                .and_then(|v| v.to_str().ok()),
            Some("*")
        );
        let m3u8 = playlist_resp.text().await.unwrap();
        assert!(m3u8.contains("#EXT-X-PLAYLIST-TYPE:VOD"), "got:\n{m3u8}");
        assert!(m3u8.contains("#EXT-X-MAP:URI=\"init.mp4\""), "got:\n{m3u8}");
        assert!(m3u8.contains("seg_0.m4s"), "got:\n{m3u8}");

        let base = master_url.trim_end_matches("master.m3u8");
        let init_bytes = client
            .get(format!("{base}init.mp4"))
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        assert!(init_bytes.len() > 256);

        let seg0_bytes = client
            .get(format!("{base}seg_0.m4s"))
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        assert!(seg0_bytes.len() > 1024);

        // Also test fetching a later segment (verifies continuous/seeked segment delivery)
        let last_seg = m3u8
            .lines()
            .rfind(|l| l.starts_with("seg_") && l.ends_with(".m4s"))
            .unwrap();
        let last_bytes = client
            .get(format!("{base}{last_seg}"))
            .send()
            .await
            .unwrap()
            .bytes()
            .await
            .unwrap();
        assert!(last_bytes.len() > 512);

        server.shutdown_all();
        origin_task.abort();
        let _ = std::fs::remove_dir_all(&dir);
    }
}
