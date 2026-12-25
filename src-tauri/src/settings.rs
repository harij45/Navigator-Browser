use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const HOME_BG_MAX_BYTES: u64 = 25 * 1024 * 1024;
const HOME_BG_STEM: &str = "home-background";
const HOME_BG_EXTS: &[&str] = &[
    "png", "jpg", "jpeg", "webp", "gif", "avif", "bmp", "tif", "tiff", "heic", "heif",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct PermissionSettings {
    pub camera: String,        // "deny" | "ask"
    pub microphone: String,    // "deny" | "ask"
    pub location: String,      // "deny" | "ask"
    pub notifications: String, // "deny" | "ask"
}

impl Default for PermissionSettings {
    fn default() -> Self {
        Self {
            camera: "deny".to_string(),
            microphone: "deny".to_string(),
            location: "deny".to_string(),
            notifications: "deny".to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct WebExtensionRecord {
    pub id: String,
    pub name: String,
    pub version: String,
    pub manifest_version: u8,
    pub description: String,
    pub enabled: bool,
    pub has_dnr: bool,
    pub uses_web_request: bool,
    pub path: String, // filename or folder name inside data_dir/web-extensions/
    pub warning: String,
    pub store_source: String, // "local" | "chrome" | "url"
    pub store_id: String,     // Chrome 32-char extension ID
    pub has_options_page: bool,
    pub pinned: bool, // only shown on toolbar when explicitly pinned by user
    #[serde(default)]
    pub allowed_in_private: bool, // run content scripts/APIs in private windows (Chrome-style opt-in)
    pub normalized_notes: Vec<String>,
}

impl Default for WebExtensionRecord {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            version: String::new(),
            manifest_version: 3,
            description: String::new(),
            enabled: true,
            has_dnr: false,
            uses_web_request: false,
            path: String::new(),
            warning: String::new(),
            store_source: "local".to_string(),
            store_id: String::new(),
            has_options_page: false,
            pinned: false,
            allowed_in_private: false,
            normalized_notes: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct ExtensionSettings {
    pub experimental_web_extensions: bool,
    pub web_extensions: Vec<WebExtensionRecord>,
}

impl Default for ExtensionSettings {
    fn default() -> Self {
        Self {
            experimental_web_extensions: false,
            web_extensions: Vec::new(),
        }
    }
}

impl ExtensionSettings {
    pub fn sanitize(&mut self) {
        // Sanitize WebExtension records (prevent path traversal)
        self.web_extensions.retain(|ext| {
            let p = ext.path.trim();
            !ext.id.trim().is_empty()
                && !p.is_empty()
                && !p.contains('/')
                && !p.contains('\\')
                && !p.contains("..")
        });
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct DownloadSettings {
    pub download_dir: String,      // "" => system ~/Downloads
    pub ask_where_to_save: bool,   // false => save directly
    pub show_download_toast: bool, // true => show top-right progress flyout
    pub toast_auto_hide_secs: u32, // 0 = stay open, otherwise 3..=30 (default 5)
}

impl Default for DownloadSettings {
    fn default() -> Self {
        Self {
            download_dir: String::new(),
            ask_where_to_save: false,
            show_download_toast: true,
            toast_auto_hide_secs: 5,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct BrowserSettings {
    // 1. Browser
    pub search_engine: String, // "duckduckgo" | "google" | "brave" | "bing" | "kagi"
    pub search_suggestions: bool,
    pub user_agent_mode: String, // "safari" | "custom"
    pub custom_user_agent: String,
    pub default_zoom: f64, // 0.75 ..= 1.50
    pub allow_pip_and_fullscreen: bool,
    pub restore_session: bool,
    pub permissions: PermissionSettings,

    // 2. Extensions (also reads the legacy "adblock" key to keep installed extensions)
    #[serde(alias = "adblock")]
    pub extensions: ExtensionSettings,

    // 3. Accounts & sessions
    pub keep_signed_in: bool,
    pub separate_profiles: bool,

    // 4. Performance
    pub max_alive_webviews: usize, // 0 = unlimited, or 1..=12
    pub tab_sleep_minutes: u32,    // 0 = off, or 1..=240 minutes
    pub suspend_hidden_browser: bool,
    pub pause_media_on_blur: bool,
    pub cache_size_limit_mb: u32, // 0 = unlimited

    // 5. Downloads
    pub downloads: DownloadSettings,

    // 6. Appearance
    pub theme: String, // "system" | "dark" | "light"
    pub show_bookmarks_bar: bool,
    pub home_background_image: String, // stored filename inside data_dir ("" => none)
    pub home_background_name: String,  // original display filename ("" => none)

    // 7. Privacy & Security
    pub content_blocker_enabled: bool,
    pub content_blocker_allowlist: Vec<String>,
    pub https_only_mode: bool,

    // 8. Updates
    pub update_repo: String, // "owner/repo" on GitHub Releases
}

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            search_engine: "duckduckgo".to_string(),
            search_suggestions: true,
            user_agent_mode: "safari".to_string(),
            custom_user_agent: String::new(),
            default_zoom: 1.0,
            allow_pip_and_fullscreen: true,
            restore_session: true,
            permissions: PermissionSettings::default(),
            extensions: ExtensionSettings::default(),
            keep_signed_in: true,
            separate_profiles: false,
            max_alive_webviews: 5,
            tab_sleep_minutes: 0,
            suspend_hidden_browser: true,
            pause_media_on_blur: true,
            cache_size_limit_mb: 500,
            downloads: DownloadSettings::default(),
            theme: "dark".to_string(),
            show_bookmarks_bar: false,
            home_background_image: String::new(),
            home_background_name: String::new(),
            content_blocker_enabled: true,
            content_blocker_allowlist: Vec::new(),
            https_only_mode: false,
            update_repo: String::new(),
        }
    }
}

impl BrowserSettings {
    pub fn sanitize(&mut self) {
        if !matches!(
            self.search_engine.as_str(),
            "duckduckgo" | "google" | "brave" | "bing" | "kagi"
        ) {
            self.search_engine = "duckduckgo".to_string();
        }
        if self.user_agent_mode != "custom" {
            self.user_agent_mode = "safari".to_string();
        }
        self.custom_user_agent = self.custom_user_agent.trim().chars().take(512).collect();
        self.default_zoom = (self.default_zoom.clamp(0.75, 1.50) * 100.0).round() / 100.0;

        let norm_perm = |v: &str| -> String {
            if v.eq_ignore_ascii_case("ask") {
                "ask".to_string()
            } else {
                "deny".to_string()
            }
        };
        self.permissions.camera = norm_perm(&self.permissions.camera);
        self.permissions.microphone = norm_perm(&self.permissions.microphone);
        self.permissions.location = norm_perm(&self.permissions.location);
        self.permissions.notifications = norm_perm(&self.permissions.notifications);
        self.extensions.sanitize();

        if self.max_alive_webviews > 12 {
            self.max_alive_webviews = 12;
        }
        if self.tab_sleep_minutes > 240 {
            self.tab_sleep_minutes = 240;
        }
        if self.cache_size_limit_mb > 10240 {
            self.cache_size_limit_mb = 10240;
        }
        self.downloads.download_dir = self
            .downloads
            .download_dir
            .trim()
            .chars()
            .take(512)
            .collect();
        if self.downloads.toast_auto_hide_secs > 30 {
            self.downloads.toast_auto_hide_secs = 30;
        }
        if !matches!(self.theme.as_str(), "system" | "dark" | "light") {
            self.theme = "dark".to_string();
        }
        {
            let mut seen = std::collections::HashSet::new();
            let mut clean_list = Vec::new();
            for raw in &self.content_blocker_allowlist {
                let h = raw
                    .trim()
                    .trim_start_matches("http://")
                    .trim_start_matches("https://")
                    .split('/')
                    .next()
                    .unwrap_or("")
                    .trim()
                    .trim_start_matches('.')
                    .trim_end_matches('.')
                    .to_ascii_lowercase();
                if h.is_empty()
                    || h.len() > 253
                    || h.chars().any(|c| c.is_whitespace() || c == '\\' || c == '*')
                {
                    continue;
                }
                if seen.insert(h.clone()) {
                    clean_list.push(h);
                    if clean_list.len() >= 500 {
                        break;
                    }
                }
            }
            self.content_blocker_allowlist = clean_list;
        }
        self.home_background_image = sanitize_home_bg_stored_name(&self.home_background_image)
            .unwrap_or_default();
        self.home_background_name = if self.home_background_image.is_empty() {
            String::new()
        } else {
            self.home_background_name
                .trim()
                .chars()
                .take(256)
                .collect()
        };
        self.update_repo = crate::updater::sanitize_github_repo(&self.update_repo);
    }

    pub fn effective_user_agent<'a>(&'a self, safari_default: &'a str) -> &'a str {
        if self.user_agent_mode == "custom" && !self.custom_user_agent.trim().is_empty() {
            self.custom_user_agent.trim()
        } else {
            safari_default
        }
    }

    pub fn build_search_url(engine: &str, query: &str) -> Result<url::Url, String> {
        let base = match engine {
            "google" => "https://www.google.com/search",
            "brave" => "https://search.brave.com/search",
            "bing" => "https://www.bing.com/search",
            "kagi" => "https://kagi.com/search",
            _ => "https://duckduckgo.com/",
        };
        url::Url::parse_with_params(base, &[("q", query.trim())])
            .map_err(|_| "Could not build search URL.".to_string())
    }
}

pub fn home_background_mime(ext: &str) -> Option<&'static str> {
    match ext.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "webp" => Some("image/webp"),
        "gif" => Some("image/gif"),
        "avif" => Some("image/avif"),
        "bmp" => Some("image/bmp"),
        "tif" | "tiff" => Some("image/tiff"),
        "heic" => Some("image/heic"),
        "heif" => Some("image/heif"),
        _ => None,
    }
}

fn sanitize_home_bg_stored_name(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.contains('/') || trimmed.contains('\\') || trimmed.contains("..")
    {
        return None;
    }
    let (stem, ext) = trimmed.rsplit_once('.')?;
    if stem != HOME_BG_STEM {
        return None;
    }
    let ext_lower = ext.to_ascii_lowercase();
    if home_background_mime(&ext_lower).is_none() {
        return None;
    }
    Some(format!("{HOME_BG_STEM}.{ext_lower}"))
}

pub fn remove_home_background_files(data_dir: &Path) {
    for ext in HOME_BG_EXTS {
        let candidate = data_dir.join(format!("{HOME_BG_STEM}.{ext}"));
        if candidate.exists() {
            let _ = std::fs::remove_file(candidate);
        }
    }
}

pub fn save_home_background(data_dir: &Path, source_path: &Path) -> Result<(String, String), String> {
    let meta = std::fs::metadata(source_path)
        .map_err(|_| "Selected image file could not be accessed.".to_string())?;
    if !meta.is_file() {
        return Err("Please select an image file.".to_string());
    }
    if meta.len() == 0 {
        return Err("Selected image file is empty.".to_string());
    }
    if meta.len() > HOME_BG_MAX_BYTES {
        return Err("Image is too large (maximum 25 MB).".to_string());
    }
    let ext = source_path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default();
    if home_background_mime(&ext).is_none() {
        return Err(
            "Unsupported image format. Choose PNG, JPEG, WebP, GIF, AVIF, BMP, TIFF, or HEIC."
                .to_string(),
        );
    }
    let display_name = source_path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.trim().chars().take(256).collect::<String>())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| format!("background.{ext}"));

    std::fs::create_dir_all(data_dir).map_err(|e| e.to_string())?;
    let stored_name = format!("{HOME_BG_STEM}.{ext}");
    let dest_path = data_dir.join(&stored_name);

    // Copy to a unique temporary path first so concurrent saves never race and previous wallpaper remains intact.
    let tmp_path = data_dir.join(format!(
        ".{HOME_BG_STEM}.{}.tmp",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::copy(source_path, &tmp_path).map_err(|e| format!("Could not save image: {e}"))?;
    remove_home_background_files(data_dir);
    if let Err(e) = std::fs::rename(&tmp_path, &dest_path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!("Could not finalize image: {e}"));
    }

    Ok((stored_name, display_name))
}

pub fn load_home_background_data_url(data_dir: &Path, stored_name: &str) -> Option<String> {
    let clean = sanitize_home_bg_stored_name(stored_name)?;
    let (_, ext) = clean.rsplit_once('.')?;
    let mime = home_background_mime(ext)?;
    let path = data_dir.join(&clean);
    let meta = std::fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > HOME_BG_MAX_BYTES {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    Some(format!("data:{mime};base64,{encoded}"))
}

pub fn settings_file_path(data_dir: &Path) -> PathBuf {
    data_dir.join("browser-settings.json")
}

pub fn load_browser_settings(data_dir: &Path) -> BrowserSettings {
    let path = settings_file_path(data_dir);
    let Ok(raw) = std::fs::read_to_string(&path) else {
        return BrowserSettings::default();
    };
    let mut parsed: BrowserSettings = serde_json::from_str(&raw).unwrap_or_default();
    parsed.sanitize();
    parsed
}

pub fn save_browser_settings(data_dir: &Path, settings: &BrowserSettings) -> Result<(), String> {
    let _ = std::fs::create_dir_all(data_dir);
    let path = settings_file_path(data_dir);
    let mut clean = settings.clone();
    clean.sanitize();
    let json = serde_json::to_string_pretty(&clean).map_err(|e| e.to_string())?;
    let tmp = data_dir.join(format!(
        ".browser-settings.{}.tmp",
        uuid::Uuid::new_v4().simple()
    ));
    if std::fs::write(&tmp, &json).is_ok() {
        if std::fs::rename(&tmp, &path).is_ok() {
            return Ok(());
        }
        let _ = std::fs::remove_file(&tmp);
    }
    std::fs::write(&path, json).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_settings_defaults_and_sanitize() {
        let mut s = BrowserSettings::default();
        assert_eq!(s.search_engine, "duckduckgo");
        assert!(s.search_suggestions);
        assert_eq!(s.user_agent_mode, "safari");
        assert_eq!(s.default_zoom, 1.0);
        assert!(s.allow_pip_and_fullscreen);
        assert_eq!(s.permissions.camera, "deny");
        assert_eq!(s.permissions.microphone, "deny");
        assert_eq!(s.permissions.location, "deny");
        assert_eq!(s.permissions.notifications, "deny");
        assert_eq!(s.max_alive_webviews, 5);
        assert!(s.suspend_hidden_browser);
        assert!(s.pause_media_on_blur);

        s.search_engine = "unknown".to_string();
        s.default_zoom = 4.0;
        s.max_alive_webviews = 99;
        s.permissions.camera = "ASK".to_string();
        s.permissions.location = "invalid".to_string();
        s.sanitize();

        assert_eq!(s.search_engine, "duckduckgo");
        assert_eq!(s.default_zoom, 1.5);
        assert_eq!(s.max_alive_webviews, 12);
        assert_eq!(s.permissions.camera, "ask");
        assert_eq!(s.permissions.location, "deny");
    }

    #[test]
    fn browser_settings_roundtrip_and_effective_ua() {
        let dir = std::env::temp_dir().join(format!("wb-settings-test-{}", uuid::Uuid::new_v4()));
        let mut s = BrowserSettings::default();
        s.user_agent_mode = "custom".to_string();
        s.custom_user_agent = "CustomAgent/1.0".to_string();
        s.default_zoom = 1.25;
        s.max_alive_webviews = 0;
        save_browser_settings(&dir, &s).unwrap();

        let loaded = load_browser_settings(&dir);
        assert_eq!(loaded.default_zoom, 1.25);
        assert_eq!(loaded.max_alive_webviews, 0);
        assert_eq!(
            loaded.effective_user_agent("SafariDefault"),
            "CustomAgent/1.0"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn home_background_save_load_remove_and_sanitize() {
        let dir = std::env::temp_dir().join(format!("wb-homebg-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("my-wall.png");
        let png_bytes = [0x89u8, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        std::fs::write(&src, png_bytes).unwrap();

        let (stored, display) = save_home_background(&dir, &src).unwrap();
        assert_eq!(stored, "home-background.png");
        assert_eq!(display, "my-wall.png");

        let data_url = load_home_background_data_url(&dir, &stored).unwrap();
        assert!(data_url.starts_with("data:image/png;base64,"));

        // Replacing with a different extension removes the old stored file.
        let src_jpg = dir.join("photo.JPG");
        std::fs::write(&src_jpg, [0xffu8, 0xd8, 0xff, 0xe0]).unwrap();
        let (stored2, display2) = save_home_background(&dir, &src_jpg).unwrap();
        assert_eq!(stored2, "home-background.jpg");
        assert_eq!(display2, "photo.JPG");
        assert!(!dir.join("home-background.png").exists());
        assert!(load_home_background_data_url(&dir, "../etc/passwd").is_none());

        // Unsupported extension is rejected without deleting existing background.
        let bad = dir.join("notes.txt");
        std::fs::write(&bad, b"hello").unwrap();
        assert!(save_home_background(&dir, &bad).is_err());
        assert!(dir.join("home-background.jpg").exists());

        let mut s = BrowserSettings::default();
        s.home_background_image = "../home-background.jpg".to_string();
        s.home_background_name = "secret.jpg".to_string();
        s.sanitize();
        assert_eq!(s.home_background_image, "");
        assert_eq!(s.home_background_name, "");

        remove_home_background_files(&dir);
        assert!(load_home_background_data_url(&dir, &stored2).is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_adblock_key_keeps_installed_extensions() {
        let legacy_json = r#"{
            "adblock": {
                "enabled": true,
                "experimentalWebExtensions": true,
                "webExtensions": [{"id": "ext-abc", "name": "X", "path": "ext-abc"}]
            }
        }"#;
        let mut parsed: BrowserSettings = serde_json::from_str(legacy_json).unwrap();
        parsed.sanitize();
        assert!(parsed.extensions.experimental_web_extensions);
        assert_eq!(parsed.extensions.web_extensions.len(), 1);
    }
}
