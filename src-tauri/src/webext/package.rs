use super::compat::ensure_extension_compat_files;
use crate::settings::WebExtensionRecord;
use std::path::{Path, PathBuf};

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dst).map_err(|e| format!("Failed to create directory: {e}"))?;
    let entries =
        std::fs::read_dir(src).map_err(|e| format!("Failed to read extension folder: {e}"))?;
    for entry_res in entries {
        let entry = entry_res.map_err(|e| e.to_string())?;
        let file_type = entry.file_type().map_err(|e| e.to_string())?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if file_type.is_symlink() {
            continue;
        } else if file_type.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else if file_type.is_file() {
            std::fs::copy(&from, &to)
                .map_err(|e| format!("Failed to copy extension file: {e}"))?;
        }
    }
    Ok(())
}

/// Resolves a directory containing `manifest.json` (handling the common single top-level wrapper
/// folder created when extracting archives from GitHub / Chrome Web Store exports).
fn find_manifest_root(dir: &Path) -> Option<PathBuf> {
    if dir.join("manifest.json").is_file() {
        return Some(dir.to_path_buf());
    }
    let entries = std::fs::read_dir(dir).ok()?;
    let mut subdirs: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "__MACOSX" {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            subdirs.push(path);
        }
    }
    if subdirs.len() == 1 && subdirs[0].join("manifest.json").is_file() {
        return Some(subdirs[0].clone());
    }
    None
}

fn resolve_i18n_message(root: &Path, manifest: &serde_json::Value, raw: &str) -> String {
    let trimmed = raw.trim();
    if !(trimmed.starts_with("__MSG_") && trimmed.ends_with("__")) {
        return trimmed.to_string();
    }
    let key = &trimmed[6..trimmed.len() - 2];
    if key.is_empty() {
        return String::new();
    }
    let default_locale = manifest
        .get("default_locale")
        .and_then(|v| v.as_str())
        .map(|s| s.trim())
        .filter(|s| !s.is_empty());
    let mut locales: Vec<String> = Vec::new();
    if let Some(loc) = default_locale {
        locales.push(loc.to_string());
    }
    for fb in ["en", "en_US", "en-US"] {
        if !locales.iter().any(|l| l.eq_ignore_ascii_case(fb)) {
            locales.push(fb.to_string());
        }
    }
    for loc in locales {
        let msg_path = root.join("_locales").join(&loc).join("messages.json");
        let Ok(raw_json) = std::fs::read_to_string(&msg_path) else {
            continue;
        };
        let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&raw_json) else {
            continue;
        };
        if let Some(obj) = parsed.as_object() {
            for (k, v) in obj {
                if k.eq_ignore_ascii_case(key) {
                    if let Some(msg) = v.get("message").and_then(|m| m.as_str()) {
                        let clean = msg.trim();
                        if !clean.is_empty() {
                            return clean.to_string();
                        }
                    }
                }
            }
        }
    }
    String::new()
}

const MAX_EXTENSION_ARCHIVE_BYTES: usize = 100 * 1024 * 1024; // 100 MB compressed ceiling
const MAX_EXTENSION_EXTRACTED_BYTES: u64 = 250 * 1024 * 1024; // 250 MB decompressed ceiling
const MAX_EXTENSION_ENTRY_BYTES: u64 = 100 * 1024 * 1024; // 100 MB per file
const MAX_EXTENSION_ARCHIVE_ENTRIES: usize = 10_000;

pub(super) fn is_safe_zip_entry_name(name: &str) -> bool {
    if name.is_empty() || name.contains('\0') || name.starts_with('/') || name.starts_with('\\') {
        return false;
    }
    if name.len() >= 2 && name.as_bytes()[1] == b':' {
        return false;
    }
    for part in name.split(['/', '\\']) {
        if part == ".." {
            return false;
        }
    }
    true
}

/// Validates a ZIP file's Central Directory before extraction to block Zip Slip (`../`),
/// absolute paths, symlinks (`S_IFLNK`), and decompression bombs.
pub fn validate_zip_bytes_safety(bytes: &[u8]) -> Result<(), String> {
    if bytes.len() < 22 {
        return Err("Archive is too small to be a valid ZIP.".to_string());
    }
    // Locate End of Central Directory (PK\x05\x06) within the trailing 64 KiB + 22 bytes
    let search_start = bytes.len().saturating_sub(65_557);
    let eocd_rel = bytes[search_start..]
        .windows(4)
        .rposition(|w| w == b"PK\x05\x06")
        .ok_or_else(|| "ZIP End-of-Central-Directory record not found.".to_string())?;
    let eocd = search_start + eocd_rel;
    if eocd + 22 > bytes.len() {
        return Err("Truncated ZIP End-of-Central-Directory record.".to_string());
    }

    let entry_count = u16::from_le_bytes([bytes[eocd + 10], bytes[eocd + 11]]) as usize;
    let cd_size = u32::from_le_bytes([
        bytes[eocd + 12],
        bytes[eocd + 13],
        bytes[eocd + 14],
        bytes[eocd + 15],
    ]) as usize;
    let cd_offset = u32::from_le_bytes([
        bytes[eocd + 16],
        bytes[eocd + 17],
        bytes[eocd + 18],
        bytes[eocd + 19],
    ]) as usize;

    if entry_count > MAX_EXTENSION_ARCHIVE_ENTRIES {
        return Err(format!(
            "Extension archive contains too many files ({entry_count} > {MAX_EXTENSION_ARCHIVE_ENTRIES})."
        ));
    }
    let cd_end = cd_offset
        .checked_add(cd_size)
        .ok_or_else(|| "Invalid ZIP central directory bounds.".to_string())?;
    if cd_end > eocd {
        return Err("ZIP central directory extends past archive end.".to_string());
    }

    let mut pos = cd_offset;
    let mut total_uncompressed: u64 = 0;
    let mut seen_entries: usize = 0;

    while pos < cd_end {
        if pos + 46 > cd_end || &bytes[pos..pos + 4] != b"PK\x01\x02" {
            return Err("Corrupted ZIP central directory entry.".to_string());
        }
        seen_entries += 1;
        if seen_entries > MAX_EXTENSION_ARCHIVE_ENTRIES {
            return Err("Extension archive exceeds maximum file count.".to_string());
        }
        let version_made_by = u16::from_le_bytes([bytes[pos + 4], bytes[pos + 5]]);
        let uncompressed = u32::from_le_bytes([
            bytes[pos + 24],
            bytes[pos + 25],
            bytes[pos + 26],
            bytes[pos + 27],
        ]) as u64;
        let name_len = u16::from_le_bytes([bytes[pos + 28], bytes[pos + 29]]) as usize;
        let extra_len = u16::from_le_bytes([bytes[pos + 30], bytes[pos + 31]]) as usize;
        let comment_len = u16::from_le_bytes([bytes[pos + 32], bytes[pos + 33]]) as usize;
        let ext_attrs = u32::from_le_bytes([
            bytes[pos + 38],
            bytes[pos + 39],
            bytes[pos + 40],
            bytes[pos + 41],
        ]);

        let name_start = pos + 46;
        let name_end = name_start
            .checked_add(name_len)
            .ok_or_else(|| "ZIP entry name overflow.".to_string())?;
        if name_end > cd_end {
            return Err("Truncated ZIP entry name.".to_string());
        }
        let name = std::str::from_utf8(&bytes[name_start..name_end])
            .map_err(|_| "ZIP entry contains invalid UTF-8 filename.".to_string())?;
        if !is_safe_zip_entry_name(name) {
            return Err(format!(
                "Extension archive blocked: unsafe path '{name}'."
            ));
        }

        // Reject Unix symlinks (version_made_by upper byte == 3 (Unix) and S_IFMT == S_IFLNK 0o120000)
        if (version_made_by >> 8) == 3 {
            let unix_mode = (ext_attrs >> 16) & 0o170000;
            if unix_mode == 0o120000 {
                return Err(format!(
                    "Extension archive blocked: symlink entry '{name}' is not allowed."
                ));
            }
        }

        if uncompressed > MAX_EXTENSION_ENTRY_BYTES {
            return Err(format!(
                "Extension archive blocked: file '{name}' exceeds 100 MB limit."
            ));
        }
        total_uncompressed = total_uncompressed.saturating_add(uncompressed);
        if total_uncompressed > MAX_EXTENSION_EXTRACTED_BYTES {
            return Err(
                "Extension archive blocked: extracted size exceeds 250 MB safety limit.".to_string(),
            );
        }

        pos = name_end
            .checked_add(extra_len)
            .and_then(|v| v.checked_add(comment_len))
            .ok_or_else(|| "ZIP central directory offset overflow.".to_string())?;
    }

    Ok(())
}

fn scrub_extracted_symlinks(dir: &Path) -> Result<(), String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if ft.is_symlink() {
            let _ = std::fs::remove_file(&path);
            return Err("Extension archive contained a disallowed symlink.".to_string());
        } else if ft.is_dir() {
            scrub_extracted_symlinks(&path)?;
        }
    }
    Ok(())
}

/// Strips a Chrome CRX2 or CRX3 header and returns the embedded ZIP payload.
/// If the input is already a raw ZIP (`PK\x03\x04`), returns it directly.
pub fn extract_crx_zip_payload(bytes: &[u8]) -> Result<&[u8], String> {
    if bytes.len() < 16 {
        return Err("Extension archive is too small or empty.".to_string());
    }
    if bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06") {
        return Ok(bytes);
    }
    if !bytes.starts_with(b"Cr24") {
        return Err("Not a valid .crx, .xpi, or .zip extension archive.".to_string());
    }

    let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
    let zip_offset: usize = match version {
        3 => {
            let header_size = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
            12usize
                .checked_add(header_size)
                .ok_or_else(|| "Corrupted CRX3 header size.".to_string())?
        }
        2 => {
            let pub_key_len = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
            let sig_len = u32::from_le_bytes([bytes[12], bytes[13], bytes[14], bytes[15]]) as usize;
            16usize
                .checked_add(pub_key_len)
                .and_then(|v| v.checked_add(sig_len))
                .ok_or_else(|| "Corrupted CRX2 header length.".to_string())?
        }
        other => {
            return Err(format!("Unsupported CRX format version {other}."));
        }
    };

    if zip_offset >= bytes.len() {
        return Err("CRX header extends past end of file.".to_string());
    }
    let slice = &bytes[zip_offset..];
    if slice.starts_with(b"PK") {
        return Ok(slice);
    }
    // Some CRX packages include a few padding bytes before the ZIP signature.
    let search_end = (zip_offset + 64).min(bytes.len());
    if let Some(rel) = bytes[zip_offset..search_end]
        .windows(4)
        .position(|w| w == b"PK\x03\x04")
    {
        return Ok(&bytes[zip_offset + rel..]);
    }
    Err("Could not locate ZIP payload inside CRX archive.".to_string())
}

fn extract_zip_to_dir(zip_path: &Path, dest_dir: &Path) -> Result<(), String> {
    let meta = std::fs::metadata(zip_path)
        .map_err(|e| format!("Failed to read extension archive: {e}"))?;
    if meta.len() as usize > MAX_EXTENSION_ARCHIVE_BYTES {
        return Err("Extension archive exceeds the 100 MB size limit.".to_string());
    }
    let raw_zip = std::fs::read(zip_path)
        .map_err(|e| format!("Failed to read extension archive: {e}"))?;
    validate_zip_bytes_safety(&raw_zip)?;

    std::fs::create_dir_all(dest_dir)
        .map_err(|e| format!("Failed to create extension directory: {e}"))?;
    let status = std::process::Command::new("/usr/bin/unzip")
        .arg("-q")
        .arg("-o")
        .arg(zip_path)
        .arg("-d")
        .arg(dest_dir)
        .status()
        .map_err(|e| format!("Failed to run unzip: {e}"))?;
    if !status.success() {
        let _ = std::fs::remove_dir_all(dest_dir);
        return Err("Failed to extract extension archive.".to_string());
    }
    if let Err(err) = scrub_extracted_symlinks(dest_dir) {
        let _ = std::fs::remove_dir_all(dest_dir);
        return Err(err);
    }
    Ok(())
}

fn extract_archive_bytes_to_dir(bytes: &[u8], dest_dir: &Path) -> Result<(), String> {
    if bytes.len() > MAX_EXTENSION_ARCHIVE_BYTES {
        return Err("Extension archive exceeds the 100 MB size limit.".to_string());
    }
    let zip_payload = extract_crx_zip_payload(bytes)?;
    let parent = dest_dir
        .parent()
        .ok_or_else(|| "Invalid extraction path.".to_string())?;
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("Failed to create extension parent directory: {e}"))?;
    let tmp_zip = parent.join(format!("tmp-{}.zip", uuid::Uuid::new_v4().simple()));
    std::fs::write(&tmp_zip, zip_payload)
        .map_err(|e| format!("Failed to stage extension archive: {e}"))?;
    let res = extract_zip_to_dir(&tmp_zip, dest_dir);
    let _ = std::fs::remove_file(&tmp_zip);
    res
}

fn extract_archive_file_to_dir(source_path: &Path, dest_dir: &Path) -> Result<(), String> {
    let ext_lower = source_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if ext_lower == "crx" {
        let bytes = std::fs::read(source_path)
            .map_err(|e| format!("Failed to read CRX archive: {e}"))?;
        return extract_archive_bytes_to_dir(&bytes, dest_dir);
    }
    // Check magic bytes in case a CRX file has a .zip extension or vice-versa.
    if let Ok(mut f) = std::fs::File::open(source_path) {
        use std::io::Read as _;
        let mut magic = [0u8; 4];
        if f.read_exact(&mut magic).is_ok() && &magic == b"Cr24" {
            let bytes = std::fs::read(source_path)
                .map_err(|e| format!("Failed to read CRX archive: {e}"))?;
            return extract_archive_bytes_to_dir(&bytes, dest_dir);
        }
    }
    extract_zip_to_dir(source_path, dest_dir)
}

fn is_supported_wk_permission(perm: &str) -> bool {
    matches!(
        perm,
        "activeTab"
            | "alarms"
            | "clipboardWrite"
            | "contextMenus"
            | "cookies"
            | "declarativeNetRequest"
            | "declarativeNetRequestFeedback"
            | "declarativeNetRequestWithHostAccess"
            | "menus"
            | "nativeMessaging"
            | "scripting"
            | "storage"
            | "tabs"
            | "unlimitedStorage"
            | "webNavigation"
            | "webRequest"
    )
}

fn is_host_match_pattern(entry: &str) -> bool {
    entry == "<all_urls>"
        || entry.contains("://")
        || entry.starts_with("http:")
        || entry.starts_with("https:")
        || entry.starts_with("file:")
        || entry.starts_with("*:")
}

/// Normalizes Chrome `manifest.json` quirks so Apple's `WKWebExtension` loads
/// the widest possible set of extensions cleanly without spurious manifest errors.
/// Returns a human-readable list of adjustments applied (empty if unchanged).
pub fn normalize_manifest_for_wkwebextension(manifest: &mut serde_json::Value) -> Vec<String> {
    let mut notes: Vec<String> = Vec::new();
    let Some(root) = manifest.as_object_mut() else {
        return notes;
    };

    let mv = root
        .get("manifest_version")
        .and_then(|v| v.as_u64())
        .unwrap_or(0);

    // 1. Strip Chromium- and Firefox-only metadata keys that trigger WKWebExtension warnings/errors.
    const STRIP_TOP_KEYS: &[&str] = &[
        "update_url",
        "key",
        "minimum_chrome_version",
        "minimum_opera_version",
        "minimum_firefox_version",
        "differential_fingerprint",
        "offline_enabled",
        "nacl_modules",
        "platforms",
        "trial_tokens",
        "chrome_settings_overrides",
        "side_panel",
        "omnibox",
        "devtools_page",
        "tts_engine",
        "input_components",
        "file_browser_handlers",
        "file_system_provider_capabilities",
        "import",
        "export",
        "browser_specific_settings",
        "applications",
        "sidebar_action",
        "theme",
        "theme_experiment",
        "experiment_apis",
        "protocol_handlers",
        "dictionaries",
        "l10n_resources",
        "user_scripts",
    ];
    let mut stripped_keys: Vec<&str> = Vec::new();
    for k in STRIP_TOP_KEYS {
        if root.remove(*k).is_some() {
            stripped_keys.push(*k);
        }
    }
    if !stripped_keys.is_empty() {
        notes.push(format!(
            "Stripped unsupported manifest keys ({})",
            stripped_keys.join(", ")
        ));
    }

    // 2. WebKit only supports "spanning" or "not_allowed" for incognito (not "split").
    if let Some(incognito) = root.get("incognito").and_then(|v| v.as_str()) {
        if incognito.eq_ignore_ascii_case("split") {
            root.insert(
                "incognito".to_string(),
                serde_json::Value::String("spanning".to_string()),
            );
            notes.push("Changed incognito mode from 'split' to 'spanning'".to_string());
        }
    }

    // 3. Normalize background declarations for MV2 and MV3.
    if let Some(bg) = root.get_mut("background").and_then(|v| v.as_object_mut()) {
        if mv == 2 {
            // macOS WKWebExtension natively supports persistent MV2 background pages
            // (`WKWebExtensionErrorInvalidBackgroundPersistence` only applies to iOS/iPadOS/visionOS).
            // Keeping `persistent: true` prevents WebKit from unloading extensions like
            // uBlock Origin MV2 and wiping their in-memory filter engines and dynamic registrations.
            #[cfg(not(target_os = "macos"))]
            if bg.get("persistent").and_then(|v| v.as_bool()) == Some(true) {
                bg.insert("persistent".to_string(), serde_json::Value::Bool(false));
                notes.push("Converted MV2 persistent background page to event page".to_string());
            }
            // MV2 must not mix service_worker with scripts/page
            if (bg.contains_key("scripts") || bg.contains_key("page"))
                && bg.remove("service_worker").is_some()
            {
                notes.push("Removed redundant MV2 background.service_worker key".to_string());
            }
        } else if mv == 3 {
            if bg.remove("persistent").is_some() {
                notes.push("Removed invalid MV3 background.persistent key".to_string());
            }
            // Cross-browser MV3 extensions sometimes specify BOTH
            // `service_worker` and `scripts`/`page`; WKWebExtension rejects having both.
            if bg.contains_key("service_worker") {
                let removed_scripts = bg.remove("scripts").is_some();
                let removed_page = bg.remove("page").is_some();
                if removed_scripts || removed_page {
                    notes.push(
                        "Preferred MV3 background.service_worker over dual scripts/page"
                            .to_string(),
                    );
                }
            }
        }
    }

    // 4. Normalize MV3 action key conflicts.
    if mv == 3 {
        if root.contains_key("action") {
            let mut removed = Vec::new();
            if root.remove("browser_action").is_some() {
                removed.push("browser_action");
            }
            if root.remove("page_action").is_some() {
                removed.push("page_action");
            }
            if !removed.is_empty() {
                notes.push(format!(
                    "Removed legacy MV2 {} alongside MV3 action",
                    removed.join("/")
                ));
            }
        } else if let Some(ba) = root.remove("browser_action") {
            root.insert("action".to_string(), ba);
            notes.push("Migrated legacy browser_action to MV3 action".to_string());
        }
    }

    // 5. Sanitize `commands` entries (Firefox MV2/MV3 manifests such as uBlock Origin
    //    sometimes include empty `suggested_key` strings like `""`, which causes
    //    WKWebExtension to report "Empty or invalid command in the 'commands' manifest").
    if let Some(cmds) = root.get_mut("commands").and_then(|v| v.as_object_mut()) {
        let mut cmds_modified = false;
        let keys: Vec<String> = cmds.keys().cloned().collect();
        for key in keys {
            if key.trim().is_empty() {
                cmds.remove(&key);
                cmds_modified = true;
                continue;
            }
            let Some(cmd_obj) = cmds.get_mut(&key).and_then(|v| v.as_object_mut()) else {
                cmds.remove(&key);
                cmds_modified = true;
                continue;
            };
            if let Some(sk) = cmd_obj.get_mut("suggested_key") {
                match sk {
                    serde_json::Value::String(s) => {
                        if s.trim().is_empty() {
                            cmd_obj.remove("suggested_key");
                            cmds_modified = true;
                        }
                    }
                    serde_json::Value::Object(sk_map) => {
                        let before = sk_map.len();
                        sk_map.retain(|_, v| {
                            v.as_str().is_some_and(|s| !s.trim().is_empty())
                        });
                        if sk_map.len() != before {
                            cmds_modified = true;
                        }
                        if sk_map.is_empty() {
                            cmd_obj.remove("suggested_key");
                            cmds_modified = true;
                        }
                    }
                    _ => {
                        cmd_obj.remove("suggested_key");
                        cmds_modified = true;
                    }
                }
            }
            let has_desc = cmd_obj
                .get("description")
                .and_then(|v| v.as_str())
                .is_some_and(|s| !s.trim().is_empty());
            let has_key = cmd_obj.contains_key("suggested_key");
            if cmd_obj.is_empty() || (!has_desc && !has_key) {
                cmds.remove(&key);
                cmds_modified = true;
            }
        }
        if cmds.is_empty() {
            root.remove("commands");
            cmds_modified = true;
        }
        if cmds_modified {
            notes.push("Sanitized invalid or empty entries in manifest commands".to_string());
        }
    }

    // 6. Filter unsupported permissions that aren't in WKWebExtensionPermission
    //    so extensions still load and run their supported features cleanly.
    let mut dropped_perms: Vec<String> = Vec::new();
    let mut had_web_request_blocking = false;
    for field in ["permissions", "optional_permissions"] {
        if let Some(arr) = root.get_mut(field).and_then(|v| v.as_array_mut()) {
            arr.retain(|item| {
                let Some(p) = item.as_str() else {
                    return true;
                };
                if p == "webRequestBlocking" {
                    had_web_request_blocking = true;
                }
                if is_supported_wk_permission(p) || is_host_match_pattern(p) {
                    true
                } else {
                    if !dropped_perms.iter().any(|d| d == p) {
                        dropped_perms.push(p.to_string());
                    }
                    false
                }
            });
        }
    }
    if mv == 2 && had_web_request_blocking {
        let perms_entry = root
            .entry("permissions".to_string())
            .or_insert_with(|| serde_json::Value::Array(Vec::new()));
        if let Some(arr) = perms_entry.as_array_mut() {
            let has_dnr_perm = arr.iter().any(|v| {
                v.as_str().is_some_and(|s| {
                    s == "declarativeNetRequest"
                        || s == "declarativeNetRequestWithHostAccess"
                })
            });
            if !has_dnr_perm {
                arr.push(serde_json::Value::String(
                    "declarativeNetRequest".to_string(),
                ));
                notes.push(
                    "Enabled declarativeNetRequest bridge for MV2 webRequestBlocking".to_string(),
                );
            }
        }
    }
    if !dropped_perms.is_empty() {
        let preview = if dropped_perms.len() > 4 {
            format!(
                "{} (+{} more)",
                dropped_perms[..4].join(", "),
                dropped_perms.len() - 4
            )
        } else {
            dropped_perms.join(", ")
        };
        notes.push(format!("Skipped unsupported WebKit permissions: {preview}"));
    }

    notes
}


/// Ensures an installed extension package on disk is an unpacked directory containing
/// `manifest.json` (migrating any legacy `.zip`/`.crx` entries automatically).
pub fn resolve_extension_resource_dir(ext_root: &Path, stored_rel: &str) -> Result<PathBuf, String> {
    let full_path = ext_root.join(stored_rel);
    if full_path.is_dir() {
        if let Some(root) = find_manifest_root(&full_path) {
            return Ok(root);
        }
        return Err("Extension folder does not contain manifest.json.".to_string());
    }
    let is_archive = full_path.is_file()
        && full_path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
            e.eq_ignore_ascii_case("zip")
                || e.eq_ignore_ascii_case("crx")
                || e.eq_ignore_ascii_case("xpi")
        });
    if is_archive {
        let stem = full_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unpacked");
        let unpacked_dir = ext_root.join(format!("{stem}-unpacked"));
        if !unpacked_dir.is_dir() {
            extract_archive_file_to_dir(&full_path, &unpacked_dir)?;
        }
        if let Some(root) = find_manifest_root(&unpacked_dir) {
            return Ok(root);
        }
        return Err("Archive does not contain a top-level manifest.json.".to_string());
    }
    Err("Extension files could not be found on disk.".to_string())
}

fn finalize_unpacked_extension_dir(
    dest: &Path,
    id: String,
    fallback_name: &str,
    store_source: &str,
    store_id: &str,
) -> Result<WebExtensionRecord, String> {
    let manifest_path = dest.join("manifest.json");
    let manifest_raw = std::fs::read_to_string(&manifest_path)
        .map_err(|_| "Could not read manifest.json from extension.".to_string())?;
    let manifest: serde_json::Value = serde_json::from_str(&manifest_raw).map_err(|e| {
        let _ = std::fs::remove_dir_all(dest);
        format!("Invalid manifest.json: {e}")
    })?;

    let manifest_version = manifest
        .get("manifest_version")
        .and_then(|v| v.as_u64())
        .unwrap_or(0) as u8;
    if manifest_version != 2 && manifest_version != 3 {
        let _ = std::fs::remove_dir_all(dest);
        return Err("Extension manifest_version must be 2 or 3.".to_string());
    }

    // Inspect original permissions BEFORE normalization so compatibility notes stay accurate.
    let orig_perms: Vec<String> = manifest
        .get("permissions")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| p.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();

    let has_dnr = manifest.get("declarative_net_request").is_some()
        || orig_perms.iter().any(|p| {
            p == "declarativeNetRequest"
                || p == "declarativeNetRequestWithHostAccess"
                || p == "declarativeNetRequestFeedback"
        });
    let uses_web_request_blocking = orig_perms.iter().any(|p| p == "webRequestBlocking");
    let uses_web_request =
        uses_web_request_blocking || orig_perms.iter().any(|p| p == "webRequest");

    let has_options_page = manifest.get("options_page").is_some()
        || manifest
            .get("options_ui")
            .and_then(|v| v.get("page"))
            .and_then(|v| v.as_str())
            .is_some_and(|s| !s.trim().is_empty());

    let raw_name = manifest
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let resolved_name = resolve_i18n_message(dest, &manifest, &raw_name);
    let name = if resolved_name.is_empty() {
        fallback_name.to_string()
    } else {
        resolved_name.chars().take(100).collect()
    };

    let version = manifest
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("0.0.0")
        .trim()
        .chars()
        .take(40)
        .collect::<String>();

    let raw_desc = manifest
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let description: String = resolve_i18n_message(dest, &manifest, &raw_desc)
        .chars()
        .take(240)
        .collect();

    // Normalize manifest.json and install non-destructive Chrome compatibility shims.
    let normalized_notes = ensure_extension_compat_files(dest);

    let warning = if uses_web_request_blocking && !has_dnr {
        "MV2 extension using webRequestBlocking (bridged via declarativeNetRequest). Complex dynamic filtering may differ from Firefox; an MV3 version (e.g. uBlock Origin Lite) is recommended for full native DNR.".to_string()
    } else if manifest_version == 2 {
        "Manifest V2 extension — normalized for WKWebExtension; some Chromium-only APIs may be limited.".to_string()
    } else {
        String::new()
    };

    Ok(WebExtensionRecord {
        id: id.clone(),
        name,
        version,
        manifest_version,
        description,
        enabled: true,
        has_dnr,
        uses_web_request,
        path: id,
        warning,
        store_source: store_source.to_string(),
        store_id: store_id.to_string(),
        has_options_page,
        pinned: false,
        allowed_in_private: false,
        host_access_mode: "all_sites".to_string(),
        allowed_hosts: Vec::new(),
        custom_shortcuts: std::collections::HashMap::new(),
        normalized_notes,
    })
}

pub fn install_web_extension_bytes(
    data_dir: &Path,
    bytes: &[u8],
    fallback_name: &str,
    store_source: &str,
    store_id: &str,
) -> Result<WebExtensionRecord, String> {
    let ext_root = data_dir.join("web-extensions");
    std::fs::create_dir_all(&ext_root)
        .map_err(|e| format!("Failed to create web-extensions directory: {e}"))?;
    let id = format!("ext-{}", uuid::Uuid::new_v4().simple());
    let dest = ext_root.join(&id);
    let temp_extract = ext_root.join(format!("{id}-extract"));

    if let Err(err) = extract_archive_bytes_to_dir(bytes, &temp_extract) {
        let _ = std::fs::remove_dir_all(&temp_extract);
        return Err(err);
    }

    let Some(manifest_root) = find_manifest_root(&temp_extract) else {
        let _ = std::fs::remove_dir_all(&temp_extract);
        return Err("Extension archive does not contain a manifest.json.".to_string());
    };

    if manifest_root == temp_extract {
        std::fs::rename(&temp_extract, &dest)
            .map_err(|e| format!("Failed to finalize extension folder: {e}"))?;
    } else {
        let copy_res = copy_dir_recursive(&manifest_root, &dest);
        let _ = std::fs::remove_dir_all(&temp_extract);
        copy_res?;
    }

    finalize_unpacked_extension_dir(&dest, id, fallback_name, store_source, store_id)
}

pub fn install_web_extension_package(
    data_dir: &Path,
    source_path: &Path,
) -> Result<WebExtensionRecord, String> {
    let ext_root = data_dir.join("web-extensions");
    std::fs::create_dir_all(&ext_root)
        .map_err(|e| format!("Failed to create web-extensions directory: {e}"))?;
    let id = format!("ext-{}", uuid::Uuid::new_v4().simple());
    let dest = ext_root.join(&id);

    let ext_lower = source_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_archive = source_path.is_file() && matches!(ext_lower.as_str(), "zip" | "crx" | "xpi");

    if source_path.is_dir() {
        let Some(src_root) = find_manifest_root(source_path) else {
            return Err("Selected folder does not contain a manifest.json file.".to_string());
        };
        copy_dir_recursive(&src_root, &dest)?;
    } else if is_archive {
        let temp_extract = ext_root.join(format!("{id}-extract"));
        if let Err(err) = extract_archive_file_to_dir(source_path, &temp_extract) {
            let _ = std::fs::remove_dir_all(&temp_extract);
            return Err(err);
        }
        let Some(manifest_root) = find_manifest_root(&temp_extract) else {
            let _ = std::fs::remove_dir_all(&temp_extract);
            return Err("Selected archive does not contain a manifest.json.".to_string());
        };
        if manifest_root == temp_extract {
            std::fs::rename(&temp_extract, &dest)
                .map_err(|e| format!("Failed to finalize extension folder: {e}"))?;
        } else {
            let copy_res = copy_dir_recursive(&manifest_root, &dest);
            let _ = std::fs::remove_dir_all(&temp_extract);
            copy_res?;
        }
    } else {
        return Err(
            "Select an unpacked extension folder (containing manifest.json) or a .crx, .xpi, or .zip archive."
                .to_string(),
        );
    }

    let fallback_name = source_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("WebExtension");
    let store_source = match ext_lower.as_str() {
        "crx" => "chrome",
        "xpi" => "firefox",
        _ => "local",
    };
    finalize_unpacked_extension_dir(&dest, id, fallback_name, store_source, "")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreInstallTarget {
    Chrome { ext_id: String },
    Firefox { slug: String },
    DirectUrl { url: String },
}

fn is_chrome_ext_id(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| (b'a'..=b'p').contains(&b))
}

fn extract_chrome_ext_id_from_url(u: &url::Url) -> Option<String> {
    let host = u.host_str()?.to_ascii_lowercase();
    if host != "chromewebstore.google.com" && host != "chrome.google.com" {
        return None;
    }
    let segments: Vec<&str> = u.path_segments()?.filter(|s| !s.is_empty()).collect();
    for seg in segments.iter().rev() {
        let lower = seg.to_ascii_lowercase();
        if is_chrome_ext_id(&lower) {
            return Some(lower);
        }
    }
    None
}

fn is_valid_firefox_slug(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && !s.contains("..")
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn extract_firefox_addon_slug_from_url(u: &url::Url) -> Option<String> {
    let host = u.host_str()?.to_ascii_lowercase();
    if host != "addons.mozilla.org" {
        return None;
    }
    let segments: Vec<&str> = u.path_segments()?.filter(|s| !s.is_empty()).collect();
    for i in 0..segments.len() {
        if segments[i].eq_ignore_ascii_case("addon") {
            if let Some(slug_raw) = segments.get(i + 1) {
                let slug = slug_raw.trim().to_ascii_lowercase();
                if is_valid_firefox_slug(&slug) {
                    return Some(slug);
                }
            }
        }
    }
    None
}

/// Parses a Chrome Web Store URL, Firefox Add-ons URL, bare Chrome extension ID,
/// or direct `.crx`/`.xpi`/`.zip` URL into a concrete download target.
pub fn parse_store_install_input(raw: &str) -> Result<StoreInstallTarget, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(
            "Enter a Chrome Web Store URL, Firefox Add-ons URL, or extension ID.".to_string(),
        );
    }
    let lower = trimmed.to_ascii_lowercase();
    if is_chrome_ext_id(&lower) {
        return Ok(StoreInstallTarget::Chrome { ext_id: lower });
    }
    let parsed = url::Url::parse(trimmed)
        .or_else(|_| url::Url::parse(&format!("https://{trimmed}")))
        .map_err(|_| {
            "Enter a valid Chrome Web Store URL, Firefox Add-ons URL, or 32-character Chrome extension ID."
                .to_string()
        })?;
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return Err("Only http/https extension URLs are supported.".to_string());
    }
    if let Some(ext_id) = extract_chrome_ext_id_from_url(&parsed) {
        return Ok(StoreInstallTarget::Chrome { ext_id });
    }
    if let Some(slug) = extract_firefox_addon_slug_from_url(&parsed) {
        return Ok(StoreInstallTarget::Firefox { slug });
    }
    let path_lower = parsed.path().to_ascii_lowercase();
    if path_lower.ends_with(".crx") || path_lower.ends_with(".xpi") || path_lower.ends_with(".zip") {
        return Ok(StoreInstallTarget::DirectUrl {
            url: parsed.to_string(),
        });
    }
    Err(
        "Unrecognized extension URL. Paste a Chrome Web Store URL, Firefox Add-ons URL, Chrome extension ID, or direct .crx/.xpi/.zip link."
            .to_string(),
    )
}

async fn fetch_bytes_checked(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Failed to download extension: {e}"))?;
    let status = resp.status();
    if status == reqwest::StatusCode::NO_CONTENT {
        return Err(
            "Extension package was not returned by the store (204 No Content). Verify the extension ID or try another version."
                .to_string(),
        );
    }
    if !status.is_success() {
        return Err(format!("Store download failed with HTTP {}.", status.as_u16()));
    }
    if let Some(len) = resp.content_length() {
        if len as usize > MAX_EXTENSION_ARCHIVE_BYTES {
            return Err("Extension package exceeds the 100 MB size limit.".to_string());
        }
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Failed to read extension download body: {e}"))?;
    if bytes.is_empty() {
        return Err("Store returned an empty extension archive.".to_string());
    }
    if bytes.len() > MAX_EXTENSION_ARCHIVE_BYTES {
        return Err("Extension package exceeds the 100 MB size limit.".to_string());
    }
    Ok(bytes.to_vec())
}

async fn fetch_firefox_addon_xpi(
    client: &reqwest::Client,
    slug: &str,
) -> Result<(Vec<u8>, String), String> {
    let api_url = format!("https://addons.mozilla.org/api/v5/addons/addon/{slug}/");
    let resp = client
        .get(&api_url)
        .send()
        .await
        .map_err(|e| format!("Failed to reach Firefox Add-ons API: {e}"))?;
    let status = resp.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Err(format!(
            "Firefox add-on '{slug}' was not found on addons.mozilla.org."
        ));
    }
    if !status.is_success() {
        return Err(format!(
            "Firefox Add-ons API returned HTTP {}.",
            status.as_u16()
        ));
    }
    let meta: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| format!("Invalid response from Firefox Add-ons API: {e}"))?;

    let xpi_url = meta
        .get("current_version")
        .and_then(|cv| {
            cv.get("file")
                .and_then(|f| f.get("url"))
                .and_then(|u| u.as_str())
                .or_else(|| {
                    cv.get("files")
                        .and_then(|arr| arr.as_array())
                        .and_then(|arr| arr.first())
                        .and_then(|f| f.get("url"))
                        .and_then(|u| u.as_str())
                })
        })
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            format!("Firefox add-on '{slug}' has no downloadable .xpi package.")
        })?;

    let parsed_xpi = url::Url::parse(xpi_url)
        .map_err(|_| "Firefox Add-ons API returned an invalid download URL.".to_string())?;
    let host_ok = parsed_xpi.host_str().is_some_and(|h| {
        let hl = h.to_ascii_lowercase();
        hl == "addons.mozilla.org"
            || hl.ends_with(".mozilla.org")
            || hl.ends_with(".mozilla.net")
    });
    if parsed_xpi.scheme() != "https" || !host_ok {
        return Err("Blocked unexpected Firefox add-on download host.".to_string());
    }

    let display_name = meta
        .get("name")
        .and_then(|n| {
            n.as_str().map(str::to_string).or_else(|| {
                let obj = n.as_object()?;
                obj.get("en-US")
                    .or_else(|| obj.get("en"))
                    .and_then(|v| v.as_str())
                    .map(str::to_string)
                    .or_else(|| obj.values().find_map(|v| v.as_str().map(str::to_string)))
            })
        })
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| slug.to_string());

    let bytes = fetch_bytes_checked(client, xpi_url).await?;
    Ok((bytes, display_name))
}

pub async fn download_and_install_store_extension(
    data_dir: PathBuf,
    raw_input: String,
) -> Result<WebExtensionRecord, String> {
    let target = parse_store_install_input(&raw_input)?;
    let client = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36")
        .redirect(reqwest::redirect::Policy::limited(10))
        .timeout(std::time::Duration::from_secs(45))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let (bytes, fallback_name, store_source, store_id) = match target {
        StoreInstallTarget::Chrome { ext_id } => {
            let crx_url = format!(
                "https://clients2.google.com/service/update2/crx?response=redirect&prodversion=134.0.6998.166&acceptformat=crx2,crx3&x=id%3D{ext_id}%26installsource%3Dondemand%26uc"
            );
            let bytes = fetch_bytes_checked(&client, &crx_url).await?;
            (bytes, ext_id.clone(), "chrome".to_string(), ext_id)
        }
        StoreInstallTarget::Firefox { slug } => {
            let (bytes, display_name) = fetch_firefox_addon_xpi(&client, &slug).await?;
            (bytes, display_name, "firefox".to_string(), slug)
        }
        StoreInstallTarget::DirectUrl { url } => {
            let bytes = fetch_bytes_checked(&client, &url).await?;
            let fb = url::Url::parse(&url)
                .ok()
                .and_then(|u| u.path_segments().and_then(|s| s.last().map(|x| x.to_string())))
                .unwrap_or_else(|| "WebExtension".to_string());
            (bytes, fb, "url".to_string(), String::new())
        }
    };

    tokio::task::spawn_blocking(move || {
        install_web_extension_bytes(&data_dir, &bytes, &fallback_name, &store_source, &store_id)
    })
    .await
    .map_err(|e| e.to_string())?
}

pub fn remove_web_extension_package(data_dir: &Path, stored_rel: &str) {
    let trimmed = stored_rel.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
    {
        return;
    }
    let ext_root = data_dir.join("web-extensions");
    let path = ext_root.join(trimmed);
    if path.is_dir() {
        let _ = std::fs::remove_dir_all(&path);
    } else if path.is_file() {
        let _ = std::fs::remove_file(&path);
        if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
            let unpacked = ext_root.join(format!("{stem}-unpacked"));
            if unpacked.is_dir() {
                let _ = std::fs::remove_dir_all(unpacked);
            }
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionUpdateCandidate {
    pub id: String,
    pub store_source: String,
    pub store_id: String,
    pub current_version: String,
    pub latest_version: String,
    pub download_url: String,
}

pub fn is_newer_extension_version(current: &str, candidate: &str) -> bool {
    let parse = |s: &str| -> Vec<u64> {
        s.trim()
            .trim_start_matches(['v', 'V'])
            .split('.')
            .map(|p| {
                let digits: String = p.chars().take_while(|c| c.is_ascii_digit()).collect();
                digits.parse::<u64>().unwrap_or(0)
            })
            .collect()
    };
    let c = parse(current);
    let l = parse(candidate);
    let max_len = c.len().max(l.len());
    for i in 0..max_len {
        let cv = c.get(i).copied().unwrap_or(0);
        let lv = l.get(i).copied().unwrap_or(0);
        if lv > cv {
            return true;
        }
        if lv < cv {
            return false;
        }
    }
    false
}

fn extract_xml_attr(tag: &str, attr: &str) -> Option<String> {
    let needle = format!("{attr}=\"");
    let start = tag.find(&needle)? + needle.len();
    let rest = &tag[start..];
    let end = rest.find('"')?;
    Some(
        rest[..end]
            .replace("&amp;", "&")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\""),
    )
}

pub fn parse_chrome_updatecheck_xml(xml: &str) -> Option<(String, String)> {
    let idx = xml.find("<updatecheck")?;
    let rest = &xml[idx..];
    let end = rest.find('>')?;
    let tag = &rest[..=end];
    let status = extract_xml_attr(tag, "status").unwrap_or_default();
    if status != "ok" {
        return None;
    }
    let version = extract_xml_attr(tag, "version")?;
    let codebase = extract_xml_attr(tag, "codebase")?;
    if version.trim().is_empty() || !codebase.starts_with("https://") {
        return None;
    }
    Some((version, codebase))
}

pub async fn check_extension_update(
    ext: &WebExtensionRecord,
) -> Option<ExtensionUpdateCandidate> {
    let store_id = ext.store_id.trim();
    if store_id.is_empty() {
        return None;
    }
    let client = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36")
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .ok()?;

    if ext.store_source == "firefox" {
        let api_url = format!("https://addons.mozilla.org/api/v5/addons/addon/{store_id}/");
        let resp = client.get(&api_url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let val: serde_json::Value = resp.json().await.ok()?;
        let latest = val
            .get("current_version")
            .and_then(|v| v.get("version"))
            .and_then(|v| v.as_str())?
            .trim()
            .to_string();
        let dl_url = val
            .get("current_version")
            .and_then(|v| v.get("file"))
            .and_then(|v| v.get("url"))
            .and_then(|v| v.as_str())?
            .trim()
            .to_string();
        if !dl_url.starts_with("https://") || !is_newer_extension_version(&ext.version, &latest) {
            return None;
        }
        return Some(ExtensionUpdateCandidate {
            id: ext.id.clone(),
            store_source: ext.store_source.clone(),
            store_id: store_id.to_string(),
            current_version: ext.version.clone(),
            latest_version: latest,
            download_url: dl_url,
        });
    }

    if ext.store_source == "chrome" && store_id.len() == 32 {
        let check_url = format!(
            "https://clients2.google.com/service/update2/crx?response=updatecheck&prodversion=134.0.6998.166&acceptformat=crx2,crx3&x=id%3D{store_id}%26uc"
        );
        let resp = client.get(&check_url).send().await.ok()?;
        if !resp.status().is_success() {
            return None;
        }
        let body = resp.text().await.ok()?;
        let (latest, dl_url) = parse_chrome_updatecheck_xml(&body)?;
        if !is_newer_extension_version(&ext.version, &latest) {
            return None;
        }
        return Some(ExtensionUpdateCandidate {
            id: ext.id.clone(),
            store_source: ext.store_source.clone(),
            store_id: store_id.to_string(),
            current_version: ext.version.clone(),
            latest_version: latest,
            download_url: dl_url,
        });
    }

    None
}

pub async fn upgrade_installed_extension_in_place(
    data_dir: PathBuf,
    existing: WebExtensionRecord,
    download_url: String,
) -> Result<WebExtensionRecord, String> {
    let client = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36")
        .redirect(reqwest::redirect::Policy::limited(10))
        .timeout(std::time::Duration::from_secs(45))
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let bytes = fetch_bytes_checked(&client, &download_url).await?;
    let existing_clone = existing.clone();
    let data_dir_c = data_dir.clone();
    let mut updated = tokio::task::spawn_blocking(move || {
        install_web_extension_bytes(
            &data_dir_c,
            &bytes,
            &existing_clone.name,
            &existing_clone.store_source,
            &existing_clone.store_id,
        )
    })
    .await
    .map_err(|e| e.to_string())??;

    // Preserve user identity and preferences across the in-place upgrade.
    updated.id = existing.id;
    updated.enabled = existing.enabled;
    updated.pinned = existing.pinned;
    updated.allowed_in_private = existing.allowed_in_private;
    updated.host_access_mode = existing.host_access_mode;
    updated.allowed_hosts = existing.allowed_hosts;
    updated.custom_shortcuts = existing.custom_shortcuts;
    Ok(updated)
}

#[cfg(test)]
mod update_tests {
    use super::*;

    #[test]
    fn extension_version_comparison_handles_multi_segment() {
        assert!(is_newer_extension_version("1.2.3", "1.2.4"));
        assert!(is_newer_extension_version("1.2.3", "1.2.3.1"));
        assert!(is_newer_extension_version("1.9.0", "1.10.0"));
        assert!(!is_newer_extension_version("2.0.0", "1.99.99"));
        assert!(!is_newer_extension_version("1.2.3", "1.2.3"));
    }

    #[test]
    fn parses_chrome_updatecheck_xml_response() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<gupdate protocol="2.0"><app appid="abcd"><updatecheck codebase="https://clients2.googleusercontent.com/crx/blobs/test.crx?a=1&amp;b=2" status="ok" version="2.4.1"/></app></gupdate>"#;
        let parsed = parse_chrome_updatecheck_xml(xml).unwrap();
        assert_eq!(parsed.0, "2.4.1");
        assert_eq!(
            parsed.1,
            "https://clients2.googleusercontent.com/crx/blobs/test.crx?a=1&b=2"
        );
        assert!(parse_chrome_updatecheck_xml(r#"<updatecheck status="noupdate"/>"#).is_none());
    }
}

