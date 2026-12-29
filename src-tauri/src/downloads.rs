use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DownloadState {
    Downloading,
    Paused,
    Completed,
    Failed,
    Canceled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadItem {
    pub id: String,
    /// Private-window downloads stay in memory only and are never written to disk history.
    #[serde(default)]
    pub is_private: bool,
    pub url: String,
    pub filename: String,
    pub path: String,
    pub host: String,
    pub total_bytes: Option<u64>,
    pub downloaded_bytes: u64,
    pub speed_bps: f64,
    pub eta_seconds: Option<u64>,
    pub state: DownloadState,
    pub error: Option<String>,
    pub started_at: String,
    pub finished_at: Option<String>,
    #[serde(default)]
    pub accepts_ranges: bool,
    #[serde(default)]
    pub part_path: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadsSnapshot {
    pub items: Vec<DownloadItem>,
    pub active_count: usize,
    pub has_session_downloads: bool,
    pub download_dir: String,
    pub toast_auto_hide_secs: u32,
}

pub struct DownloadManager {
    pub items: Mutex<Vec<DownloadItem>>,
    pub cancel_flags: Mutex<HashMap<String, Arc<AtomicBool>>>,
    pub pause_flags: Mutex<HashMap<String, Arc<AtomicBool>>>,
    pub history_path: PathBuf,
    pub persist: bool,
    pub has_session_downloads: AtomicBool,
}

impl DownloadManager {
    pub fn new(data_dir: &Path) -> Self {
        Self::new_with_persistence(data_dir, true)
    }

    pub fn new_with_persistence(data_dir: &Path, persist: bool) -> Self {
        let history_path = data_dir.join("downloads-history.json");
        let mut items = if persist {
            load_history(&history_path)
        } else {
            Vec::new()
        };
        let mut modified = false;
        for item in &mut items {
            if item.state == DownloadState::Downloading {
                if item
                    .part_path
                    .as_deref()
                    .is_some_and(|p| Path::new(p).is_file())
                {
                    item.state = DownloadState::Paused;
                    item.error = None;
                } else {
                    item.state = DownloadState::Failed;
                    item.error = Some("Interrupted when app closed.".to_string());
                }
                item.speed_bps = 0.0;
                item.eta_seconds = None;
                modified = true;
            } else if item.state == DownloadState::Paused {
                if !item
                    .part_path
                    .as_deref()
                    .is_some_and(|p| Path::new(p).is_file())
                {
                    item.state = DownloadState::Failed;
                    item.error = Some("Partial file is no longer available.".to_string());
                    modified = true;
                }
            }
        }
        if persist && modified {
            save_history(&history_path, &items);
        }
        Self {
            items: Mutex::new(items),
            cancel_flags: Mutex::new(HashMap::new()),
            pause_flags: Mutex::new(HashMap::new()),
            history_path,
            persist,
            has_session_downloads: AtomicBool::new(false),
        }
    }

    pub fn snapshot(&self, download_dir: String, toast_auto_hide_secs: u32) -> DownloadsSnapshot {
        let items = self.items.lock().unwrap().clone();
        let active_count = items
            .iter()
            .filter(|i| matches!(i.state, DownloadState::Downloading | DownloadState::Paused))
            .count();
        DownloadsSnapshot {
            items,
            active_count,
            has_session_downloads: self.has_session_downloads.load(Ordering::SeqCst),
            download_dir,
            toast_auto_hide_secs,
        }
    }

    /// Drops private-window downloads once the last private window closes.
    pub fn purge_private(&self) {
        let snapshot = {
            let mut items = self.items.lock().unwrap();
            if !items.iter().any(|i| i.is_private) {
                return;
            }
            items.retain(|i| !i.is_private);
            items.clone()
        };
        if self.persist {
            save_history_async(self.history_path.clone(), snapshot);
        }
    }

    pub fn insert_item(&self, item: DownloadItem) -> Arc<AtomicBool> {
        self.has_session_downloads.store(true, Ordering::SeqCst);
        let cancel = Arc::new(AtomicBool::new(false));
        let pause = Arc::new(AtomicBool::new(false));
        {
            self.cancel_flags
                .lock()
                .unwrap()
                .insert(item.id.clone(), cancel.clone());
            self.pause_flags
                .lock()
                .unwrap()
                .insert(item.id.clone(), pause);
        }
        let snapshot = {
            let mut items = self.items.lock().unwrap();
            items.insert(0, item);
            if items.len() > 200 {
                items.truncate(200);
            }
            items.clone()
        };
        if self.persist {
            save_history_async(self.history_path.clone(), snapshot);
        }
        cancel
    }

    pub fn pause_flag_for(&self, id: &str) -> Arc<AtomicBool> {
        let mut flags = self.pause_flags.lock().unwrap();
        flags
            .entry(id.to_string())
            .or_insert_with(|| Arc::new(AtomicBool::new(false)))
            .clone()
    }

    pub fn request_pause(&self, id: &str) -> bool {
        if let Some(flag) = self.pause_flags.lock().unwrap().get(id) {
            flag.store(true, Ordering::SeqCst);
            return true;
        }
        false
    }

    pub fn mark_paused(&self, id: &str, downloaded: u64, total: Option<u64>) {
        self.cancel_flags.lock().unwrap().remove(id);
        self.pause_flags.lock().unwrap().remove(id);
        let snapshot = {
            let mut items = self.items.lock().unwrap();
            if let Some(item) = items.iter_mut().find(|i| i.id == id) {
                item.state = DownloadState::Paused;
                item.downloaded_bytes = downloaded;
                if total.is_some() {
                    item.total_bytes = total;
                }
                item.speed_bps = 0.0;
                item.eta_seconds = None;
                item.error = None;
            }
            items.clone()
        };
        if self.persist {
            save_history_async(self.history_path.clone(), snapshot);
        }
    }

    pub fn prepare_resume(&self, id: &str) -> Option<(DownloadItem, Arc<AtomicBool>, Arc<AtomicBool>)> {
        let cancel = Arc::new(AtomicBool::new(false));
        let pause = Arc::new(AtomicBool::new(false));
        let (item, snapshot) = {
            let mut items = self.items.lock().unwrap();
            let it = items.iter_mut().find(|i| i.id == id)?;
            let part_bytes = it
                .part_path
                .as_deref()
                .and_then(|p| std::fs::metadata(p).ok())
                .filter(|m| m.is_file())
                .map(|m| m.len());
            let can_resume = it.state == DownloadState::Paused
                || (it.state == DownloadState::Failed && part_bytes.is_some());
            if !can_resume {
                return None;
            }
            if let Some(len) = part_bytes {
                it.downloaded_bytes = len;
            }
            it.state = DownloadState::Downloading;
            it.error = None;
            it.speed_bps = 0.0;
            it.eta_seconds = None;
            let cloned = it.clone();
            (cloned, items.clone())
        };
        self.has_session_downloads.store(true, Ordering::SeqCst);
        self.cancel_flags
            .lock()
            .unwrap()
            .insert(id.to_string(), cancel.clone());
        self.pause_flags
            .lock()
            .unwrap()
            .insert(id.to_string(), pause.clone());
        if self.persist {
            save_history_async(self.history_path.clone(), snapshot);
        }
        Some((item, cancel, pause))
    }

    pub fn set_transfer_paths(&self, id: &str, part_path: Option<&Path>, accepts_ranges: bool) {
        let mut items = self.items.lock().unwrap();
        if let Some(item) = items.iter_mut().find(|i| i.id == id) {
            item.part_path = part_path.map(|p| p.to_string_lossy().to_string());
            item.accepts_ranges = accepts_ranges;
        }
    }

    pub fn update_progress(
        &self,
        id: &str,
        downloaded: u64,
        total: Option<u64>,
        speed_bps: f64,
        eta_seconds: Option<u64>,
        filename: Option<&str>,
    ) {
        let mut items = self.items.lock().unwrap();
        if let Some(item) = items.iter_mut().find(|i| i.id == id) {
            item.downloaded_bytes = downloaded;
            if total.is_some() {
                item.total_bytes = total;
            }
            item.speed_bps = speed_bps;
            item.eta_seconds = eta_seconds;
            if let Some(name) = filename {
                if !name.is_empty() {
                    item.filename = name.to_string();
                }
            }
        }
    }

    pub fn update_metadata(
        &self,
        id: &str,
        filename: Option<&str>,
        path: Option<&Path>,
        total_bytes: Option<u64>,
    ) {
        let mut items = self.items.lock().unwrap();
        if let Some(item) = items.iter_mut().find(|i| i.id == id) {
            if let Some(name) = filename {
                if !name.is_empty() {
                    item.filename = name.to_string();
                }
            }
            if let Some(p) = path {
                item.path = p.to_string_lossy().to_string();
            }
            if total_bytes.is_some() {
                item.total_bytes = total_bytes;
            }
        }
    }

    pub fn finish_item(
        &self,
        id: &str,
        state: DownloadState,
        final_path: Option<PathBuf>,
        final_bytes: Option<u64>,
        error: Option<String>,
    ) {
        self.cancel_flags.lock().unwrap().remove(id);
        self.pause_flags.lock().unwrap().remove(id);
        let snapshot = {
            let mut items = self.items.lock().unwrap();
            if let Some(item) = items.iter_mut().find(|i| i.id == id) {
                item.state = state;
                item.speed_bps = 0.0;
                item.eta_seconds = None;
                item.error = error;
                item.finished_at = Some(chrono::Utc::now().to_rfc3339());
                if matches!(state, DownloadState::Completed | DownloadState::Canceled) {
                    item.part_path = None;
                }
                if let Some(p) = final_path {
                    if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
                        item.filename = name.to_string();
                    }
                    item.path = p.to_string_lossy().to_string();
                }
                if let Some(bytes) = final_bytes {
                    item.downloaded_bytes = bytes;
                    if state == DownloadState::Completed {
                        item.total_bytes = Some(bytes);
                    }
                }
            }
            items.clone()
        };
        if self.persist {
            save_history_async(self.history_path.clone(), snapshot);
        }
    }

    pub fn cancel(&self, id: &str) -> bool {
        if let Some(flag) = self.cancel_flags.lock().unwrap().get(id) {
            flag.store(true, Ordering::SeqCst);
            return true;
        }
        // Handle canceling a Paused download directly (clean up .part file)
        let part_to_remove = {
            let mut items = self.items.lock().unwrap();
            if let Some(item) = items.iter_mut().find(|i| i.id == id) {
                if item.state == DownloadState::Paused {
                    item.state = DownloadState::Canceled;
                    item.speed_bps = 0.0;
                    item.eta_seconds = None;
                    item.finished_at = Some(chrono::Utc::now().to_rfc3339());
                    item.part_path.take()
                } else {
                    return false;
                }
            } else {
                return false;
            }
        };
        if let Some(pp) = part_to_remove {
            let _ = std::fs::remove_file(pp);
        }
        if self.persist {
            let snap = self.items.lock().unwrap().clone();
            save_history_async(self.history_path.clone(), snap);
        }
        true
    }

    pub fn remove_item(&self, id: &str) {
        let _ = self.cancel(id);
        let snapshot = {
            let mut items = self.items.lock().unwrap();
            items.retain(|i| i.id != id);
            items.clone()
        };
        if self.persist {
            save_history_async(self.history_path.clone(), snapshot);
        }
    }

    pub fn clear_completed(&self) {
        let snapshot = {
            let mut items = self.items.lock().unwrap();
            items.retain(|i| matches!(i.state, DownloadState::Downloading | DownloadState::Paused));
            items.clone()
        };
        if self.persist {
            save_history_async(self.history_path.clone(), snapshot);
        }
    }

    pub fn get_item(&self, id: &str) -> Option<DownloadItem> {
        self.items
            .lock()
            .unwrap()
            .iter()
            .find(|i| i.id == id)
            .cloned()
    }

    pub fn find_active_by_url(&self, url: &str) -> Option<String> {
        self.items
            .lock()
            .unwrap()
            .iter()
            .find(|i| i.state == DownloadState::Downloading && i.url == url)
            .map(|i| i.id.clone())
    }
}

fn load_history(path: &Path) -> Vec<DownloadItem> {
    let Ok(raw) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn save_history_async(path: PathBuf, items: Vec<DownloadItem>) {
    if let Ok(handle) = tokio::runtime::Handle::try_current() {
        handle.spawn_blocking(move || save_history(&path, &items));
    } else {
        save_history(&path, &items);
    }
}

fn save_history(path: &Path, items: &[DownloadItem]) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let persistable: Vec<&DownloadItem> = items.iter().filter(|i| !i.is_private).collect();
    if let Ok(json) = serde_json::to_vec(&persistable) {
        let tmp_name = format!(
            "{}.{}.tmp",
            path.file_name().and_then(|s| s.to_str()).unwrap_or("downloads.json"),
            std::process::id()
        );
        let tmp_path = path.with_file_name(tmp_name);
        if std::fs::write(&tmp_path, &json).is_ok() {
            let _ = std::fs::rename(&tmp_path, path);
        }
    }
}

pub fn default_system_downloads_dir() -> PathBuf {
    if let Ok(home) = std::env::var("HOME") {
        let candidate = PathBuf::from(home).join("Downloads");
        return candidate;
    }
    std::env::temp_dir()
}

pub fn effective_download_dir(configured: &str) -> PathBuf {
    let trimmed = configured.trim();
    if !trimmed.is_empty() {
        let p = PathBuf::from(trimmed);
        if p.is_absolute() {
            return p;
        }
    }
    default_system_downloads_dir()
}

pub fn sanitize_download_filename(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .filter(|c| !matches!(c, '/' | '\\' | '\0' | ':' | '*' | '?' | '"' | '<' | '>' | '|'))
        .take(180)
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        "download".to_string()
    } else {
        trimmed.to_string()
    }
}

pub fn filename_from_content_disposition(header_val: &str) -> Option<String> {
    for part in header_val.split(';') {
        let trimmed = part.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("filename*=") {
            let val = &trimmed[10..].trim();
            let decoded_raw = val
                .split("''")
                .nth(1)
                .unwrap_or(val)
                .trim_matches('"');
            let decoded = percent_encoding::percent_decode_str(decoded_raw)
                .decode_utf8_lossy()
                .to_string();
            let clean = sanitize_download_filename(&decoded);
            if clean != "download" {
                return Some(clean);
            }
        }
    }
    for part in header_val.split(';') {
        let trimmed = part.trim();
        let lower = trimmed.to_ascii_lowercase();
        if lower.starts_with("filename=") {
            let val = trimmed[9..].trim().trim_matches('"').trim_matches('\'');
            let clean = sanitize_download_filename(val);
            if clean != "download" {
                return Some(clean);
            }
        }
    }
    None
}

pub fn guess_filename_from_url(url: &Url, fallback_path: Option<&Path>) -> String {
    if let Some(p) = fallback_path {
        if let Some(name) = p.file_name().and_then(|s| s.to_str()) {
            let clean = sanitize_download_filename(name);
            if !clean.is_empty() && clean != "download" {
                return clean;
            }
        }
    }
    if let Some(segs) = url.path_segments() {
        if let Some(last) = segs.rev().find(|s| !s.is_empty()) {
            let decoded = percent_encoding::percent_decode_str(last)
                .decode_utf8_lossy()
                .to_string();
            let clean = sanitize_download_filename(&decoded);
            if !clean.is_empty() && clean != "download" {
                return clean;
            }
        }
    }
    "download".to_string()
}

pub fn extension_for_mime(mime: &str) -> Option<&'static str> {
    let base = mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    match base.as_str() {
        "image/jpeg" | "image/jpg" => Some("jpg"),
        "image/png" => Some("png"),
        "image/webp" => Some("webp"),
        "image/gif" => Some("gif"),
        "image/avif" => Some("avif"),
        "image/svg+xml" => Some("svg"),
        "image/bmp" => Some("bmp"),
        "image/x-icon" | "image/vnd.microsoft.icon" => Some("ico"),
        "image/heic" | "image/heif" => Some("heic"),
        "image/tiff" => Some("tiff"),
        "video/mp4" => Some("mp4"),
        "video/webm" => Some("webm"),
        "video/quicktime" => Some("mov"),
        "audio/mpeg" => Some("mp3"),
        "audio/mp4" => Some("m4a"),
        "audio/ogg" => Some("ogg"),
        "audio/wav" => Some("wav"),
        "application/pdf" => Some("pdf"),
        "application/zip" => Some("zip"),
        "application/json" => Some("json"),
        "text/plain" => Some("txt"),
        "text/html" => Some("html"),
        _ => None,
    }
}

pub fn ensure_filename_extension(
    filename: String,
    content_type: Option<&str>,
    url: Option<&Url>,
) -> String {
    if let Some(ext) = Path::new(&filename).extension().and_then(|s| s.to_str()) {
        if !ext.is_empty() && ext.len() <= 8 && ext.chars().all(|c| c.is_ascii_alphanumeric()) {
            return filename;
        }
    }

    let mut chosen: Option<String> = content_type
        .and_then(extension_for_mime)
        .map(|s| s.to_string());

    if chosen.is_none() {
        if let Some(u) = url {
            for (k, v) in u.query_pairs() {
                if k == "format" || k == "fm" {
                    let clean = v.trim().to_ascii_lowercase();
                    if (2..=6).contains(&clean.len())
                        && clean.chars().all(|c| c.is_ascii_alphanumeric())
                    {
                        chosen = Some(if clean == "jpeg" {
                            "jpg".to_string()
                        } else {
                            clean
                        });
                        break;
                    }
                }
            }
        }
    }

    match chosen {
        Some(ext) => format!("{filename}.{ext}"),
        None => filename,
    }
}

const MAX_DATA_URL_BYTES: usize = 200 * 1024 * 1024;

pub fn decode_data_url(raw: &str) -> Result<(Vec<u8>, Option<String>), String> {
    if !raw.starts_with("data:") {
        return Err("Not a data: URL.".to_string());
    }
    let after_scheme = &raw[5..];
    let (meta, payload) = after_scheme
        .split_once(',')
        .ok_or_else(|| "Malformed data: URL.".to_string())?;

    let mut is_base64 = false;
    let mut mime: Option<String> = None;
    for seg in meta.split(';') {
        let trimmed = seg.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.eq_ignore_ascii_case("base64") {
            is_base64 = true;
        } else if mime.is_none() && !trimmed.contains('=') {
            mime = Some(trimmed.to_ascii_lowercase());
        }
    }

    let bytes = if is_base64 {
        use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD, URL_SAFE};
        use base64::Engine as _;

        let compact: String = payload.chars().filter(|c| !c.is_ascii_whitespace()).collect();
        if compact.len() > MAX_DATA_URL_BYTES * 2 {
            return Err("Data URL exceeds maximum size limit.".to_string());
        }
        STANDARD
            .decode(&compact)
            .or_else(|_| URL_SAFE.decode(&compact))
            .or_else(|_| STANDARD_NO_PAD.decode(&compact))
            .map_err(|e| format!("Invalid base64 data URL: {e}"))?
    } else {
        percent_encoding::percent_decode_str(payload).collect()
    };

    if bytes.len() > MAX_DATA_URL_BYTES {
        return Err("Decoded file exceeds 200 MB limit.".to_string());
    }
    Ok((bytes, mime))
}

pub fn unique_destination_path(dir: &Path, filename: &str) -> PathBuf {
    let clean = sanitize_download_filename(filename);
    let candidate = dir.join(&clean);
    if !candidate.exists() {
        return candidate;
    }
    let path_ref = Path::new(&clean);
    let stem = path_ref
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(&clean);
    let ext = path_ref.extension().and_then(|s| s.to_str());
    for n in 1..1000 {
        let next_name = match ext {
            Some(e) if !e.is_empty() => format!("{stem} ({n}).{e}"),
            _ => format!("{stem} ({n})"),
        };
        let next_path = dir.join(next_name);
        if !next_path.exists() {
            return next_path;
        }
    }
    dir.join(format!("{stem}-{}", uuid::Uuid::new_v4().simple()))
}

pub fn reveal_file_in_file_manager(path: &Path) -> Result<(), String> {
    if !path.exists() {
        if let Some(parent) = path.parent() {
            return crate::bridge::reveal_path_in_file_manager(parent);
        }
        return Err("Downloaded file no longer exists.".to_string());
    }
    #[cfg(target_os = "macos")]
    std::process::Command::new("open")
        .arg("-R")
        .arg(path)
        .spawn()
        .map_err(|e| e.to_string())?;
    #[cfg(not(target_os = "macos"))]
    if let Some(parent) = path.parent() {
        return crate::bridge::reveal_path_in_file_manager(parent);
    }
    Ok(())
}

pub fn open_downloaded_file(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err("Downloaded file no longer exists.".to_string());
    }
    #[cfg(target_os = "macos")]
    std::process::Command::new("open")
        .arg(path)
        .spawn()
        .map_err(|e| e.to_string())?;
    #[cfg(target_os = "linux")]
    std::process::Command::new("xdg-open")
        .arg(path)
        .spawn()
        .map_err(|e| e.to_string())?;
    #[cfg(target_os = "windows")]
    std::process::Command::new("cmd")
        .args(["/C", "start", "", &path.to_string_lossy()])
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_disposition_and_filename_helpers() {
        assert_eq!(
            filename_from_content_disposition("attachment; filename=\"report 2026.pdf\""),
            Some("report 2026.pdf".to_string())
        );
        assert_eq!(
            filename_from_content_disposition("attachment; filename*=UTF-8''my%20clip.mp4"),
            Some("my clip.mp4".to_string())
        );
        let u = Url::parse("https://cdn.example.com/files/archive%20v2.zip?token=1").unwrap();
        assert_eq!(guess_filename_from_url(&u, None), "archive v2.zip");
        assert_eq!(sanitize_download_filename("../../etc/passwd"), "etcpasswd");
    }

    #[test]
    fn unique_destination_avoids_overwrite() {
        let dir = std::env::temp_dir().join(format!("bm-dl-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = unique_destination_path(&dir, "photo.png");
        assert_eq!(first.file_name().unwrap().to_str().unwrap(), "photo.png");
        std::fs::write(&first, b"abc").unwrap();

        let second = unique_destination_path(&dir, "photo.png");
        assert_eq!(
            second.file_name().unwrap().to_str().unwrap(),
            "photo (1).png"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn private_downloads_are_never_persisted_and_can_be_purged() {
        let dir = std::env::temp_dir().join(format!("wb-dl-priv-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mgr = DownloadManager::new_with_persistence(&dir, true);
        let item = |id: &str, is_private: bool| DownloadItem {
            id: id.to_string(),
            is_private,
            url: format!("https://example.com/{id}"),
            filename: format!("{id}.bin"),
            path: format!("/tmp/{id}.bin"),
            host: "example.com".to_string(),
            total_bytes: Some(1),
            downloaded_bytes: 1,
            speed_bps: 0.0,
            eta_seconds: None,
            state: DownloadState::Completed,
            error: None,
            started_at: chrono::Utc::now().to_rfc3339(),
            finished_at: None,
            accepts_ranges: false,
            part_path: None,
        };
        mgr.insert_item(item("public-dl", false));
        mgr.insert_item(item("private-dl", true));

        let raw = std::fs::read_to_string(&mgr.history_path).unwrap();
        assert!(raw.contains("public-dl"));
        assert!(!raw.contains("private-dl"), "private download leaked to disk history");

        mgr.purge_private();
        let items = mgr.items.lock().unwrap().clone();
        assert!(items.iter().all(|i| !i.is_private));
        assert!(items.iter().any(|i| i.id == "public-dl"));
        let after = std::fs::read_to_string(&mgr.history_path).unwrap();
        assert!(after.contains("public-dl"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mime_extension_and_data_url_helpers() {
        assert_eq!(
            ensure_filename_extension(
                "already.webp".to_string(),
                Some("image/jpeg; charset=utf-8"),
                None,
            ),
            "already.webp"
        );
        assert_eq!(
            ensure_filename_extension(
                "photo".to_string(),
                Some("image/jpeg; charset=utf-8"),
                None,
            ),
            "photo.jpg"
        );
        let x_img = Url::parse("https://pbs.twimg.com/media/AbCdEfG?format=jpg&name=large").unwrap();
        assert_eq!(
            ensure_filename_extension("AbCdEfG".to_string(), None, Some(&x_img)),
            "AbCdEfG.jpg"
        );

        let (png_bytes, png_mime) = decode_data_url("data:image/png;base64,iVBORw0KGgo=").unwrap();
        assert_eq!(png_mime.as_deref(), Some("image/png"));
        assert_eq!(png_bytes, vec![0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

        let (txt_bytes, txt_mime) = decode_data_url("data:text/plain,hello%20world").unwrap();
        assert_eq!(txt_mime.as_deref(), Some("text/plain"));
        assert_eq!(txt_bytes, b"hello world");
    }

    #[test]
    fn prepare_resume_supports_paused_and_failed_with_part_file() {
        let dir = std::env::temp_dir().join(format!("wb-dl-resume-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let part_file = dir.join("movie.mp4.part");
        std::fs::write(&part_file, vec![0u8; 4096]).unwrap();

        let make_item = |id: &str, state: DownloadState, part_path: Option<String>| DownloadItem {
            id: id.to_string(),
            is_private: false,
            url: format!("https://example.com/{id}.mp4"),
            filename: format!("{id}.mp4"),
            path: dir.join(format!("{id}.mp4")).to_string_lossy().to_string(),
            host: "example.com".to_string(),
            total_bytes: Some(16_384),
            downloaded_bytes: 512,
            speed_bps: 0.0,
            eta_seconds: None,
            state,
            error: if state == DownloadState::Failed {
                Some("Network error: reset".to_string())
            } else {
                None
            },
            started_at: chrono::Utc::now().to_rfc3339(),
            finished_at: None,
            accepts_ranges: part_path.is_some(),
            part_path,
        };

        let mgr = DownloadManager::new_with_persistence(&dir, false);
        mgr.insert_item(make_item("paused-ok", DownloadState::Paused, Some(part_file.to_string_lossy().to_string())));
        mgr.insert_item(make_item("failed-with-part", DownloadState::Failed, Some(part_file.to_string_lossy().to_string())));
        mgr.insert_item(make_item("failed-no-part", DownloadState::Failed, None));

        let (paused_res, _, _) = mgr.prepare_resume("paused-ok").expect("paused item should resume");
        assert_eq!(paused_res.state, DownloadState::Downloading);
        assert_eq!(paused_res.downloaded_bytes, 4096);

        let (failed_res, _, _) = mgr.prepare_resume("failed-with-part").expect("failed item with .part should resume");
        assert_eq!(failed_res.state, DownloadState::Downloading);
        assert_eq!(failed_res.downloaded_bytes, 4096);
        assert!(failed_res.error.is_none());

        assert!(mgr.prepare_resume("failed-no-part").is_none());

        // Verify persisted interrupted Downloading with .part file reloads as Paused.
        let pdir = std::env::temp_dir().join(format!("wb-dl-reload-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&pdir).unwrap();
        let ppart = pdir.join("archive.zip.part");
        std::fs::write(&ppart, b"partial").unwrap();
        let initial = vec![make_item("interrupted", DownloadState::Downloading, Some(ppart.to_string_lossy().to_string()))];
        save_history(&pdir.join("downloads-history.json"), &initial);
        let reloaded = DownloadManager::new_with_persistence(&pdir, true);
        let list = reloaded.items.lock().unwrap();
        assert_eq!(list[0].state, DownloadState::Paused);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&pdir);
    }
}
