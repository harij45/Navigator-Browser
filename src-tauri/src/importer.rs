use crate::state::AppState;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedBrowser {
    pub id: String,
    pub name: String,
    pub profile_label: String,
    pub has_bookmarks: bool,
    pub has_history: bool,
    pub needs_permission: bool,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportReport {
    pub browser_name: String,
    pub bookmarks_imported: usize,
    pub history_imported: usize,
    pub warning: Option<String>,
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

fn chrome_time_to_rfc3339(micros_since_1601: i64) -> String {
    let unix_secs = (micros_since_1601 / 1_000_000).saturating_sub(11_644_473_600);
    chrono::DateTime::from_timestamp(unix_secs, 0)
        .unwrap_or_else(chrono::Utc::now)
        .to_rfc3339()
}

fn core_data_time_to_rfc3339(secs_since_2001: f64) -> String {
    let unix_secs = (secs_since_2001 + 978_307_200.0).floor() as i64;
    chrono::DateTime::from_timestamp(unix_secs, 0)
        .unwrap_or_else(chrono::Utc::now)
        .to_rfc3339()
}

fn firefox_time_to_rfc3339(micros_since_unix: i64) -> String {
    let unix_secs = micros_since_unix / 1_000_000;
    chrono::DateTime::from_timestamp(unix_secs, 0)
        .unwrap_or_else(chrono::Utc::now)
        .to_rfc3339()
}

pub fn parse_firefox_default_profile_path(ini: &str, firefox_dir: &Path) -> Option<PathBuf> {
    // Prefer `[Install...]` Default= entry, else first section with Default=1, else first Path=
    let mut section = String::new();
    let mut install_default: Option<String> = None;
    let mut cur_path: Option<String> = None;
    let mut cur_rel = true;
    let mut cur_is_default = false;
    let mut flagged_default: Option<(String, bool)> = None;
    let mut first_profile: Option<(String, bool)> = None;

    let flush = |cur_path: &mut Option<String>,
                 cur_rel: &mut bool,
                 cur_is_default: &mut bool,
                 flagged_default: &mut Option<(String, bool)>,
                 first_profile: &mut Option<(String, bool)>| {
        if let Some(p) = cur_path.take() {
            if *cur_is_default && flagged_default.is_none() {
                *flagged_default = Some((p.clone(), *cur_rel));
            }
            if first_profile.is_none() {
                *first_profile = Some((p, *cur_rel));
            }
        }
        *cur_rel = true;
        *cur_is_default = false;
    };

    for raw in ini.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            if section.starts_with("Profile") {
                flush(&mut cur_path, &mut cur_rel, &mut cur_is_default, &mut flagged_default, &mut first_profile);
            }
            section = line[1..line.len() - 1].trim().to_string();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        if section.starts_with("Install") && key == "Default" && !val.is_empty() {
            install_default = Some(val.to_string());
        } else if section.starts_with("Profile") {
            match key {
                "Path" if !val.is_empty() => cur_path = Some(val.to_string()),
                "IsRelative" => cur_rel = val != "0",
                "Default" => cur_is_default = val == "1",
                _ => {}
            }
        }
    }
    if section.starts_with("Profile") {
        flush(&mut cur_path, &mut cur_rel, &mut cur_is_default, &mut flagged_default, &mut first_profile);
    }

    if let Some(p) = install_default {
        return Some(firefox_dir.join(p));
    }
    if let Some((p, is_rel)) = flagged_default.or(first_profile) {
        return Some(if is_rel {
            firefox_dir.join(p)
        } else {
            PathBuf::from(p)
        });
    }
    None
}

fn find_firefox_places_db() -> Option<PathBuf> {
    let home = home_dir()?;
    let ff_dir = home.join("Library/Application Support/Firefox");
    let ini_path = ff_dir.join("profiles.ini");
    let ini = std::fs::read_to_string(&ini_path).ok()?;
    let profile_dir = parse_firefox_default_profile_path(&ini, &ff_dir)?;
    Some(profile_dir.join("places.sqlite"))
}

fn browser_paths(id: &str) -> Option<(&'static str, PathBuf, PathBuf)> {
    let home = home_dir()?;
    match id {
        "chrome" => {
            let base = home.join("Library/Application Support/Google/Chrome/Default");
            Some(("Google Chrome", base.join("Bookmarks"), base.join("History")))
        }
        "safari" => {
            let base = home.join("Library/Safari");
            Some(("Safari", base.join("Bookmarks.plist"), base.join("History.db")))
        }
        "brave" => {
            let base = home.join("Library/Application Support/BraveSoftware/Brave-Browser/Default");
            Some(("Brave", base.join("Bookmarks"), base.join("History")))
        }
        "arc" => {
            let base = home.join("Library/Application Support/Arc/User Data/Default");
            Some(("Arc", base.join("Bookmarks"), base.join("History")))
        }
        "edge" => {
            let base = home.join("Library/Application Support/Microsoft Edge/Default");
            Some(("Microsoft Edge", base.join("Bookmarks"), base.join("History")))
        }
        "firefox" => {
            let places = find_firefox_places_db()?;
            Some(("Firefox", places.clone(), places))
        }
        _ => None,
    }
}

fn file_is_readable(path: &Path) -> (bool, bool) {
    match std::fs::File::open(path) {
        Ok(_) => (true, false),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => (true, true),
        Err(_) => (false, false),
    }
}

pub fn detect_importable_browsers() -> Vec<DetectedBrowser> {
    let mut out = Vec::new();
    for id in ["safari", "chrome", "brave", "arc", "edge", "firefox"] {
        let Some((name, bm_path, hist_path)) = browser_paths(id) else {
            continue;
        };
        let (bm_exists, bm_denied) = file_is_readable(&bm_path);
        let (hist_exists, hist_denied) = file_is_readable(&hist_path);
        if !bm_exists && !hist_exists {
            continue;
        }
        let needs_permission = bm_denied || hist_denied;
        let note = if needs_permission {
            "Grant Full Disk Access to Navigator in System Settings → Privacy & Security, or export bookmarks as HTML and use Bookmarks → Import.".to_string()
        } else {
            String::new()
        };
        out.push(DetectedBrowser {
            id: id.to_string(),
            name: name.to_string(),
            profile_label: if id == "safari" {
                "Default".to_string()
            } else {
                "Default Profile".to_string()
            },
            has_bookmarks: bm_exists,
            has_history: hist_exists,
            needs_permission,
            note,
        });
    }
    out
}

pub fn parse_chromium_bookmarks_json(json_str: &str, folder_prefix: &str) -> Vec<(String, String, String)> {
    let Ok(val) = serde_json::from_str::<Value>(json_str) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    fn walk(node: &Value, folder: &str, out: &mut Vec<(String, String, String)>) {
        let Some(obj) = node.as_object() else {
            return;
        };
        let kind = obj.get("type").and_then(|v| v.as_str()).unwrap_or("");
        if kind == "url" {
            if let Some(url) = obj.get("url").and_then(|v| v.as_str()) {
                let title = obj.get("name").and_then(|v| v.as_str()).unwrap_or("");
                if url.starts_with("http://") || url.starts_with("https://") {
                    out.push((url.to_string(), title.to_string(), folder.to_string()));
                }
            }
            return;
        }
        if let Some(children) = obj.get("children").and_then(|v| v.as_array()) {
            let name = obj.get("name").and_then(|v| v.as_str()).unwrap_or("").trim();
            let next_folder = if name.is_empty() { folder } else { name };
            for child in children {
                walk(child, next_folder, out);
            }
        }
    }
    if let Some(roots) = val.get("roots").and_then(|v| v.as_object()) {
        for key in ["bookmark_bar", "other", "synced"] {
            if let Some(root) = roots.get(key) {
                walk(root, folder_prefix, &mut out);
            }
        }
    }
    out
}

pub fn parse_safari_bookmarks_json(json_str: &str, folder_prefix: &str) -> Vec<(String, String, String)> {
    let Ok(val) = serde_json::from_str::<Value>(json_str) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    fn walk(node: &Value, folder: &str, out: &mut Vec<(String, String, String)>) {
        let Some(obj) = node.as_object() else {
            return;
        };
        let kind = obj
            .get("WebBookmarkType")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        if kind == "WebBookmarkTypeLeaf" {
            if let Some(url) = obj.get("URLString").and_then(|v| v.as_str()) {
                let title = obj
                    .get("URIDictionary")
                    .and_then(|d| d.get("title"))
                    .and_then(|v| v.as_str())
                    .or_else(|| obj.get("Title").and_then(|v| v.as_str()))
                    .unwrap_or("");
                if url.starts_with("http://") || url.starts_with("https://") {
                    out.push((url.to_string(), title.to_string(), folder.to_string()));
                }
            }
            return;
        }
        if let Some(children) = obj.get("Children").and_then(|v| v.as_array()) {
            let name = obj.get("Title").and_then(|v| v.as_str()).unwrap_or("").trim();
            let next_folder = if name.is_empty() || name == "BookmarksBar" || name == "BookmarksMenu" {
                folder
            } else {
                name
            };
            for child in children {
                walk(child, next_folder, out);
            }
        }
    }
    walk(&val, folder_prefix, &mut out);
    out
}

fn copy_sqlite_temp(db_path: &Path) -> Result<PathBuf, String> {
    let stamp = uuid::Uuid::new_v4().simple().to_string();
    let tmp_base = std::env::temp_dir().join(format!("navigator-import-{stamp}.db"));
    std::fs::copy(db_path, &tmp_base)
        .map_err(|e| format!("Could not read history database: {e}"))?;
    for suffix in ["-wal", "-shm"] {
        let side = PathBuf::from(format!("{}{}", db_path.to_string_lossy(), suffix));
        if side.is_file() {
            let tmp_side = PathBuf::from(format!("{}{}", tmp_base.to_string_lossy(), suffix));
            let _ = std::fs::copy(side, tmp_side);
        }
    }
    Ok(tmp_base)
}

fn cleanup_sqlite_temp(tmp_base: &Path) {
    let _ = std::fs::remove_file(tmp_base);
    for suffix in ["-wal", "-shm"] {
        let tmp_side = PathBuf::from(format!("{}{}", tmp_base.to_string_lossy(), suffix));
        let _ = std::fs::remove_file(tmp_side);
    }
}

fn read_chromium_history(db_path: &Path) -> Result<Vec<(String, String, u32, String)>, String> {
    let tmp = copy_sqlite_temp(db_path)?;
    let query = "SELECT url, COALESCE(title, '') AS title, visit_count, last_visit_time FROM urls WHERE hidden = 0 AND (url LIKE 'http://%' OR url LIKE 'https://%') ORDER BY last_visit_time DESC LIMIT 2000;";
    let output = Command::new("/usr/bin/sqlite3")
        .args(["-readonly", "-json"])
        .arg(&tmp)
        .arg(query)
        .output();
    cleanup_sqlite_temp(&tmp);
    let output = output.map_err(|e| format!("Failed to run sqlite3: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    let rows: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap_or_default();
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(url) = row.get("url").and_then(|v| v.as_str()) else {
            continue;
        };
        let title = row.get("title").and_then(|v| v.as_str()).unwrap_or("");
        let visits = row
            .get("visit_count")
            .and_then(|v| v.as_u64())
            .unwrap_or(1) as u32;
        let ts = row
            .get("last_visit_time")
            .and_then(|v| v.as_i64())
            .map(chrome_time_to_rfc3339)
            .unwrap_or_else(|| chrono::Utc::now().to_rfc3339());
        out.push((url.to_string(), title.to_string(), visits, ts));
    }
    Ok(out)
}

fn read_safari_history(db_path: &Path) -> Result<Vec<(String, String, u32, String)>, String> {
    let tmp = copy_sqlite_temp(db_path)?;
    let query = "SELECT hi.url, COALESCE(hv.title, '') AS title, hi.visit_count, MAX(hv.visit_time) AS visit_time FROM history_items hi LEFT JOIN history_visits hv ON hv.history_item = hi.id WHERE hi.url LIKE 'http://%' OR hi.url LIKE 'https://%' GROUP BY hi.id ORDER BY visit_time DESC LIMIT 2000;";
    let output = Command::new("/usr/bin/sqlite3")
        .args(["-readonly", "-json"])
        .arg(&tmp)
        .arg(query)
        .output();
    cleanup_sqlite_temp(&tmp);
    let output = output.map_err(|e| format!("Failed to run sqlite3: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    let rows: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap_or_default();
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(url) = row.get("url").and_then(|v| v.as_str()) else {
            continue;
        };
        let title = row.get("title").and_then(|v| v.as_str()).unwrap_or("");
        let visits = row
            .get("visit_count")
            .and_then(|v| v.as_u64())
            .unwrap_or(1) as u32;
        let ts = row
            .get("visit_time")
            .and_then(|v| v.as_f64())
            .map(core_data_time_to_rfc3339)
            .unwrap_or_else(|| chrono::Utc::now().to_rfc3339());
        out.push((url.to_string(), title.to_string(), visits, ts));
    }
    Ok(out)
}

fn read_firefox_bookmarks(db_path: &Path, default_folder: &str) -> Result<Vec<(String, String, String)>, String> {
    let tmp = copy_sqlite_temp(db_path)?;
    let query = "SELECT p.url, COALESCE(b.title, '') AS title, COALESCE(parent.title, '') AS folder \
                 FROM moz_bookmarks b \
                 JOIN moz_places p ON p.id = b.fk \
                 LEFT JOIN moz_bookmarks parent ON parent.id = b.parent \
                 WHERE b.type = 1 AND (p.url LIKE 'http://%' OR p.url LIKE 'https://%');";
    let output = Command::new("/usr/bin/sqlite3")
        .args(["-readonly", "-json"])
        .arg(&tmp)
        .arg(query)
        .output();
    cleanup_sqlite_temp(&tmp);
    let output = output.map_err(|e| format!("Failed to run sqlite3: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    let rows: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap_or_default();
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(url) = row.get("url").and_then(|v| v.as_str()) else {
            continue;
        };
        let title = row.get("title").and_then(|v| v.as_str()).unwrap_or("");
        let folder_raw = row.get("folder").and_then(|v| v.as_str()).unwrap_or("").trim();
        let folder = if folder_raw.is_empty()
            || matches!(folder_raw, "toolbar" | "menu" | "unfiled" | "mobile")
        {
            default_folder
        } else {
            folder_raw
        };
        out.push((url.to_string(), title.to_string(), folder.to_string()));
    }
    Ok(out)
}

fn read_firefox_history(db_path: &Path) -> Result<Vec<(String, String, u32, String)>, String> {
    let tmp = copy_sqlite_temp(db_path)?;
    let query = "SELECT url, COALESCE(title, '') AS title, visit_count, last_visit_date \
                 FROM moz_places \
                 WHERE hidden = 0 AND last_visit_date IS NOT NULL \
                 AND (url LIKE 'http://%' OR url LIKE 'https://%') \
                 ORDER BY last_visit_date DESC LIMIT 2000;";
    let output = Command::new("/usr/bin/sqlite3")
        .args(["-readonly", "-json"])
        .arg(&tmp)
        .arg(query)
        .output();
    cleanup_sqlite_temp(&tmp);
    let output = output.map_err(|e| format!("Failed to run sqlite3: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    let rows: Vec<Value> = serde_json::from_slice(&output.stdout).unwrap_or_default();
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(url) = row.get("url").and_then(|v| v.as_str()) else {
            continue;
        };
        let title = row.get("title").and_then(|v| v.as_str()).unwrap_or("");
        let visits = row
            .get("visit_count")
            .and_then(|v| v.as_u64())
            .unwrap_or(1) as u32;
        let ts = row
            .get("last_visit_date")
            .and_then(|v| v.as_i64())
            .map(firefox_time_to_rfc3339)
            .unwrap_or_else(|| chrono::Utc::now().to_rfc3339());
        out.push((url.to_string(), title.to_string(), visits, ts));
    }
    Ok(out)
}

pub fn import_browser_data(
    state: &AppState,
    browser_id: &str,
    do_bookmarks: bool,
    do_history: bool,
) -> Result<ImportReport, String> {
    let Some((name, bm_path, hist_path)) = browser_paths(browser_id) else {
        return Err("Unsupported browser selected.".to_string());
    };
    let mut bookmarks_imported = 0usize;
    let mut history_imported = 0usize;
    let mut warnings = Vec::new();
    let folder = format!("Imported from {name}");

    if do_bookmarks && bm_path.exists() {
        if browser_id == "safari" {
            match Command::new("/usr/bin/plutil")
                .args(["-convert", "json", "-o", "-"])
                .arg(&bm_path)
                .output()
            {
                Ok(out) if out.status.success() => {
                    let json = String::from_utf8_lossy(&out.stdout);
                    let entries = parse_safari_bookmarks_json(&json, &folder);
                    let (added, _) = state.bookmarks.import_entries(entries);
                    bookmarks_imported = added;
                }
                Ok(out) => {
                    warnings.push(format!(
                        "Could not read Safari bookmarks ({}). Grant Full Disk Access or import HTML.",
                        String::from_utf8_lossy(&out.stderr).trim()
                    ));
                }
                Err(e) => warnings.push(format!("plutil failed: {e}")),
            }
        } else if browser_id == "firefox" {
            match read_firefox_bookmarks(&bm_path, &folder) {
                Ok(entries) => {
                    let (added, _) = state.bookmarks.import_entries(entries);
                    bookmarks_imported = added;
                }
                Err(e) => warnings.push(format!("Could not read Firefox bookmarks: {e}")),
            }
        } else {
            match std::fs::read_to_string(&bm_path) {
                Ok(raw) => {
                    let entries = parse_chromium_bookmarks_json(&raw, &folder);
                    let (added, _) = state.bookmarks.import_entries(entries);
                    bookmarks_imported = added;
                }
                Err(e) => warnings.push(format!("Could not read {name} bookmarks: {e}")),
            }
        }
    }

    if do_history && hist_path.exists() {
        let res = if browser_id == "safari" {
            read_safari_history(&hist_path)
        } else if browser_id == "firefox" {
            read_firefox_history(&hist_path)
        } else {
            read_chromium_history(&hist_path)
        };
        match res {
            Ok(entries) => {
                history_imported = state.history.import_entries(entries);
            }
            Err(e) => warnings.push(format!("Could not read {name} history: {e}")),
        }
    }

    Ok(ImportReport {
        browser_name: name.to_string(),
        bookmarks_imported,
        history_imported,
        warning: if warnings.is_empty() {
            None
        } else {
            Some(warnings.join(" "))
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_chromium_bookmarks_json() {
        let json = r#"{
            "roots": {
                "bookmark_bar": {
                    "type": "folder",
                    "name": "Bookmarks Bar",
                    "children": [
                        { "type": "url", "name": "Rust", "url": "https://www.rust-lang.org/" },
                        {
                            "type": "folder",
                            "name": "Dev",
                            "children": [
                                { "type": "url", "name": "GitHub", "url": "https://github.com/" },
                                { "type": "url", "name": "Bad", "url": "chrome://settings" }
                            ]
                        }
                    ]
                }
            }
        }"#;
        let items = parse_chromium_bookmarks_json(json, "Chrome");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].0, "https://www.rust-lang.org/");
        assert_eq!(items[1].2, "Dev");
    }

    #[test]
    fn parses_safari_bookmarks_plist_json() {
        let json = r#"{
            "WebBookmarkType": "WebBookmarkTypeList",
            "Title": "BookmarksBar",
            "Children": [
                {
                    "WebBookmarkType": "WebBookmarkTypeLeaf",
                    "URLString": "https://apple.com/",
                    "URIDictionary": { "title": "Apple" }
                },
                {
                    "WebBookmarkType": "WebBookmarkTypeList",
                    "Title": "Reading",
                    "Children": [
                        {
                            "WebBookmarkType": "WebBookmarkTypeLeaf",
                            "URLString": "https://webkit.org/",
                            "URIDictionary": { "title": "WebKit" }
                        }
                    ]
                }
            ]
        }"#;
        let items = parse_safari_bookmarks_json(json, "Safari");
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].1, "Apple");
        assert_eq!(items[1].2, "Reading");
    }

    #[test]
    fn converts_chrome_and_core_data_timestamps() {
        // 2024-01-01T00:00:00Z = unix 1704067200
        let chrome_ts = (1_704_067_200i64 + 11_644_473_600i64) * 1_000_000i64;
        assert!(chrome_time_to_rfc3339(chrome_ts).starts_with("2024-01-01T00:00:00"));
        let core_ts = (1_704_067_200i64 - 978_307_200i64) as f64;
        assert!(core_data_time_to_rfc3339(core_ts).starts_with("2024-01-01T00:00:00"));
        let ff_ts = 1_704_067_200i64 * 1_000_000i64;
        assert!(firefox_time_to_rfc3339(ff_ts).starts_with("2024-01-01T00:00:00"));
    }

    #[test]
    fn parses_firefox_profiles_ini_prefers_install_default() {
        let ini = r#"
[Install2656FF1E876E9973]
Default=Profiles/abc123.default-release
Locked=1

[Profile0]
Name=default
IsRelative=1
Path=Profiles/old.default
Default=1
"#;
        let base = PathBuf::from("/Users/test/Library/Application Support/Firefox");
        assert_eq!(
            parse_firefox_default_profile_path(ini, &base),
            Some(base.join("Profiles/abc123.default-release"))
        );
    }
}
