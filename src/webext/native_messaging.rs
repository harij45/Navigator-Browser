use std::path::{Path, PathBuf};

// ── Chrome Native Messaging Host Protocol (stdio) ──

pub const NATIVE_MSG_MAX_TO_HOST: usize = 64 * 1024 * 1024; // 64 MiB
pub const NATIVE_MSG_MAX_FROM_HOST: usize = 1024 * 1024; // 1 MiB (Chrome spec limit)

#[derive(Debug, Clone, serde::Deserialize)]
pub struct NativeHostManifest {
    pub name: String,
    #[serde(default)]
    #[allow(dead_code)]
    pub description: String,
    pub path: String,
    #[serde(rename = "type")]
    pub host_type: String,
    #[serde(default)]
    pub allowed_origins: Vec<String>,
}

/// Validates a Chrome Native Messaging host name (`^(\w+\.)*\w+$`).
pub fn is_valid_native_host_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 255 {
        return false;
    }
    name.split('.')
        .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
}

/// Frames a UTF-8 JSON message with Chrome's 4-byte little-endian length prefix.
pub fn encode_native_message(json_bytes: &[u8]) -> Result<Vec<u8>, String> {
    if json_bytes.len() > NATIVE_MSG_MAX_TO_HOST {
        return Err(format!(
            "Native message exceeds maximum size ({} bytes).",
            NATIVE_MSG_MAX_TO_HOST
        ));
    }
    let len = u32::try_from(json_bytes.len())
        .map_err(|_| "Native message length overflow.".to_string())?;
    let mut out = Vec::with_capacity(4 + json_bytes.len());
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(json_bytes);
    Ok(out)
}

/// Reads a single 4-byte little-endian length-prefixed JSON frame from `reader`.
/// Returns `Ok(None)` on clean EOF before the header begins.
pub fn read_native_message<R: std::io::Read>(reader: &mut R) -> Result<Option<Vec<u8>>, String> {
    let mut header = [0u8; 4];
    let mut filled = 0usize;
    while filled < 4 {
        match reader.read(&mut header[filled..]) {
            Ok(0) => {
                if filled == 0 {
                    return Ok(None);
                }
                return Err("Native messaging host closed stdout mid-header.".to_string());
            }
            Ok(n) => filled += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("Failed reading native host header: {e}")),
        }
    }
    let len = u32::from_le_bytes(header) as usize;
    if len == 0 {
        return Err("Native messaging host sent an empty message.".to_string());
    }
    if len > NATIVE_MSG_MAX_FROM_HOST {
        return Err(format!(
            "Native messaging host message ({len} bytes) exceeds the {} byte limit.",
            NATIVE_MSG_MAX_FROM_HOST
        ));
    }
    let mut payload = vec![0u8; len];
    reader
        .read_exact(&mut payload)
        .map_err(|e| format!("Failed reading native host message body: {e}"))?;
    Ok(Some(payload))
}

/// Returns ordered directories to search for `<host_name>.json` manifests on macOS.
pub fn native_messaging_search_dirs(home: Option<&Path>, data_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(d) = data_dir {
        dirs.push(d.join("NativeMessagingHosts"));
    }
    if let Some(h) = home {
        let app_support = h.join("Library").join("Application Support");
        for rel in [
            "Navigator/NativeMessagingHosts",
            "Google/Chrome/NativeMessagingHosts",
            "Chromium/NativeMessagingHosts",
            "BraveSoftware/Brave-Browser/NativeMessagingHosts",
            "Microsoft Edge/NativeMessagingHosts",
        ] {
            dirs.push(app_support.join(rel));
        }
    }
    for sys in [
        "/Library/Application Support/Navigator/NativeMessagingHosts",
        "/Library/Application Support/Google/Chrome/NativeMessagingHosts",
        "/Library/Application Support/Chromium/NativeMessagingHosts",
        "/Library/Application Support/Microsoft/Edge/NativeMessagingHosts",
    ] {
        dirs.push(PathBuf::from(sys));
    }
    dirs
}

/// Looks up and validates a Chrome Native Messaging host manifest across `search_dirs`.
pub fn resolve_native_host_manifest(
    host_name: &str,
    search_dirs: &[PathBuf],
) -> Result<(NativeHostManifest, PathBuf), String> {
    if !is_valid_native_host_name(host_name) {
        return Err(format!("Invalid native messaging host name '{host_name}'."));
    }
    let filename = format!("{host_name}.json");
    let mut found_path: Option<PathBuf> = None;
    for dir in search_dirs {
        let candidate = dir.join(&filename);
        if candidate.is_file() {
            found_path = Some(candidate);
            break;
        }
    }
    let Some(manifest_path) = found_path else {
        return Err(format!(
            "Specified native messaging host '{host_name}' not found."
        ));
    };
    let raw = std::fs::read_to_string(&manifest_path)
        .map_err(|e| format!("Failed to read native messaging manifest '{host_name}': {e}"))?;
    let manifest: NativeHostManifest = serde_json::from_str(&raw)
        .map_err(|e| format!("Invalid native messaging manifest '{host_name}': {e}"))?;
    if manifest.name != host_name {
        return Err(format!(
            "Native messaging manifest name '{}' does not match requested host '{host_name}'.",
            manifest.name
        ));
    }
    if manifest.host_type != "stdio" {
        return Err(format!(
            "Unsupported native messaging host type '{}' (only 'stdio' is supported).",
            manifest.host_type
        ));
    }
    let exec_path = PathBuf::from(&manifest.path);
    if manifest.path.trim().is_empty() || !exec_path.is_absolute() {
        return Err(format!(
            "Native messaging host '{host_name}' path must be an absolute path."
        ));
    }
    if !exec_path.is_file() {
        return Err(format!(
            "Native messaging host executable not found at '{}'.",
            manifest.path
        ));
    }
    Ok((manifest, exec_path))
}

fn normalize_origin_str(origin: &str) -> String {
    let trimmed = origin.trim();
    if trimmed.ends_with('/') {
        trimmed.to_ascii_lowercase()
    } else {
        format!("{}/", trimmed.to_ascii_lowercase())
    }
}

/// Checks whether any candidate extension origin is listed in the manifest's `allowed_origins`.
/// Returns the first matching origin (preserving original casing from the candidate list).
pub fn match_allowed_native_origin(
    manifest: &NativeHostManifest,
    candidate_origins: &[String],
) -> Option<String> {
    if manifest.allowed_origins.is_empty() {
        return None;
    }
    let allowed_norm: Vec<String> = manifest
        .allowed_origins
        .iter()
        .map(|o| normalize_origin_str(o))
        .collect();
    for cand in candidate_origins {
        let trimmed = cand.trim();
        if trimmed.is_empty() {
            continue;
        }
        let norm = normalize_origin_str(trimmed);
        if allowed_norm.iter().any(|a| a == &norm) {
            return Some(if trimmed.ends_with('/') {
                trimmed.to_string()
            } else {
                format!("{trimmed}/")
            });
        }
    }
    None
}
