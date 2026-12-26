use crate::state::BrowserTab;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::Duration;
use url::Url;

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

struct HistoryStoreInner {
    path: PathBuf,
    entries: RwLock<Vec<HistoryEntry>>,
    dirty: AtomicBool,
    shutdown: AtomicBool,
    notify_lock: Mutex<()>,
    notify_cv: Condvar,
}

impl HistoryStoreInner {
    fn flush_if_dirty(&self) {
        if !self.dirty.swap(false, Ordering::AcqRel) {
            return;
        }
        let snapshot = self.entries.read().unwrap().clone();
        let _ = write_json_atomic_compact(&self.path, &snapshot);
    }
}

pub struct HistoryStore {
    inner: Arc<HistoryStoreInner>,
}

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
        let q = search.unwrap_or("").trim().to_ascii_lowercase();
        let cap = limit.clamp(1, MAX_HISTORY_ENTRIES);
        let entries = self.inner.entries.read().unwrap();
        entries
            .iter()
            .filter(|e| {
                q.is_empty()
                    || e.title.to_ascii_lowercase().contains(&q)
                    || e.url.to_ascii_lowercase().contains(&q)
            })
            .take(cap)
            .cloned()
            .collect()
    }

    pub fn delete(&self, id: &str) -> bool {
        {
            let mut entries = self.inner.entries.write().unwrap();
            let before = entries.len();
            entries.retain(|e| e.id != id);
            if entries.len() == before {
                return false;
            }
        }
        self.inner.dirty.store(true, Ordering::Release);
        self.flush_now();
        true
    }

    pub fn delete_domain(&self, domain: &str) -> usize {
        let target = domain.trim().trim_start_matches('.').to_ascii_lowercase();
        if target.is_empty() {
            return 0;
        }
        let removed = {
            let mut entries = self.inner.entries.write().unwrap();
            let before = entries.len();
            entries.retain(|e| {
                let Some(host) = Url::parse(&e.url)
                    .ok()
                    .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                else {
                    return true;
                };
                !(host == target || host.ends_with(&format!(".{target}")))
            });
            before.saturating_sub(entries.len())
        };
        if removed > 0 {
            self.inner.dirty.store(true, Ordering::Release);
            self.flush_now();
        }
        removed
    }

    pub fn clear(&self, range: Option<&str>) {
        let cutoff = match range.unwrap_or("all") {
            "hour" => Some(chrono::Utc::now() - chrono::Duration::hours(1)),
            "day" => Some(chrono::Utc::now() - chrono::Duration::days(1)),
            "week" => Some(chrono::Utc::now() - chrono::Duration::days(7)),
            _ => None,
        };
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

pub struct BookmarkStore {
    path: PathBuf,
    entries: RwLock<Vec<BookmarkEntry>>,
}

impl BookmarkStore {
    pub fn new(data_dir: &Path) -> Self {
        let path = data_dir.join("bookmarks.json");
        let loaded = std::fs::read_to_string(&path)
            .ok()
            .and_then(|raw| serde_json::from_str::<Vec<BookmarkEntry>>(&raw).ok())
            .unwrap_or_default();
        Self {
            path,
            entries: RwLock::new(loaded),
        }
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
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.chars().take(64).collect::<String>())
            .unwrap_or_else(|| "Bookmarks".to_string());

        let (entry, snapshot) = {
            let mut entries = self.entries.write().unwrap();
            if let Some(existing) = entries
                .iter_mut()
                .find(|b| normalize_bookmark_url(&b.url) == norm_url)
            {
                existing.title = clean_title;
                existing.folder = clean_folder;
                if favicon.is_some() {
                    existing.favicon = favicon;
                }
                let cloned = existing.clone();
                (cloned, entries.clone())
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
                (item, entries.clone())
            }
        };
        let _ = write_json_atomic(&self.path, &snapshot);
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
        let clean_folder = {
            let f = raw_folder.trim();
            if f.is_empty() {
                "Bookmarks".to_string()
            } else {
                f.chars().take(64).collect()
            }
        };

        let (updated, snapshot) = {
            let mut entries = self.entries.write().unwrap();
            let Some(item) = entries.iter_mut().find(|b| b.id == id) else {
                return Err("Bookmark not found.".to_string());
            };
            item.title = clean_title;
            item.url = clean_url;
            item.folder = clean_folder;
            (item.clone(), entries.clone())
        };
        let _ = write_json_atomic(&self.path, &snapshot);
        Ok(updated)
    }

    pub fn remove(&self, id_or_url: &str) -> bool {
        let needle = id_or_url.trim();
        let norm = normalize_bookmark_url(needle);
        let snapshot = {
            let mut entries = self.entries.write().unwrap();
            let before = entries.len();
            entries.retain(|b| b.id != needle && normalize_bookmark_url(&b.url) != norm);
            if entries.len() == before {
                return false;
            }
            entries.clone()
        };
        let _ = write_json_atomic(&self.path, &snapshot);
        true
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
        }
        let _ = write_json_atomic(&self.path, &Vec::<BookmarkEntry>::new());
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SavedSession {
    pub tabs: Vec<SavedSessionTab>,
    pub active_index: usize,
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

pub fn save_session(data_dir: &Path, tabs: &[BrowserTab], active_tab_id: Option<&str>) {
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
    let session = SavedSession {
        tabs: saved_tabs,
        active_index,
    };
    let _ = write_json_atomic(&session_file_path(data_dir), &session);
}

struct PendingSessionWrite {
    data_dir: PathBuf,
    tabs: Vec<BrowserTab>,
    active_tab_id: Option<String>,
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
                            save_session(&job.data_dir, &job.tabs, job.active_tab_id.as_deref());
                            guard = bg.pending.lock().unwrap();
                        }
                    }
                });
            writer
        })
    }
}

pub fn schedule_save_session(data_dir: PathBuf, tabs: Vec<BrowserTab>, active_tab_id: Option<String>) {
    let writer = SessionWriter::global();
    {
        let mut guard = writer.pending.lock().unwrap();
        *guard = Some(PendingSessionWrite {
            data_dir,
            tabs,
            active_tab_id,
        });
    }
    writer.cv.notify_one();
}

pub fn flush_pending_session() {
    let writer = SessionWriter::global();
    let job = writer.pending.lock().unwrap().take();
    if let Some(job) = job {
        save_session(&job.data_dir, &job.tabs, job.active_tab_id.as_deref());
    }
}

pub fn clear_session(data_dir: &Path) {
    let _ = SessionWriter::global().pending.lock().unwrap().take();
    let _ = std::fs::remove_file(session_file_path(data_dir));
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
        } else {
            "deny".to_string()
        };
        if norm_origin.is_empty()
            || !matches!(
                norm_perm.as_str(),
                "camera" | "microphone" | "location" | "notifications"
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
        ];
        save_session(&dir, &tabs, Some("tab-1"));
        let loaded = load_session(&dir).unwrap();
        assert_eq!(loaded.tabs.len(), 2);
        assert_eq!(loaded.active_index, 0);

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
}
