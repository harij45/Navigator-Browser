use crate::state::{BrowserTab, SplitGroup};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
#[cfg(not(target_os = "macos"))]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::Duration;
use url::Url;

#[cfg(not(target_os = "macos"))]
const MAX_HISTORY_ENTRIES: usize = 5000;

fn unique_tmp_path(path: &Path) -> PathBuf {
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("data.json");
    let unique = format!(".{file_name}.{}.tmp", uuid::Uuid::new_v4().simple());
    match path.parent() {
        Some(parent) => parent.join(unique),
        None => PathBuf::from(unique),
    }
}

fn write_json_bytes_atomic(path: &Path, json: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = unique_tmp_path(path);
    if std::fs::write(&tmp, json).is_ok() {
        if std::fs::rename(&tmp, path).is_ok() {
            return Ok(());
        }
        let _ = std::fs::remove_file(&tmp);
    }
    std::fs::write(path, json).map_err(|e| e.to_string())
}

fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let json = serde_json::to_string_pretty(value).map_err(|e| e.to_string())?;
    write_json_bytes_atomic(path, &json)
}

#[cfg(not(target_os = "macos"))]
fn write_json_atomic_compact<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let json = serde_json::to_string(value).map_err(|e| e.to_string())?;
    write_json_bytes_atomic(path, &json)
}

pub fn normalize_bookmark_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Ok(mut parsed) = Url::parse(trimmed) {
        if parsed.path() == "/" && parsed.query().is_none() && parsed.fragment().is_none() {
            let s = parsed.as_str();
            return s.strip_suffix('/').unwrap_or(s).to_string();
        }
        if parsed.host_str().is_some() {
            let _ = parsed.set_host(parsed.host_str().map(|h| h.to_ascii_lowercase()).as_deref());
        }
        return parsed.to_string();
    }
    trimmed.trim_end_matches('/').to_string()
}

pub fn normalize_origin(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Ok(parsed) = Url::parse(trimmed) {
        if matches!(parsed.scheme(), "http" | "https") {
            let origin = parsed.origin().ascii_serialization();
            if origin != "null" {
                return origin.to_ascii_lowercase();
            }
        }
    }
    trimmed.to_ascii_lowercase()
}

// ── History ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: String,
    pub url: String,
    pub title: String,
    pub favicon: Option<String>,
    pub visited_at: String,
    pub visit_count: u32,
}

pub fn history_clear_cutoff_utc(range: Option<&str>) -> Option<chrono::DateTime<chrono::Utc>> {
    use chrono::{Local, TimeZone, Utc};
    match range.unwrap_or("all") {
        "hour" => Some(Utc::now() - chrono::Duration::hours(1)),
        "today" => {
            let today = Local::now().date_naive();
            let naive = today.and_hms_opt(0, 0, 0)?;
            Local
                .from_local_datetime(&naive)
                .earliest()
                .map(|dt| dt.with_timezone(&Utc))
                .or_else(|| Some(Utc::now() - chrono::Duration::days(1)))
        }
        "today_and_yesterday" => {
            let yesterday = Local::now().date_naive() - chrono::Duration::days(1);
            let naive = yesterday.and_hms_opt(0, 0, 0)?;
            Local
                .from_local_datetime(&naive)
                .earliest()
                .map(|dt| dt.with_timezone(&Utc))
                .or_else(|| Some(Utc::now() - chrono::Duration::days(2)))
        }
        "day" => Some(Utc::now() - chrono::Duration::days(1)),
        "week" => Some(Utc::now() - chrono::Duration::days(7)),
        _ => None,
    }
}

#[cfg(target_os = "macos")]
pub struct HistoryStore {
    inner: crate::history_db::SqliteHistoryStore,
}

#[cfg(target_os = "macos")]
impl HistoryStore {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            inner: crate::history_db::SqliteHistoryStore::new(data_dir),
        }
    }

    pub fn flush_now(&self) {
        self.inner.flush_now();
    }

    pub fn record_visit(&self, raw_url: &str, raw_title: &str, favicon: Option<String>) -> bool {
        self.inner.record_visit(raw_url, raw_title, favicon)
    }

    pub fn record_visit_for_tab(
        &self,
        tab_id: Option<&str>,
        raw_url: &str,
        raw_title: &str,
        favicon: Option<String>,
    ) -> bool {
        self.inner
            .record_visit_for_tab(tab_id, raw_url, raw_title, favicon)
    }

    pub fn all_entries(&self) -> Vec<HistoryEntry> {
        self.inner.all_entries()
    }

    pub fn query(&self, search: Option<&str>, limit: usize) -> Vec<HistoryEntry> {
        self.inner.query(search, limit)
    }

    pub fn query_page(
        &self,
        search: Option<&str>,
        domain: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> (Vec<HistoryEntry>, usize) {
        self.inner.query_page(search, domain, offset, limit)
    }

    pub fn export_entries(&self, search: Option<&str>, domain: Option<&str>) -> Vec<HistoryEntry> {
        self.inner.export_entries(search, domain)
    }

    pub fn delete(&self, id: &str) -> bool {
        self.inner.delete(id)
    }

    pub fn delete_many(&self, ids: &[String]) -> Vec<HistoryEntry> {
        self.inner.delete_many(ids)
    }

    pub fn delete_domain(&self, domain: &str) -> usize {
        self.inner.delete_domain(domain)
    }

    pub fn delete_domain_returning(&self, domain: &str) -> Vec<HistoryEntry> {
        self.inner.delete_domain_returning(domain)
    }

    pub fn restore_entries(&self, entries: &[HistoryEntry]) -> usize {
        self.inner.restore_entries(entries)
    }

    pub fn clear(&self, range: Option<&str>) {
        self.inner.clear(range);
    }

    pub fn import_entries(&self, items: Vec<(String, String, u32, String)>) -> usize {
        self.inner.import_entries(items)
    }
}

#[cfg(not(target_os = "macos"))]
struct HistoryStoreInner {
    path: PathBuf,
    entries: RwLock<Vec<HistoryEntry>>,
    dirty: AtomicBool,
    shutdown: AtomicBool,
    notify_lock: Mutex<()>,
    notify_cv: Condvar,
}

#[cfg(not(target_os = "macos"))]
impl HistoryStoreInner {
    fn flush_if_dirty(&self) {
        if !self.dirty.swap(false, Ordering::AcqRel) {
            return;
        }
        let snapshot = self.entries.read().unwrap().clone();
        let _ = write_json_atomic_compact(&self.path, &snapshot);
    }
}

#[cfg(not(target_os = "macos"))]
pub struct HistoryStore {
    inner: Arc<HistoryStoreInner>,
}

#[cfg(not(target_os = "macos"))]
impl Drop for HistoryStore {
    fn drop(&mut self) {
        self.inner.shutdown.store(true, Ordering::Release);
        {
            let _g = self.inner.notify_lock.lock().unwrap();
            self.inner.notify_cv.notify_all();
        }
        self.inner.flush_if_dirty();
    }
}

#[cfg(not(target_os = "macos"))]
impl HistoryStore {
    pub fn new(data_dir: &Path) -> Self {
        let path = data_dir.join("history.json");
        let loaded = std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<HistoryEntry>>(&raw).ok())
            .unwrap_or_default();
        let inner = Arc::new(HistoryStoreInner {
            path,
            entries: RwLock::new(loaded),
            dirty: AtomicBool::new(false),
            shutdown: AtomicBool::new(false),
            notify_lock: Mutex::new(()),
            notify_cv: Condvar::new(),
        });
        let bg = Arc::clone(&inner);
        let _ = std::thread::Builder::new()
            .name("wb-history-flush".to_string())
            .spawn(move || {
                let mut guard = bg.notify_lock.lock().unwrap();
                loop {
                    while !bg.dirty.load(Ordering::Acquire) && !bg.shutdown.load(Ordering::Acquire) {
                        guard = bg.notify_cv.wait(guard).unwrap();
                    }
                    if bg.shutdown.load(Ordering::Acquire) {
                        drop(guard);
                        bg.flush_if_dirty();
                        break;
                    }
                    // Coalesce rapid navigation/title/favicon updates for 600ms
                    let (g, _) = bg
                        .notify_cv
                        .wait_timeout(guard, Duration::from_millis(600))
                        .unwrap();
                    guard = g;
                    drop(guard);
                    bg.flush_if_dirty();
                    guard = bg.notify_lock.lock().unwrap();
                }
            });
        Self { inner }
    }

    pub fn flush_now(&self) {
        self.inner.flush_if_dirty();
    }

    pub fn record_visit(&self, raw_url: &str, raw_title: &str, favicon: Option<String>) -> bool {
        self.record_visit_for_tab(None, raw_url, raw_title, favicon)
    }

    pub fn record_visit_for_tab(
        &self,
        _tab_id: Option<&str>,
        raw_url: &str,
        raw_title: &str,
        favicon: Option<String>,
    ) -> bool {
        let Ok(parsed) = Url::parse(raw_url.trim()) else {
            return false;
        };
        if !matches!(parsed.scheme(), "http" | "https") {
            return false;
        }
        let clean_url = parsed.to_string();
        let clean_title = {
            let t = raw_title.trim();
            if t.is_empty() {
                parsed
                    .host_str()
                    .map(|h| h.strip_prefix("www.").unwrap_or(h).to_string())
                    .unwrap_or_else(|| clean_url.clone())
            } else {
                t.chars().take(240).collect()
            }
        };
        let now = chrono::Utc::now();
        let now_rfc = now.to_rfc3339();

        {
            let mut entries = self.inner.entries.write().unwrap();

            // Coalesce rapid updates to the top entry (e.g. title/favicon arriving shortly after load)
            if let Some(first) = entries.first_mut() {
                if first.url == clean_url {
                    let recent = chrono::DateTime::parse_from_rfc3339(&first.visited_at)
                        .map(|dt| (now - dt.with_timezone(&chrono::Utc)).num_seconds().abs() < 120)
                        .unwrap_or(false);
                    if recent {
                        let mut updated = false;
                        if first.title != clean_title && !clean_title.is_empty() {
                            first.title = clean_title;
                            updated = true;
                        }
                        if favicon.is_some() && first.favicon != favicon {
                            first.favicon = favicon;
                            updated = true;
                        }
                        if !updated {
                            return false;
                        }
                        first.visited_at = now_rfc;
                    } else {
                        let prev_count = entries
                            .iter()
                            .filter(|e| e.url == clean_url)
                            .map(|e| e.visit_count)
                            .max()
                            .unwrap_or(0);
                        entries.insert(
                            0,
                            HistoryEntry {
                                id: uuid::Uuid::new_v4().to_string(),
                                url: clean_url,
                                title: clean_title,
                                favicon,
                                visited_at: now_rfc,
                                visit_count: prev_count.saturating_add(1),
                            },
                        );
                        if entries.len() > MAX_HISTORY_ENTRIES {
                            entries.truncate(MAX_HISTORY_ENTRIES);
                        }
                    }
                } else {
                    let prev_count = entries
                        .iter()
                        .filter(|e| e.url == clean_url)
                        .map(|e| e.visit_count)
                        .max()
                        .unwrap_or(0);
                    entries.insert(
                        0,
                        HistoryEntry {
                            id: uuid::Uuid::new_v4().to_string(),
                            url: clean_url,
                            title: clean_title,
                            favicon,
                            visited_at: now_rfc,
                            visit_count: prev_count.saturating_add(1),
                        },
                    );
                    if entries.len() > MAX_HISTORY_ENTRIES {
                        entries.truncate(MAX_HISTORY_ENTRIES);
                    }
                }
            } else {
                entries.push(HistoryEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    url: clean_url,
                    title: clean_title,
                    favicon,
                    visited_at: now_rfc,
                    visit_count: 1,
                });
            }
        }

        self.inner.dirty.store(true, Ordering::Release);
        {
            let _g = self.inner.notify_lock.lock().unwrap();
            self.inner.notify_cv.notify_one();
        }
        true
    }

    pub fn all_entries(&self) -> Vec<HistoryEntry> {
        self.inner.entries.read().unwrap().clone()
    }

    pub fn query(&self, search: Option<&str>, limit: usize) -> Vec<HistoryEntry> {
        self.query_page(search, None, 0, limit).0
    }

    pub fn export_entries(&self, search: Option<&str>, domain: Option<&str>) -> Vec<HistoryEntry> {
        self.query_page(search, domain, 0, MAX_HISTORY_ENTRIES).0
    }

    pub fn query_page(
        &self,
        search: Option<&str>,
        domain: Option<&str>,
        offset: usize,
        limit: usize,
    ) -> (Vec<HistoryEntry>, usize) {
        let q = search.unwrap_or("").trim().to_ascii_lowercase();
        let dom = domain
            .unwrap_or("")
            .trim()
            .trim_start_matches('.')
            .to_ascii_lowercase();
        let cap = limit.clamp(1, MAX_HISTORY_ENTRIES);
        let entries = self.inner.entries.read().unwrap();
        let matched: Vec<HistoryEntry> = entries
            .iter()
            .filter(|e| {
                let q_ok = q.is_empty()
                    || e.title.to_ascii_lowercase().contains(&q)
                    || e.url.to_ascii_lowercase().contains(&q);
                let d_ok = dom.is_empty()
                    || Url::parse(&e.url)
                        .ok()
                        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                        .is_some_and(|h| h == dom || h.ends_with(&format!(".{dom}")));
                q_ok && d_ok
            })
            .cloned()
            .collect();
        let total = matched.len();
        let page = matched.into_iter().skip(offset).take(cap).collect();
        (page, total)
    }

    pub fn delete(&self, id: &str) -> bool {
        !self.delete_many(&[id.to_string()]).is_empty()
    }

    pub fn delete_many(&self, ids: &[String]) -> Vec<HistoryEntry> {
        if ids.is_empty() {
            return Vec::new();
        }
        let id_set: std::collections::HashSet<&str> = ids.iter().map(|s| s.trim()).collect();
        let removed = {
            let mut entries = self.inner.entries.write().unwrap();
            let mut deleted = Vec::new();
            let mut kept = Vec::with_capacity(entries.len());
            for e in entries.drain(..) {
                if id_set.contains(e.id.as_str()) {
                    deleted.push(e);
                } else {
                    kept.push(e);
                }
            }
            *entries = kept;
            deleted
        };
        if !removed.is_empty() {
            self.inner.dirty.store(true, Ordering::Release);
            self.flush_now();
        }
        removed
    }

    pub fn delete_domain(&self, domain: &str) -> usize {
        self.delete_domain_returning(domain).len()
    }

    pub fn delete_domain_returning(&self, domain: &str) -> Vec<HistoryEntry> {
        let target = domain.trim().trim_start_matches('.').to_ascii_lowercase();
        if target.is_empty() {
            return Vec::new();
        }
        let removed = {
            let mut entries = self.inner.entries.write().unwrap();
            let mut deleted = Vec::new();
            let mut kept = Vec::with_capacity(entries.len());
            for e in entries.drain(..) {
                let matches = Url::parse(&e.url)
                    .ok()
                    .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                    .is_some_and(|h| h == target || h.ends_with(&format!(".{target}")));
                if matches {
                    deleted.push(e);
                } else {
                    kept.push(e);
                }
            }
            *entries = kept;
            deleted
        };
        if !removed.is_empty() {
            self.inner.dirty.store(true, Ordering::Release);
            self.flush_now();
        }
        removed
    }

    pub fn restore_entries(&self, restored_items: &[HistoryEntry]) -> usize {
        if restored_items.is_empty() {
            return 0;
        }
        let mut count = 0usize;
        {
            let mut entries = self.inner.entries.write().unwrap();
            let mut existing: std::collections::HashSet<String> =
                entries.iter().map(|e| e.id.clone()).collect();
            for item in restored_items {
                if existing.insert(item.id.clone()) {
                    entries.push(item.clone());
                    count += 1;
                }
            }
            entries.sort_by(|a, b| b.visited_at.cmp(&a.visited_at));
        }
        if count > 0 {
            self.inner.dirty.store(true, Ordering::Release);
            self.flush_now();
        }
        count
    }

    pub fn clear(&self, range: Option<&str>) {
        let cutoff = history_clear_cutoff_utc(range);
        {
            let mut entries = self.inner.entries.write().unwrap();
            if let Some(since) = cutoff {
                entries.retain(|e| {
                    chrono::DateTime::parse_from_rfc3339(&e.visited_at)
                        .map(|dt| dt.with_timezone(&chrono::Utc) < since)
                        .unwrap_or(false)
                });
            } else {
                entries.clear();
            }
        }
        self.inner.dirty.store(true, Ordering::Release);
        self.flush_now();
    }

    /// Bulk-imports history entries `(url, title, visit_count, visited_at_rfc3339)`.
    pub fn import_entries(&self, items: Vec<(String, String, u32, String)>) -> usize {
        if items.is_empty() {
            return 0;
        }
        let mut added = 0usize;
        {
            let mut entries = self.inner.entries.write().unwrap();
            let mut existing: std::collections::HashSet<String> =
                entries.iter().map(|e| normalize_bookmark_url(&e.url)).collect();
            for (raw_url, raw_title, visit_count, visited_at) in items {
                let Ok(parsed) = Url::parse(raw_url.trim()) else {
                    continue;
                };
                if !matches!(parsed.scheme(), "http" | "https") {
                    continue;
                }
                let clean_url = parsed.to_string();
                let norm = normalize_bookmark_url(&clean_url);
                if !existing.insert(norm) {
                    continue;
                }
                let clean_title = {
                    let t = raw_title.trim();
                    if t.is_empty() {
                        parsed
                            .host_str()
                            .map(|h| h.strip_prefix("www.").unwrap_or(h).to_string())
                            .unwrap_or_else(|| clean_url.clone())
                    } else {
                        t.chars().take(240).collect()
                    }
                };
                let ts = if chrono::DateTime::parse_from_rfc3339(&visited_at).is_ok() {
                    visited_at
                } else {
                    chrono::Utc::now().to_rfc3339()
                };
                entries.push(HistoryEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    url: clean_url,
                    title: clean_title,
                    favicon: None,
                    visited_at: ts,
                    visit_count: visit_count.max(1),
                });
                added += 1;
            }
            if added > 0 {
                entries.sort_by(|a, b| b.visited_at.cmp(&a.visited_at));
                if entries.len() > MAX_HISTORY_ENTRIES {
                    entries.truncate(MAX_HISTORY_ENTRIES);
                }
            }
        }
        if added > 0 {
            self.inner.dirty.store(true, Ordering::Release);
            self.flush_now();
        }
        added
    }
}

// ── Bookmarks ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct BookmarkEntry {
    pub id: String,
    pub url: String,
    pub title: String,
    pub favicon: Option<String>,
    pub folder: String,
    pub created_at: String,
}

pub fn normalize_bookmark_folder(raw: &str) -> String {
    let parts: Vec<String> = raw
        .split('/')
        .map(|seg| seg.trim().chars().take(48).collect::<String>())
        .filter(|seg| !seg.is_empty())
        .take(4)
        .collect();
    if parts.is_empty() {
        "Bookmarks".to_string()
    } else {
        parts.join("/")
    }
}

pub struct BookmarkStore {
    path: PathBuf,
    folders_path: PathBuf,
    entries: RwLock<Vec<BookmarkEntry>>,
    folders: RwLock<Vec<String>>,
}

impl BookmarkStore {
    pub fn new(data_dir: &Path) -> Self {
        let path = data_dir.join("bookmarks.json");
        let folders_path = data_dir.join("bookmark_folders.json");
        let loaded = std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<BookmarkEntry>>(&raw).ok())
            .unwrap_or_default();
        let mut loaded_folders = std::fs::read_to_string(&folders_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<String>>(&raw).ok())
            .unwrap_or_default();
        loaded_folders = Self::merge_folder_list(&loaded_folders, &loaded);
        Self {
            path,
            folders_path,
            entries: RwLock::new(loaded),
            folders: RwLock::new(loaded_folders),
        }
    }

    fn merge_folder_list(explicit: &[String], entries: &[BookmarkEntry]) -> Vec<String> {
        let mut set = std::collections::BTreeSet::new();
        set.insert("Bookmarks".to_string());
        for f in explicit {
            let norm = normalize_bookmark_folder(f);
            Self::insert_folder_with_parents(&mut set, &norm);
        }
        for e in entries {
            let norm = normalize_bookmark_folder(&e.folder);
            Self::insert_folder_with_parents(&mut set, &norm);
        }
        let mut out: Vec<String> = Vec::with_capacity(set.len());
        out.push("Bookmarks".to_string());
        for f in set {
            if f != "Bookmarks" {
                out.push(f);
            }
        }
        out
    }

    fn insert_folder_with_parents(set: &mut std::collections::BTreeSet<String>, folder: &str) {
        let mut prefix = String::new();
        for seg in folder.split('/') {
            let s = seg.trim();
            if s.is_empty() {
                continue;
            }
            if !prefix.is_empty() {
                prefix.push('/');
            }
            prefix.push_str(s);
            set.insert(prefix.clone());
        }
    }

    pub fn list_folders(&self) -> Vec<String> {
        let explicit = self.folders.read().unwrap().clone();
        let entries = self.entries.read().unwrap().clone();
        Self::merge_folder_list(&explicit, &entries)
    }

    pub fn folder_for_url(&self, raw_url: &str) -> Option<String> {
        let target = normalize_bookmark_url(raw_url);
        if target.is_empty() {
            return None;
        }
        let entries = self.entries.read().unwrap();
        entries
            .iter()
            .find(|b| normalize_bookmark_url(&b.url) == target)
            .map(|b| normalize_bookmark_folder(&b.folder))
    }

    pub fn folders_for_url(&self, raw_url: &str) -> Vec<String> {
        let target = normalize_bookmark_url(raw_url);
        if target.is_empty() {
            return Vec::new();
        }
        let entries = self.entries.read().unwrap();
        let mut out = Vec::new();
        for b in entries.iter() {
            if normalize_bookmark_url(&b.url) == target {
                let f = normalize_bookmark_folder(&b.folder);
                if !out.contains(&f) {
                    out.push(f);
                }
            }
        }
        out
    }

    pub fn set_url_folders(
        &self,
        raw_url: &str,
        raw_title: Option<&str>,
        favicon: Option<String>,
        target_folders: &[String],
    ) -> Result<Vec<BookmarkEntry>, String> {
        let parsed = Url::parse(raw_url.trim()).map_err(|_| "Enter a valid URL.".to_string())?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err("Only HTTP and HTTPS bookmarks are supported.".to_string());
        }
        let clean_url = parsed.to_string();
        let norm_url = normalize_bookmark_url(&clean_url);
        let clean_title = raw_title
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(240).collect::<String>())
            .unwrap_or_else(|| {
                parsed
                    .host_str()
                    .map(|h| h.strip_prefix("www.").unwrap_or(h).to_string())
                    .unwrap_or_else(|| clean_url.clone())
            });

        let mut desired: Vec<String> = Vec::new();
        for raw_f in target_folders {
            let nf = normalize_bookmark_folder(raw_f);
            if !desired.contains(&nf) {
                desired.push(nf);
            }
        }

        let (result_entries, snapshot, folders_snap) = {
            let mut entries = self.entries.write().unwrap();
            let mut folders = self.folders.write().unwrap();

            let inherited_favicon = favicon.or_else(|| {
                entries
                    .iter()
                    .find(|b| normalize_bookmark_url(&b.url) == norm_url)
                    .and_then(|b| b.favicon.clone())
            });

            // Remove entries for this URL whose folder is no longer checked
            entries.retain(|b| {
                if normalize_bookmark_url(&b.url) != norm_url {
                    return true;
                }
                let f = normalize_bookmark_folder(&b.folder);
                desired.contains(&f)
            });

            // Update existing checked-folder entries and insert newly checked ones
            let mut out = Vec::new();
            for f in &desired {
                if let Some(existing) = entries.iter_mut().find(|b| {
                    normalize_bookmark_url(&b.url) == norm_url
                        && normalize_bookmark_folder(&b.folder) == *f
                }) {
                    existing.title = clean_title.clone();
                    existing.folder = f.clone();
                    if inherited_favicon.is_some() {
                        existing.favicon = inherited_favicon.clone();
                    }
                    out.push(existing.clone());
                } else {
                    let item = BookmarkEntry {
                        id: uuid::Uuid::new_v4().to_string(),
                        url: clean_url.clone(),
                        title: clean_title.clone(),
                        favicon: inherited_favicon.clone(),
                        folder: f.clone(),
                        created_at: chrono::Utc::now().to_rfc3339(),
                    };
                    entries.insert(0, item.clone());
                    out.push(item);
                }
            }

            let merged = Self::merge_folder_list(&folders, &entries);
            *folders = merged.clone();
            (out, entries.clone(), merged)
        };

        let _ = write_json_atomic(&self.path, &snapshot);
        let _ = write_json_atomic(&self.folders_path, &folders_snap);
        Ok(result_entries)
    }

    pub fn create_folder(&self, raw_name: &str) -> Result<String, String> {
        let trimmed = raw_name.trim();
        if trimmed.is_empty() {
            return Err("Enter a folder name.".to_string());
        }
        let norm = normalize_bookmark_folder(trimmed);
        let snapshot = {
            let mut folders = self.folders.write().unwrap();
            let entries = self.entries.read().unwrap();
            let mut merged = Self::merge_folder_list(&folders, &entries);
            if !merged.iter().any(|f| f.eq_ignore_ascii_case(&norm)) {
                merged.push(norm.clone());
                merged = Self::merge_folder_list(&merged, &entries);
            }
            *folders = merged.clone();
            merged
        };
        let _ = write_json_atomic(&self.folders_path, &snapshot);
        Ok(norm)
    }

    pub fn rename_folder(&self, old_raw: &str, new_raw: &str) -> Result<(String, usize), String> {
        let old_norm = normalize_bookmark_folder(old_raw);
        if old_norm == "Bookmarks" {
            return Err("The default Bookmarks folder cannot be renamed.".to_string());
        }
        let new_trimmed = new_raw.trim();
        if new_trimmed.is_empty() {
            return Err("Enter a new folder name.".to_string());
        }
        let new_norm = normalize_bookmark_folder(new_trimmed);
        if old_norm == new_norm {
            return Ok((new_norm, 0));
        }
        let old_prefix = format!("{old_norm}/");
        let (updated_count, entries_snap, folders_snap) = {
            let mut entries = self.entries.write().unwrap();
            let mut folders = self.folders.write().unwrap();
            let mut count = 0usize;
            for entry in entries.iter_mut() {
                let ef = normalize_bookmark_folder(&entry.folder);
                if ef == old_norm {
                    entry.folder = new_norm.clone();
                    count += 1;
                } else if let Some(rest) = ef.strip_prefix(&old_prefix) {
                    entry.folder = normalize_bookmark_folder(&format!("{new_norm}/{rest}"));
                    count += 1;
                }
            }
            let mut renamed_folders: Vec<String> = Vec::with_capacity(folders.len() + 1);
            for f in folders.iter() {
                let fnm = normalize_bookmark_folder(f);
                if fnm == old_norm {
                    renamed_folders.push(new_norm.clone());
                } else if let Some(rest) = fnm.strip_prefix(&old_prefix) {
                    renamed_folders.push(normalize_bookmark_folder(&format!("{new_norm}/{rest}")));
                } else {
                    renamed_folders.push(fnm);
                }
            }
            renamed_folders.push(new_norm.clone());
            let merged = Self::merge_folder_list(&renamed_folders, &entries);
            *folders = merged.clone();
            (count, entries.clone(), merged)
        };
        let _ = write_json_atomic(&self.path, &entries_snap);
        let _ = write_json_atomic(&self.folders_path, &folders_snap);
        Ok((new_norm, updated_count))
    }

    pub fn delete_folder(&self, raw_name: &str, delete_bookmarks: bool) -> Result<usize, String> {
        let norm = normalize_bookmark_folder(raw_name);
        if norm == "Bookmarks" {
            return Err("The default Bookmarks folder cannot be deleted.".to_string());
        }
        let prefix = format!("{norm}/");
        let (affected, entries_snap, folders_snap) = {
            let mut entries = self.entries.write().unwrap();
            let mut folders = self.folders.write().unwrap();
            let mut count = 0usize;
            if delete_bookmarks {
                let before = entries.len();
                entries.retain(|e| {
                    let ef = normalize_bookmark_folder(&e.folder);
                    ef != norm && !ef.starts_with(&prefix)
                });
                count = before.saturating_sub(entries.len());
            } else {
                for e in entries.iter_mut() {
                    let ef = normalize_bookmark_folder(&e.folder);
                    if ef == norm || ef.starts_with(&prefix) {
                        e.folder = "Bookmarks".to_string();
                        count += 1;
                    }
                }
            }
            let remaining_folders: Vec<String> = folders
                .iter()
                .map(|f| normalize_bookmark_folder(f))
                .filter(|f| f != &norm && !f.starts_with(&prefix))
                .collect();
            let merged = Self::merge_folder_list(&remaining_folders, &entries);
            *folders = merged.clone();
            (count, entries.clone(), merged)
        };
        let _ = write_json_atomic(&self.path, &entries_snap);
        let _ = write_json_atomic(&self.folders_path, &folders_snap);
        Ok(affected)
    }

    pub fn move_to_folder(&self, id: &str, raw_folder: &str) -> Result<BookmarkEntry, String> {
        let norm_folder = normalize_bookmark_folder(raw_folder);
        let (updated, entries_snap, folders_snap) = {
            let mut entries = self.entries.write().unwrap();
            let mut folders = self.folders.write().unwrap();
            let Some(item) = entries.iter_mut().find(|b| b.id == id) else {
                return Err("Bookmark not found.".to_string());
            };
            item.folder = norm_folder.clone();
            let cloned_item = item.clone();
            let merged = Self::merge_folder_list(&folders, &entries);
            *folders = merged.clone();
            (cloned_item, entries.clone(), merged)
        };
        let _ = write_json_atomic(&self.path, &entries_snap);
        let _ = write_json_atomic(&self.folders_path, &folders_snap);
        Ok(updated)
    }

    pub fn is_bookmarked(&self, raw_url: &str) -> bool {
        let target = normalize_bookmark_url(raw_url);
        if target.is_empty() {
            return false;
        }
        let entries = self.entries.read().unwrap();
        entries
            .iter()
            .any(|b| normalize_bookmark_url(&b.url) == target)
    }

    pub fn list(&self, search: Option<&str>) -> Vec<BookmarkEntry> {
        let q = search.unwrap_or("").trim().to_ascii_lowercase();
        let entries = self.entries.read().unwrap();
        entries
            .iter()
            .filter(|b| {
                q.is_empty()
                    || b.title.to_ascii_lowercase().contains(&q)
                    || b.url.to_ascii_lowercase().contains(&q)
                    || b.folder.to_ascii_lowercase().contains(&q)
            })
            .cloned()
            .collect()
    }

    pub fn add(
        &self,
        raw_url: &str,
        raw_title: Option<&str>,
        favicon: Option<String>,
        folder: Option<&str>,
    ) -> Result<BookmarkEntry, String> {
        let parsed = Url::parse(raw_url.trim()).map_err(|_| "Enter a valid URL.".to_string())?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err("Only HTTP and HTTPS bookmarks are supported.".to_string());
        }
        let clean_url = parsed.to_string();
        let norm_url = normalize_bookmark_url(&clean_url);
        let clean_title = raw_title
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(240).collect::<String>())
            .unwrap_or_else(|| {
                parsed
                    .host_str()
                    .map(|h| h.strip_prefix("www.").unwrap_or(h).to_string())
                    .unwrap_or_else(|| clean_url.clone())
            });
        let clean_folder = folder
            .map(normalize_bookmark_folder)
            .unwrap_or_else(|| "Bookmarks".to_string());

        let (entry, snapshot, folders_snap) = {
            let mut entries = self.entries.write().unwrap();
            let mut folders = self.folders.write().unwrap();
            let item = if let Some(existing) = entries.iter_mut().find(|b| {
                normalize_bookmark_url(&b.url) == norm_url
                    && normalize_bookmark_folder(&b.folder) == clean_folder
            }) {
                existing.title = clean_title;
                existing.folder = clean_folder;
                if favicon.is_some() {
                    existing.favicon = favicon;
                }
                existing.clone()
            } else {
                let item = BookmarkEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    url: clean_url,
                    title: clean_title,
                    favicon,
                    folder: clean_folder,
                    created_at: chrono::Utc::now().to_rfc3339(),
                };
                entries.insert(0, item.clone());
                item
            };
            let merged = Self::merge_folder_list(&folders, &entries);
            *folders = merged.clone();
            (item, entries.clone(), merged)
        };
        let _ = write_json_atomic(&self.path, &snapshot);
        let _ = write_json_atomic(&self.folders_path, &folders_snap);
        Ok(entry)
    }

    pub fn update(
        &self,
        id: &str,
        raw_title: &str,
        raw_url: &str,
        raw_folder: &str,
    ) -> Result<BookmarkEntry, String> {
        let parsed = Url::parse(raw_url.trim()).map_err(|_| "Enter a valid URL.".to_string())?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err("Only HTTP and HTTPS bookmarks are supported.".to_string());
        }
        let clean_url = parsed.to_string();
        let clean_title = {
            let t = raw_title.trim();
            if t.is_empty() {
                parsed
                    .host_str()
                    .map(|h| h.strip_prefix("www.").unwrap_or(h).to_string())
                    .unwrap_or_else(|| clean_url.clone())
            } else {
                t.chars().take(240).collect()
            }
        };
        let clean_folder = normalize_bookmark_folder(raw_folder);

        let (updated, snapshot, folders_snap) = {
            let mut entries = self.entries.write().unwrap();
            let mut folders = self.folders.write().unwrap();
            let Some(item) = entries.iter_mut().find(|b| b.id == id) else {
                return Err("Bookmark not found.".to_string());
            };
            item.title = clean_title;
            item.url = clean_url;
            item.folder = clean_folder;
            let cloned_item = item.clone();
            let merged = Self::merge_folder_list(&folders, &entries);
            *folders = merged.clone();
            (cloned_item, entries.clone(), merged)
        };
        let _ = write_json_atomic(&self.path, &snapshot);
        let _ = write_json_atomic(&self.folders_path, &folders_snap);
        Ok(updated)
    }

    pub fn remove(&self, id_or_url: &str) -> bool {
        let needle = id_or_url.trim();
        let norm = normalize_bookmark_url(needle);
        let snapshot = {
            let mut entries = self.entries.write().unwrap();
            let before = entries.len();
            let match_by_id = entries.iter().any(|b| b.id == needle);
            if match_by_id {
                entries.retain(|b| b.id != needle);
            } else {
                entries.retain(|b| normalize_bookmark_url(&b.url) != norm);
            }
            if entries.len() == before {
                return false;
            }
            entries.clone()
        };
        let _ = write_json_atomic(&self.path, &snapshot);
        true
    }

    pub fn remove_returning(&self, ids_or_urls: &[String]) -> Vec<BookmarkEntry> {
        if ids_or_urls.is_empty() {
            return Vec::new();
        }
        let needles: Vec<String> = ids_or_urls
            .iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if needles.is_empty() {
            return Vec::new();
        }
        let id_set: std::collections::HashSet<&str> = needles.iter().map(String::as_str).collect();
        let url_norms: std::collections::HashSet<String> = needles
            .iter()
            .filter(|n| !self.entries.read().unwrap().iter().any(|b| b.id == n.as_str()))
            .map(|n| normalize_bookmark_url(n))
            .collect();
        let (removed, snapshot) = {
            let mut entries = self.entries.write().unwrap();
            let mut removed = Vec::new();
            let mut kept = Vec::with_capacity(entries.len());
            for item in entries.drain(..) {
                let norm = normalize_bookmark_url(&item.url);
                if id_set.contains(item.id.as_str()) || url_norms.contains(&norm) {
                    removed.push(item);
                } else {
                    kept.push(item);
                }
            }
            *entries = kept;
            (removed, entries.clone())
        };
        if !removed.is_empty() {
            let _ = write_json_atomic(&self.path, &snapshot);
        }
        removed
    }

    pub fn restore_entries(&self, to_restore: &[BookmarkEntry]) -> usize {
        if to_restore.is_empty() {
            return 0;
        }
        let (restored, snapshot, folders_snap) = {
            let mut entries = self.entries.write().unwrap();
            let mut folders = self.folders.write().unwrap();
            let existing_ids: std::collections::HashSet<String> =
                entries.iter().map(|b| b.id.clone()).collect();
            let mut restored = 0usize;
            for raw in to_restore {
                let mut item = raw.clone();
                if item.url.trim().is_empty() {
                    continue;
                }
                if item.id.trim().is_empty() || existing_ids.contains(&item.id) {
                    continue;
                }
                item.folder = normalize_bookmark_folder(&item.folder);
                if item.folder != "Bookmarks" && !folders.iter().any(|f| f == &item.folder) {
                    folders.push(item.folder.clone());
                }
                entries.push(item);
                restored += 1;
            }
            if restored == 0 {
                return 0;
            }
            let merged = Self::merge_folder_list(&folders, &entries);
            *folders = merged.clone();
            (restored, entries.clone(), merged)
        };
        let _ = write_json_atomic(&self.path, &snapshot);
        let _ = write_json_atomic(&self.folders_path, &folders_snap);
        restored
    }

    pub fn toggle(
        &self,
        raw_url: &str,
        raw_title: Option<&str>,
        favicon: Option<String>,
    ) -> Result<(bool, Option<BookmarkEntry>), String> {
        if self.is_bookmarked(raw_url) {
            self.remove(raw_url);
            Ok((false, None))
        } else {
            let entry = self.add(raw_url, raw_title, favicon, None)?;
            Ok((true, Some(entry)))
        }
    }

    pub fn clear_all(&self) {
        {
            self.entries.write().unwrap().clear();
            *self.folders.write().unwrap() = vec!["Bookmarks".to_string()];
        }
        let _ = write_json_atomic(&self.path, &Vec::<BookmarkEntry>::new());
        let _ = write_json_atomic(&self.folders_path, &vec!["Bookmarks".to_string()]);
    }

    /// Exports all bookmarks in standard Netscape Bookmark HTML format (Chrome / Safari / Firefox compatible).
    pub fn export_netscape_html(&self) -> String {
        let entries = self.entries.read().unwrap().clone();
        let mut by_folder: HashMap<String, Vec<BookmarkEntry>> = HashMap::new();
        for e in entries {
            let folder = if e.folder.trim().is_empty() {
                "Bookmarks".to_string()
            } else {
                e.folder.trim().to_string()
            };
            by_folder.entry(folder).or_default().push(e);
        }
        let mut folder_names: Vec<String> = by_folder.keys().cloned().collect();
        folder_names.sort();

        let mut out = String::from(
            "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n\
             <!-- This is an automatically generated file. -->\n\
             <META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n\
             <TITLE>Bookmarks</TITLE>\n\
             <H1>Bookmarks</H1>\n\
             <DL><p>\n",
        );
        for folder in folder_names {
            let items = &by_folder[&folder];
            out.push_str(&format!(
                "    <DT><H3>{}</H3>\n    <DL><p>\n",
                escape_html_text(&folder)
            ));
            for b in items {
                let add_date = chrono::DateTime::parse_from_rfc3339(&b.created_at)
                    .map(|dt| dt.timestamp().max(0))
                    .unwrap_or(0);
                out.push_str(&format!(
                    "        <DT><A HREF=\"{}\" ADD_DATE=\"{}\">{}</A>\n",
                    escape_html_attr(&b.url),
                    add_date,
                    escape_html_text(&b.title)
                ));
            }
            out.push_str("    </DL><p>\n");
        }
        out.push_str("</DL><p>\n");
        out
    }

    /// Bulk-imports bookmark entries `(url, title, folder)`. Returns `(added, skipped)`.
    pub fn import_entries(&self, parsed_items: Vec<(String, String, String)>) -> (usize, usize) {
        if parsed_items.is_empty() {
            return (0, 0);
        }
        let mut added = 0usize;
        let mut skipped = 0usize;
        let snapshot = {
            let mut entries = self.entries.write().unwrap();
            let mut existing_norm: std::collections::HashSet<String> = entries
                .iter()
                .map(|b| normalize_bookmark_url(&b.url))
                .collect();
            for (url, title, folder) in parsed_items {
                let Ok(parsed) = Url::parse(url.trim()) else {
                    continue;
                };
                if !matches!(parsed.scheme(), "http" | "https") {
                    continue;
                }
                let clean_url = parsed.to_string();
                let norm = normalize_bookmark_url(&clean_url);
                if existing_norm.contains(&norm) {
                    skipped += 1;
                    continue;
                }
                existing_norm.insert(norm);
                let clean_title = {
                    let t = title.trim();
                    if t.is_empty() {
                        parsed
                            .host_str()
                            .map(|h| h.strip_prefix("www.").unwrap_or(h).to_string())
                            .unwrap_or_else(|| clean_url.clone())
                    } else {
                        t.chars().take(240).collect()
                    }
                };
                let clean_folder = {
                    let f = folder.trim();
                    if f.is_empty() {
                        "Imported".to_string()
                    } else {
                        f.chars().take(64).collect()
                    }
                };
                entries.push(BookmarkEntry {
                    id: uuid::Uuid::new_v4().to_string(),
                    url: clean_url,
                    title: clean_title,
                    favicon: None,
                    folder: clean_folder,
                    created_at: chrono::Utc::now().to_rfc3339(),
                });
                added += 1;
            }
            if added > 0 {
                Some(entries.clone())
            } else {
                None
            }
        };
        if let Some(snap) = snapshot {
            let _ = write_json_atomic(&self.path, &snap);
        }
        (added, skipped)
    }

    /// Imports bookmarks from standard Netscape Bookmark HTML (Chrome, Safari, Firefox, Arc).
    /// Returns `(added_count, skipped_duplicates)`.
    pub fn import_netscape_html(&self, html: &str) -> (usize, usize) {
        let parsed_items = parse_netscape_bookmarks_html(html);
        self.import_entries(parsed_items)
    }
}

fn escape_html_text(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn escape_html_attr(s: &str) -> String {
    escape_html_text(s).replace('"', "&quot;")
}

fn unescape_html_entities(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// Lightweight parser for Netscape Bookmark HTML files exported by Chrome, Safari, Firefox, and Arc.
fn parse_netscape_bookmarks_html(html: &str) -> Vec<(String, String, String)> {
    let mut results = Vec::new();
    let mut folder_stack: Vec<String> = Vec::new();
    let mut pending_folder: Option<String> = None;

    let bytes = html.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        let Some(rel_end) = html[i..].find('>') else {
            break;
        };
        let tag_end = i + rel_end;
        let tag_raw = &html[i + 1..tag_end];
        let tag_trimmed = tag_raw.trim();
        let tag_lower = tag_trimmed.to_ascii_lowercase();

        if tag_lower.starts_with("dl") {
            let name = pending_folder.take().unwrap_or_default();
            folder_stack.push(name);
        } else if tag_lower.starts_with("/dl") {
            folder_stack.pop();
            pending_folder = None;
        } else if tag_lower.starts_with("h3") {
            if let Some(close_rel) = html[tag_end + 1..].to_ascii_lowercase().find("</h3") {
                let text = &html[tag_end + 1..tag_end + 1 + close_rel];
                let clean = unescape_html_entities(text.trim());
                if !clean.is_empty() && !clean.eq_ignore_ascii_case("bookmarks bar") && !clean.eq_ignore_ascii_case("bookmarks menu") {
                    pending_folder = Some(clean);
                } else if !clean.is_empty() {
                    pending_folder = Some(clean);
                }
            }
        } else if tag_lower.starts_with("a ") || tag_lower.starts_with("a\t") {
            if let Some(href) = extract_html_attr(tag_trimmed, "href") {
                let href_clean = unescape_html_entities(href.trim());
                let title = if let Some(close_rel) = html[tag_end + 1..].to_ascii_lowercase().find("</a") {
                    unescape_html_entities(html[tag_end + 1..tag_end + 1 + close_rel].trim())
                } else {
                    String::new()
                };
                let folder = folder_stack
                    .iter()
                    .rev()
                    .find(|f| !f.is_empty())
                    .cloned()
                    .unwrap_or_else(|| "Bookmarks".to_string());
                results.push((href_clean, title, folder));
            }
        }
        i = tag_end + 1;
    }
    results
}

fn extract_html_attr<'a>(tag: &'a str, attr_name: &str) -> Option<&'a str> {
    let lower = tag.to_ascii_lowercase();
    let needle = format!("{attr_name}=");
    let pos = lower.find(&needle)?;
    let rest = &tag[pos + needle.len()..];
    let rest_trimmed = rest.trim_start();
    if let Some(after_q) = rest_trimmed.strip_prefix('"') {
        let end = after_q.find('"')?;
        Some(&after_q[..end])
    } else if let Some(after_q) = rest_trimmed.strip_prefix('\'') {
        let end = after_q.find('\'')?;
        Some(&after_q[..end])
    } else {
        let end = rest_trimmed
            .find(|c: char| c.is_whitespace() || c == '>')
            .unwrap_or(rest_trimmed.len());
        Some(&rest_trimmed[..end])
    }
}

// ── Session Restore ──────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SavedSessionTab {
    pub url: String,
    pub title: String,
    pub favicon: Option<String>,
    #[serde(default)]
    pub pinned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SavedSplitGroup {
    pub tab_indices: Vec<usize>,
    #[serde(default)]
    pub ratios: Vec<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SavedSession {
    pub tabs: Vec<SavedSessionTab>,
    pub active_index: usize,
    #[serde(default)]
    pub split_groups: Vec<SavedSplitGroup>,
}

pub fn session_file_path(data_dir: &Path) -> PathBuf {
    data_dir.join("session.json")
}

pub fn load_session(data_dir: &Path) -> Option<SavedSession> {
    let raw = std::fs::read_to_string(session_file_path(data_dir)).ok()?;
    let parsed: SavedSession = serde_json::from_str(&raw).ok()?;
    if parsed.tabs.is_empty() {
        return None;
    }
    Some(parsed)
}

pub fn save_session(
    data_dir: &Path,
    tabs: &[BrowserTab],
    active_tab_id: Option<&str>,
    split_groups: &[SplitGroup],
) {
    let saved_tabs: Vec<SavedSessionTab> = tabs
        .iter()
        .map(|t| SavedSessionTab {
            url: t.url.clone(),
            title: t.title.clone(),
            favicon: t.favicon.clone(),
            pinned: t.pinned,
        })
        .collect();
    let active_index = active_tab_id
        .and_then(|aid| tabs.iter().position(|t| t.id == aid))
        .unwrap_or(0);
    let saved_splits: Vec<SavedSplitGroup> = split_groups
        .iter()
        .filter_map(|g| {
            let tab_indices: Vec<usize> = g
                .tab_ids
                .iter()
                .filter_map(|id| tabs.iter().position(|t| &t.id == id))
                .collect();
            if tab_indices.len() < 2 {
                return None;
            }
            Some(SavedSplitGroup {
                tab_indices,
                ratios: g.ratios.clone(),
            })
        })
        .collect();
    let session = SavedSession {
        tabs: saved_tabs,
        active_index,
        split_groups: saved_splits,
    };
    let _ = write_json_atomic(&session_file_path(data_dir), &session);
}

// ── Per-File PDF Viewer State (Last Page & Zoom) ─────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PdfViewPref {
    pub page: usize,
    pub zoom: f64,
    pub zoom_mode: String,
    pub updated_at: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct PdfViewPrefsFile {
    entries: HashMap<String, PdfViewPref>,
}

pub struct PdfViewPrefsStore {
    file_path: PathBuf,
    entries: Mutex<HashMap<String, PdfViewPref>>,
}

impl PdfViewPrefsStore {
    pub fn new(data_dir: &Path) -> Self {
        let file_path = data_dir.join("pdf_view_state.json");
        let loaded = std::fs::read_to_string(&file_path)
            .ok()
            .and_then(|raw| serde_json::from_str::<PdfViewPrefsFile>(&raw).ok())
            .map(|f| f.entries)
            .unwrap_or_default();
        Self {
            file_path,
            entries: Mutex::new(loaded),
        }
    }

    pub fn canonical_key(raw_url_or_path: &str) -> Option<String> {
        let trimmed = raw_url_or_path.trim();
        if trimmed.is_empty() {
            return None;
        }
        let base = trimmed.split('#').next().unwrap_or(trimmed).trim();
        if base.is_empty() {
            return None;
        }
        Some(base.to_string())
    }

    pub fn get(&self, key_source: &str) -> Option<PdfViewPref> {
        let key = Self::canonical_key(key_source)?;
        self.entries.lock().unwrap().get(&key).cloned()
    }

    pub fn set(&self, key_source: &str, page: usize, zoom: f64, zoom_mode: &str) {
        let Some(key) = Self::canonical_key(key_source) else {
            return;
        };
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        let pref = PdfViewPref {
            page: page.max(1),
            zoom: zoom.clamp(0.50, 3.00),
            zoom_mode: zoom_mode.to_string(),
            updated_at: now_ms,
        };
        let snapshot = {
            let mut map = self.entries.lock().unwrap();
            let unchanged = map.get(&key).is_some_and(|cur| {
                cur.page == pref.page
                    && (cur.zoom - pref.zoom).abs() < 0.005
                    && cur.zoom_mode == pref.zoom_mode
            });
            if unchanged {
                return;
            }
            map.insert(key, pref);
            // Cap to 200 most recently viewed PDFs
            if map.len() > 200 {
                let mut pairs: Vec<(String, u64)> =
                    map.iter().map(|(k, v)| (k.clone(), v.updated_at)).collect();
                pairs.sort_by_key(|(_, ts)| *ts);
                for (old_k, _) in pairs.into_iter().take(map.len() - 200) {
                    map.remove(&old_k);
                }
            }
            map.clone()
        };
        let _ = write_json_atomic(
            &self.file_path,
            &PdfViewPrefsFile { entries: snapshot },
        );
    }
}

struct PendingSessionWrite {
    data_dir: PathBuf,
    tabs: Vec<BrowserTab>,
    active_tab_id: Option<String>,
    split_groups: Vec<SplitGroup>,
}

struct SessionWriter {
    pending: Mutex<Option<PendingSessionWrite>>,
    cv: Condvar,
}

impl SessionWriter {
    fn global() -> &'static Arc<Self> {
        static WRITER: std::sync::OnceLock<Arc<SessionWriter>> = std::sync::OnceLock::new();
        WRITER.get_or_init(|| {
            let writer = Arc::new(SessionWriter {
                pending: Mutex::new(None),
                cv: Condvar::new(),
            });
            let bg = Arc::clone(&writer);
            let _ = std::thread::Builder::new()
                .name("wb-session-flush".to_string())
                .spawn(move || {
                    let mut guard = bg.pending.lock().unwrap();
                    loop {
                        while guard.is_none() {
                            guard = bg.cv.wait(guard).unwrap();
                        }
                        // Coalesce bursts of tab/navigation updates before writing to disk.
                        let (g, _) = bg
                            .cv
                            .wait_timeout(guard, Duration::from_millis(350))
                            .unwrap();
                        guard = g;
                        if let Some(job) = guard.take() {
                            drop(guard);
                            save_session(
                                &job.data_dir,
                                &job.tabs,
                                job.active_tab_id.as_deref(),
                                &job.split_groups,
                            );
                            guard = bg.pending.lock().unwrap();
                        }
                    }
                });
            writer
        })
    }
}

pub fn schedule_save_session(
    data_dir: PathBuf,
    tabs: Vec<BrowserTab>,
    active_tab_id: Option<String>,
    split_groups: Vec<SplitGroup>,
) {
    let writer = SessionWriter::global();
    {
        let mut guard = writer.pending.lock().unwrap();
        *guard = Some(PendingSessionWrite {
            data_dir,
            tabs,
            active_tab_id,
            split_groups,
        });
    }
    writer.cv.notify_one();
}

pub fn flush_pending_session() {
    let writer = SessionWriter::global();
    let job = writer.pending.lock().unwrap().take();
    if let Some(job) = job {
        save_session(
            &job.data_dir,
            &job.tabs,
            job.active_tab_id.as_deref(),
            &job.split_groups,
        );
    }
}

pub fn clear_session(data_dir: &Path) {
    let _ = SessionWriter::global().pending.lock().unwrap().take();
    let _ = std::fs::remove_file(session_file_path(data_dir));
}

// ── Crash-Recovery Lifecycle Marker ──────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct SessionLifecycleState {
    pub clean_shutdown: bool,
    pub crash_streak: u32,
    pub last_started_at: String,
}

impl Default for SessionLifecycleState {
    fn default() -> Self {
        Self {
            clean_shutdown: true,
            crash_streak: 0,
            last_started_at: String::new(),
        }
    }
}

pub fn session_lifecycle_path(data_dir: &Path) -> PathBuf {
    data_dir.join("session-lifecycle.json")
}

/// Marks the start of a normal browser session.
/// Returns `true` if the previous run did NOT shut down cleanly AND a saved
/// session with at least one real web tab exists (so startup can offer recovery
/// instead of blindly reopening crashing pages).
pub fn mark_session_started(data_dir: &Path) -> bool {
    let path = session_lifecycle_path(data_dir);
    let prev = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<SessionLifecycleState>(&raw).ok())
        .unwrap_or_default();
    let has_saved_web_tab = load_session(data_dir)
        .map(|s| s.tabs.iter().any(|t| {
            let u = t.url.trim();
            u.starts_with("http://") || u.starts_with("https://")
        }))
        .unwrap_or(false);
    let crashed = !prev.clean_shutdown && has_saved_web_tab;
    let next = SessionLifecycleState {
        clean_shutdown: false,
        crash_streak: if !prev.clean_shutdown {
            prev.crash_streak.saturating_add(1)
        } else {
            0
        },
        last_started_at: chrono::Utc::now().to_rfc3339(),
    };
    let _ = write_json_atomic(&path, &next);
    crashed
}

pub fn mark_session_clean_shutdown(data_dir: &Path) {
    let next = SessionLifecycleState {
        clean_shutdown: true,
        crash_streak: 0,
        last_started_at: String::new(),
    };
    let _ = write_json_atomic(&session_lifecycle_path(data_dir), &next);
}

// ── Per-Origin Site Permissions ──────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SitePermissionRule {
    pub origin: String,
    pub permission: String, // "camera" | "microphone" | "location" | "notifications"
    pub decision: String,   // "allow" | "deny"
    pub updated_at: String,
}

pub struct SitePermissionStore {
    path: PathBuf,
    persist: bool,
    rules: RwLock<Vec<SitePermissionRule>>,
}

impl SitePermissionStore {
    pub fn new(data_dir: &Path) -> Self {
        Self::new_with_persistence(data_dir, true)
    }

    pub fn new_with_persistence(data_dir: &Path, persist: bool) -> Self {
        let path = data_dir.join("site-permissions.json");
        let loaded = if persist {
            std::fs::read_to_string(&path)
                .ok()
                .and_then(|raw| serde_json::from_str::<Vec<SitePermissionRule>>(&raw).ok())
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        Self {
            path,
            persist,
            rules: RwLock::new(loaded),
        }
    }

    pub fn get(&self, origin: &str, permission: &str) -> Option<String> {
        let norm_origin = normalize_origin(origin);
        let norm_perm = permission.trim().to_ascii_lowercase();
        let rules = self.rules.read().unwrap();
        rules
            .iter()
            .find(|r| r.origin == norm_origin && r.permission == norm_perm)
            .map(|r| r.decision.clone())
    }

    pub fn set(&self, origin: &str, permission: &str, decision: &str) {
        let norm_origin = normalize_origin(origin);
        let norm_perm = permission.trim().to_ascii_lowercase();
        let norm_dec = if decision.eq_ignore_ascii_case("allow") {
            "allow".to_string()
        } else if norm_perm == "autoplay" && decision.eq_ignore_ascii_case("mute") {
            "mute".to_string()
        } else {
            "deny".to_string()
        };
        if norm_origin.is_empty()
            || !matches!(
                norm_perm.as_str(),
                "camera"
                    | "microphone"
                    | "location"
                    | "notifications"
                    | "autoplay"
                    | "popups"
                    | "clipboard"
                    | "screen_capture"
            )
        {
            return;
        }
        let now = chrono::Utc::now().to_rfc3339();
        let snapshot = {
            let mut rules = self.rules.write().unwrap();
            if let Some(existing) = rules
                .iter_mut()
                .find(|r| r.origin == norm_origin && r.permission == norm_perm)
            {
                existing.decision = norm_dec;
                existing.updated_at = now;
            } else {
                rules.push(SitePermissionRule {
                    origin: norm_origin,
                    permission: norm_perm,
                    decision: norm_dec,
                    updated_at: now,
                });
                rules.sort_by(|a, b| a.origin.cmp(&b.origin).then(a.permission.cmp(&b.permission)));
            }
            rules.clone()
        };
        if self.persist {
            let _ = write_json_atomic(&self.path, &snapshot);
        }
    }

    pub fn remove(&self, origin: &str, permission: &str) -> bool {
        let norm_origin = normalize_origin(origin);
        let norm_perm = permission.trim().to_ascii_lowercase();
        let snapshot = {
            let mut rules = self.rules.write().unwrap();
            let before = rules.len();
            rules.retain(|r| !(r.origin == norm_origin && r.permission == norm_perm));
            if rules.len() == before {
                return false;
            }
            rules.clone()
        };
        if self.persist {
            let _ = write_json_atomic(&self.path, &snapshot);
        }
        true
    }

    pub fn remove_for_origin(&self, origin: &str) -> usize {
        let norm_origin = normalize_origin(origin);
        if norm_origin.is_empty() {
            return 0;
        }
        let (removed, snapshot) = {
            let mut rules = self.rules.write().unwrap();
            let before = rules.len();
            rules.retain(|r| r.origin != norm_origin);
            let diff = before.saturating_sub(rules.len());
            (diff, if diff > 0 { Some(rules.clone()) } else { None })
        };
        if let Some(snap) = snapshot {
            if self.persist {
                let _ = write_json_atomic(&self.path, &snap);
            }
        }
        removed
    }

    pub fn clear_all(&self) {
        {
            self.rules.write().unwrap().clear();
        }
        if self.persist {
            let _ = write_json_atomic(&self.path, &Vec::<SitePermissionRule>::new());
        }
    }

    pub fn list(&self) -> Vec<SitePermissionRule> {
        self.rules.read().unwrap().clone()
    }
}

// ── Contact & Address Autofill Profiles ──────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct AutofillProfile {
    pub id: String,
    pub label: String,
    pub full_name: String,
    pub email: String,
    pub phone: String,
    pub street: String,
    pub city: String,
    pub state: String,
    pub postal_code: String,
    pub country: String,
}

impl Default for AutofillProfile {
    fn default() -> Self {
        Self {
            id: String::new(),
            label: String::new(),
            full_name: String::new(),
            email: String::new(),
            phone: String::new(),
            street: String::new(),
            city: String::new(),
            state: String::new(),
            postal_code: String::new(),
            country: String::new(),
        }
    }
}

pub struct AutofillStore {
    path: PathBuf,
    profiles: RwLock<Vec<AutofillProfile>>,
}

impl AutofillStore {
    pub fn new(data_dir: &Path) -> Self {
        let path = data_dir.join("autofill.json");
        let loaded = std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<AutofillProfile>>(&raw).ok())
            .unwrap_or_default();
        Self {
            path,
            profiles: RwLock::new(loaded),
        }
    }

    pub fn list(&self) -> Vec<AutofillProfile> {
        self.profiles.read().unwrap().clone()
    }

    pub fn save(&self, mut profile: AutofillProfile) -> AutofillProfile {
        let trim_cap = |s: &str, max: usize| -> String { s.trim().chars().take(max).collect() };
        profile.id = trim_cap(&profile.id, 64);
        if profile.id.is_empty() {
            profile.id = format!("af-{}", uuid::Uuid::new_v4().simple());
        }
        profile.label = trim_cap(&profile.label, 64);
        profile.full_name = trim_cap(&profile.full_name, 120);
        profile.email = trim_cap(&profile.email, 160);
        profile.phone = trim_cap(&profile.phone, 40);
        profile.street = trim_cap(&profile.street, 200);
        profile.city = trim_cap(&profile.city, 100);
        profile.state = trim_cap(&profile.state, 80);
        profile.postal_code = trim_cap(&profile.postal_code, 30);
        profile.country = trim_cap(&profile.country, 80);
        if profile.label.is_empty() {
            profile.label = if !profile.full_name.is_empty() {
                profile.full_name.clone()
            } else if !profile.email.is_empty() {
                profile.email.clone()
            } else {
                "Profile".to_string()
            };
        }

        let snap = {
            let mut list = self.profiles.write().unwrap();
            if let Some(pos) = list.iter().position(|p| p.id == profile.id) {
                list[pos] = profile.clone();
            } else {
                list.push(profile.clone());
            }
            list.clone()
        };
        let _ = write_json_atomic(&self.path, &snap);
        profile
    }

    pub fn delete(&self, id: &str) -> bool {
        let snap = {
            let mut list = self.profiles.write().unwrap();
            let before = list.len();
            list.retain(|p| p.id != id);
            if list.len() == before {
                return false;
            }
            list.clone()
        };
        let _ = write_json_atomic(&self.path, &snap);
        true
    }
}

// ── Per-Origin Zoom Levels ───────────────────────────────────────────────────

pub const ZOOM_STEPS: &[f64] = &[
    0.50, 0.67, 0.75, 0.80, 0.90, 1.00, 1.10, 1.25, 1.50, 1.75, 2.00, 2.50, 3.00,
];

pub fn step_zoom_level(current: f64, delta: i32) -> f64 {
    let cur = current.clamp(0.50, 3.00);
    if delta > 0 {
        for &z in ZOOM_STEPS {
            if z > cur + 0.01 {
                return z;
            }
        }
        *ZOOM_STEPS.last().unwrap_or(&3.00)
    } else if delta < 0 {
        for &z in ZOOM_STEPS.iter().rev() {
            if z < cur - 0.01 {
                return z;
            }
        }
        *ZOOM_STEPS.first().unwrap_or(&0.50)
    } else {
        cur
    }
}

pub struct SiteZoomStore {
    path: PathBuf,
    map: RwLock<HashMap<String, f64>>,
}

impl SiteZoomStore {
    pub fn new(data_dir: &Path) -> Self {
        let path = data_dir.join("site-zoom.json");
        let loaded = std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<HashMap<String, f64>>(&raw).ok())
            .unwrap_or_default();
        Self {
            path,
            map: RwLock::new(loaded),
        }
    }

    pub fn get_for_url(&self, url: &str) -> Option<f64> {
        let origin = normalize_origin(url);
        if origin.is_empty() {
            return None;
        }
        self.map.read().unwrap().get(&origin).copied()
    }

    pub fn set_for_url(&self, url: &str, zoom: f64, default_zoom: f64) {
        let origin = normalize_origin(url);
        if origin.is_empty() {
            return;
        }
        let clamped = (zoom.clamp(0.50, 3.00) * 100.0).round() / 100.0;
        let snapshot = {
            let mut m = self.map.write().unwrap();
            if (clamped - default_zoom).abs() < 0.01 {
                m.remove(&origin);
            } else {
                m.insert(origin, clamped);
            }
            m.clone()
        };
        let _ = write_json_atomic(&self.path, &snapshot);
    }

    pub fn reset_for_url(&self, url: &str) {
        let origin = normalize_origin(url);
        if origin.is_empty() {
            return;
        }
        let snapshot = {
            let mut m = self.map.write().unwrap();
            if m.remove(&origin).is_none() {
                return;
            }
            m.clone()
        };
        let _ = write_json_atomic(&self.path, &snapshot);
    }

    pub fn clear_all(&self) {
        {
            self.map.write().unwrap().clear();
        }
        let _ = write_json_atomic(&self.path, &HashMap::<String, f64>::new());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(prefix: &str) -> PathBuf {
        std::env::temp_dir().join(format!("{prefix}-{}", uuid::Uuid::new_v4()))
    }

    #[test]
    fn history_records_dedupes_queries_and_clears() {
        let dir = temp_dir("wb-history-test");
        let store = HistoryStore::new(&dir);
        assert!(store.record_visit("https://example.com/a", "Example A", None));
        assert!(store.record_visit("https://example.com/a", "Updated Title", None));
        let all = store.query(None, 50);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].title, "Updated Title");

        assert!(store.record_visit("https://rust-lang.org/", "Rust", None));
        assert_eq!(store.query(Some("rust"), 50).len(), 1);
        assert!(store.delete(&all[0].id));
        assert_eq!(store.query(None, 50).len(), 1);

        store.clear(Some("all"));
        assert!(store.query(None, 50).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bookmarks_toggle_update_and_persist() {
        let dir = temp_dir("wb-bookmarks-test");
        let store = BookmarkStore::new(&dir);
        assert!(!store.is_bookmarked("https://example.com"));
        let (added, entry) = store
            .toggle("https://example.com/", Some("Example"), None)
            .unwrap();
        assert!(added);
        assert!(store.is_bookmarked("https://example.com"));
        let id = entry.unwrap().id;

        let updated = store
            .update(&id, "Example Docs", "https://example.com/docs", "Dev")
            .unwrap();
        assert_eq!(updated.folder, "Dev");

        let reloaded = BookmarkStore::new(&dir);
        assert_eq!(reloaded.list(None).len(), 1);
        assert!(reloaded.is_bookmarked("https://example.com/docs"));

        let (still_on, _) = reloaded.toggle("https://example.com/docs", None, None).unwrap();
        assert!(!still_on);
        assert!(reloaded.list(None).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn session_and_site_permissions_roundtrip() {
        let dir = temp_dir("wb-session-perm-test");
        let tabs = vec![
            BrowserTab::for_url("tab-1".to_string(), "https://example.com/"),
            BrowserTab::new_home("tab-2".to_string()),
            BrowserTab::for_url("tab-3".to_string(), "https://rust-lang.org/"),
        ];
        let splits = vec![SplitGroup {
            id: "split-1".to_string(),
            tab_ids: vec!["tab-1".to_string(), "tab-3".to_string()],
            ratios: vec![0.4, 0.6],
        }];
        save_session(&dir, &tabs, Some("tab-1"), &splits);
        let loaded = load_session(&dir).unwrap();
        assert_eq!(loaded.tabs.len(), 3);
        assert_eq!(loaded.active_index, 0);
        assert_eq!(loaded.split_groups.len(), 1);
        assert_eq!(loaded.split_groups[0].tab_indices, vec![0, 2]);
        assert_eq!(loaded.split_groups[0].ratios, vec![0.4, 0.6]);

        let perms = SitePermissionStore::new(&dir);
        perms.set("https://meet.example.com/room", "camera", "allow");
        assert_eq!(
            perms.get("https://meet.example.com", "camera").as_deref(),
            Some("allow")
        );
        assert!(perms.remove("https://meet.example.com", "camera"));
        assert!(perms.get("https://meet.example.com", "camera").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bookmarks_netscape_html_export_and_import_roundtrip() {
        let dir = temp_dir("wb-bm-html-test");
        let store = BookmarkStore::new(&dir);
        store
            .add("https://rust-lang.org/", Some("Rust & Friends"), None, Some("Dev"))
            .unwrap();
        store
            .add("https://webkit.org/", Some("WebKit"), None, Some("Browser"))
            .unwrap();

        let html = store.export_netscape_html();
        assert!(html.contains("NETSCAPE-Bookmark-file-1"));
        assert!(html.contains("Rust &amp; Friends"));
        assert!(html.contains("https://webkit.org/"));

        let dir2 = temp_dir("wb-bm-html-import");
        let store2 = BookmarkStore::new(&dir2);
        let (added, skipped) = store2.import_netscape_html(&html);
        assert_eq!(added, 2);
        assert_eq!(skipped, 0);
        let items = store2.list(None);
        assert!(items.iter().any(|b| b.title == "Rust & Friends" && b.folder == "Dev"));
        assert!(items.iter().any(|b| b.title == "WebKit" && b.folder == "Browser"));

        // Re-importing same file skips duplicates
        let (added2, skipped2) = store2.import_netscape_html(&html);
        assert_eq!(added2, 0);
        assert_eq!(skipped2, 2);

        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&dir2);
    }

    #[test]
    fn bookmark_folders_create_rename_nested_move_and_delete() {
        let dir = temp_dir("wb-bm-folders");
        let store = BookmarkStore::new(&dir);
        assert_eq!(store.list_folders(), vec!["Bookmarks".to_string()]);

        assert_eq!(store.create_folder("Work / Design").unwrap(), "Work/Design");
        assert!(store.list_folders().contains(&"Work".to_string()));
        assert!(store.list_folders().contains(&"Work/Design".to_string()));

        let b1 = store
            .add("https://figma.com", Some("Figma"), None, Some("Work/Design"))
            .unwrap();
        assert_eq!(b1.folder, "Work/Design");
        assert_eq!(
            store.folder_for_url("https://figma.com").as_deref(),
            Some("Work/Design")
        );

        let (renamed, count) = store.rename_folder("Work", "Studio").unwrap();
        assert_eq!(renamed, "Studio");
        assert_eq!(count, 1);
        assert!(store.list_folders().contains(&"Studio/Design".to_string()));
        assert!(!store.list_folders().contains(&"Work/Design".to_string()));

        let moved = store.move_to_folder(&b1.id, "Reading").unwrap();
        assert_eq!(moved.folder, "Reading");

        // Deleting folder without deleting bookmarks moves entries back to Bookmarks
        let affected = store.delete_folder("Reading", false).unwrap();
        assert_eq!(affected, 1);
        assert_eq!(store.list(None)[0].folder, "Bookmarks");

        // Persistence round-trip keeps explicit empty folders
        let reloaded = BookmarkStore::new(&dir);
        assert!(reloaded.list_folders().contains(&"Studio/Design".to_string()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bookmarks_allow_same_url_in_multiple_folders() {
        let dir = temp_dir("wb-bm-multi-folder");
        let store = BookmarkStore::new(&dir);
        let a = store
            .add("https://en.wikipedia.org/wiki/Rust", Some("Rust"), None, Some("Bookmarks"))
            .unwrap();
        let b = store
            .add("https://en.wikipedia.org/wiki/Rust", Some("Rust"), None, Some("Study/CS"))
            .unwrap();
        assert_ne!(a.id, b.id);
        assert_eq!(store.list(None).len(), 2);
        let folders = store.folders_for_url("https://en.wikipedia.org/wiki/Rust");
        assert!(folders.contains(&"Bookmarks".to_string()));
        assert!(folders.contains(&"Study/CS".to_string()));

        // set_url_folders replaces the set cleanly and keeps titles in sync
        let updated = store
            .set_url_folders(
                "https://en.wikipedia.org/wiki/Rust",
                Some("Rust Lang"),
                None,
                &["Work".to_string(), "Study/CS".to_string()],
            )
            .unwrap();
        assert_eq!(updated.len(), 2);
        let next_folders = store.folders_for_url("https://en.wikipedia.org/wiki/Rust");
        assert!(!next_folders.contains(&"Bookmarks".to_string()));
        assert!(next_folders.contains(&"Work".to_string()));
        assert!(next_folders.contains(&"Study/CS".to_string()));
        assert!(store.list(None).iter().all(|e| e.title == "Rust Lang"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn site_zoom_store_persists_and_steps_cleanly() {
        let dir = temp_dir("wb-zoom-test");
        let store = SiteZoomStore::new(&dir);
        assert_eq!(store.get_for_url("https://docs.rs/tokio"), None);
        store.set_for_url("https://docs.rs/tokio", 1.25, 1.0);
        assert_eq!(store.get_for_url("https://docs.rs/serde"), Some(1.25));

        let reloaded = SiteZoomStore::new(&dir);
        assert_eq!(reloaded.get_for_url("https://docs.rs/anything"), Some(1.25));

        assert!((step_zoom_level(1.0, 1) - 1.10).abs() < 1e-6);
        assert!((step_zoom_level(1.0, -1) - 0.90).abs() < 1e-6);

        reloaded.set_for_url("https://docs.rs/", 1.0, 1.0);
        assert_eq!(reloaded.get_for_url("https://docs.rs/"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pdf_view_prefs_store_persists_last_page_and_zoom_per_file() {
        let dir = temp_dir("wb-pdf-prefs-test");
        let store = PdfViewPrefsStore::new(&dir);
        assert!(store.get("file:///tmp/report.pdf#page=1").is_none());
        store.set("file:///tmp/report.pdf#page=1", 14, 1.5, "custom");
        store.set("https://example.com/spec.pdf", 3, 1.0, "fit-width");

        let reloaded = PdfViewPrefsStore::new(&dir);
        let p1 = reloaded.get("file:///tmp/report.pdf").unwrap();
        assert_eq!(p1.page, 14);
        assert!((p1.zoom - 1.5).abs() < 1e-6);
        assert_eq!(p1.zoom_mode, "custom");

        let p2 = reloaded.get("https://example.com/spec.pdf#page=9").unwrap();
        assert_eq!(p2.page, 3);
        assert_eq!(p2.zoom_mode, "fit-width");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn crash_recovery_lifecycle_transitions() {
        let dir = temp_dir("wb-crash-lifecycle");
        assert!(!mark_session_started(&dir));
        save_session(
            &dir,
            &[BrowserTab::for_url("t1".into(), "https://example.com")],
            Some("t1"),
            &[],
        );
        assert!(mark_session_started(&dir));
        mark_session_clean_shutdown(&dir);
        assert!(!mark_session_started(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn autofill_store_crud_and_persistence() {
        let dir = temp_dir("wb-autofill");
        let store = AutofillStore::new(&dir);
        let saved = store.save(AutofillProfile {
            full_name: "Ada Lovelace".into(),
            email: "ada@example.org".into(),
            city: "London".into(),
            ..Default::default()
        });
        assert!(!saved.id.is_empty());
        assert_eq!(saved.label, "Ada Lovelace");

        let reloaded = AutofillStore::new(&dir);
        assert_eq!(reloaded.list().len(), 1);
        assert_eq!(reloaded.list()[0].email, "ada@example.org");
        assert!(reloaded.delete(&saved.id));
        assert!(AutofillStore::new(&dir).list().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
