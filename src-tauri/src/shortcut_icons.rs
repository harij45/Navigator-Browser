//! Fetches and caches high-resolution site icons (apple-touch-icon, large PNG/WebP,
//! SVG, or favicon fallback) as `data:` URLs so the home page renders sharp Retina
//! icons and can inspect icon luminance without CORS canvas tainting.

use base64::Engine as _;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use url::Url;

const MAX_HTML_BYTES: usize = 96 * 1024;
const MAX_ICON_BYTES: usize = 512 * 1024;
const CACHE_MISS_TTL: Duration = Duration::from_secs(600);
const CACHE_HIT_TTL_SECS: u64 = 14 * 24 * 3600;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutIconResult {
    pub found: bool,
    pub data_url: Option<String>,
    pub source_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct DiskCacheEntry {
    saved_at_unix: u64,
    data_url: String,
    source_url: String,
}

#[derive(Debug, Clone)]
struct MemCacheEntry {
    fetched_at: Instant,
    result: ShortcutIconResult,
}

fn mem_cache() -> &'static Mutex<HashMap<String, MemCacheEntry>> {
    static CACHE: OnceLock<Mutex<HashMap<String, MemCacheEntry>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn http_client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .timeout(Duration::from_secs(4))
            .connect_timeout(Duration::from_secs(3))
            .redirect(reqwest::redirect::Policy::limited(5))
            .user_agent("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15")
            .build()
            .unwrap_or_else(|_| reqwest::Client::new())
    })
}

fn cache_key_for_url(raw_url: &str) -> Option<(String, Url)> {
    let parsed = Url::parse(raw_url.trim()).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let origin = parsed.origin().ascii_serialization();
    if origin.is_empty() || origin == "null" {
        return None;
    }
    Some((origin.to_ascii_lowercase(), parsed))
}

fn disk_cache_path(data_dir: &Path, origin_key: &str) -> PathBuf {
    // Stable FNV-1a 64-bit hash so filenames are short and filesystem-safe
    let mut h: u64 = 0xcbf29ce484222325;
    for b in origin_key.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    data_dir
        .join("shortcut-icons")
        .join(format!("{h:016x}.json"))
}

fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn read_disk_cache(data_dir: &Path, origin_key: &str) -> Option<ShortcutIconResult> {
    let path = disk_cache_path(data_dir, origin_key);
    let raw = std::fs::read_to_string(path).ok()?;
    let entry: DiskCacheEntry = serde_json::from_str(&raw).ok()?;
    if now_unix().saturating_sub(entry.saved_at_unix) > CACHE_HIT_TTL_SECS {
        return None;
    }
    if !entry.data_url.starts_with("data:image/") {
        return None;
    }
    Some(ShortcutIconResult {
        found: true,
        data_url: Some(entry.data_url),
        source_url: Some(entry.source_url),
    })
}

fn write_disk_cache(data_dir: &Path, origin_key: &str, data_url: &str, source_url: &str) {
    let dir = data_dir.join("shortcut-icons");
    let _ = std::fs::create_dir_all(&dir);
    let path = disk_cache_path(data_dir, origin_key);
    let entry = DiskCacheEntry {
        saved_at_unix: now_unix(),
        data_url: data_url.to_string(),
        source_url: source_url.to_string(),
    };
    if let Ok(json) = serde_json::to_string(&entry) {
        let _ = std::fs::write(path, json);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IconCandidate {
    pub url: String,
    pub score: i32,
}

fn parse_attr(tag: &str, attr_name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let bytes = tag.as_bytes();
    let needle = format!("{attr_name}=");
    let mut search_from = 0usize;
    while let Some(rel_idx) = lower[search_from..].find(&needle) {
        let idx = search_from + rel_idx;
        if idx > 0 {
            let prev = bytes[idx - 1];
            if prev.is_ascii_alphanumeric() || prev == b'-' || prev == b'_' {
                search_from = idx + needle.len();
                continue;
            }
        }
        let mut val_start = idx + needle.len();
        while val_start < bytes.len() && bytes[val_start].is_ascii_whitespace() {
            val_start += 1;
        }
        if val_start >= bytes.len() {
            return None;
        }
        let quote = bytes[val_start];
        if quote == b'"' || quote == b'\'' {
            let start = val_start + 1;
            let rest = &tag[start..];
            let end = rest.find(quote as char)?;
            return Some(rest[..end].trim().to_string());
        }
        let rest = &tag[val_start..];
        let end = rest
            .find(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/')
            .unwrap_or(rest.len());
        return Some(rest[..end].trim().to_string());
    }
    None
}

fn parse_largest_size(sizes_attr: &str) -> i32 {
    let mut best = 0i32;
    for tok in sizes_attr.split_whitespace() {
        let lower = tok.to_ascii_lowercase();
        if lower == "any" {
            best = best.max(256);
            continue;
        }
        if let Some((w_str, h_str)) = lower.split_once('x') {
            if let (Ok(w), Ok(h)) = (w_str.parse::<i32>(), h_str.parse::<i32>()) {
                if w > 0 && h > 0 {
                    best = best.max(w.min(h).min(256));
                }
            }
        }
    }
    best
}

fn decode_basic_html_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&#38;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
}

/// Extracts and ranks icon `<link>` URLs from an HTML document, plus high-res root fallbacks.
pub(crate) fn extract_icon_candidates(html: &str, base_url: &Url) -> Vec<IconCandidate> {
    let mut out: Vec<IconCandidate> = Vec::new();
    let lower = html.to_ascii_lowercase();
    let mut pos = 0usize;
    while let Some(rel) = lower[pos..].find("<link") {
        let start = pos + rel;
        let after = start + 5;
        if after < html.len() {
            let next_ch = html.as_bytes()[after];
            if next_ch.is_ascii_alphanumeric() {
                pos = after;
                continue;
            }
        }
        let Some(end_rel) = html[start..].find('>') else {
            break;
        };
        let tag = &html[start..=start + end_rel];
        pos = start + end_rel + 1;

        let Some(rel_attr) = parse_attr(tag, "rel") else {
            continue;
        };
        let rel_tokens: Vec<&str> = rel_attr
            .split_whitespace()
            .map(|t| t.trim())
            .filter(|t| !t.is_empty())
            .collect();
        let has_token = |want: &str| rel_tokens.iter().any(|t| t.eq_ignore_ascii_case(want));
        let is_apple_touch =
            has_token("apple-touch-icon") || has_token("apple-touch-icon-precomposed");
        let is_fluid = has_token("fluid-icon");
        let is_icon = has_token("icon");
        if !is_apple_touch && !is_fluid && !is_icon {
            continue;
        }
        let Some(href_raw) = parse_attr(tag, "href") else {
            continue;
        };
        let href = decode_basic_html_entities(&href_raw);
        if href.is_empty() || href.starts_with("data:") {
            continue;
        }
        let Ok(resolved) = base_url.join(&href) else {
            continue;
        };
        if !matches!(resolved.scheme(), "http" | "https") {
            continue;
        }

        let sizes_val = parse_attr(tag, "sizes")
            .map(|s| parse_largest_size(&s))
            .unwrap_or(0);
        let type_attr = parse_attr(tag, "type")
            .unwrap_or_default()
            .to_ascii_lowercase();
        let path_lower = resolved.path().to_ascii_lowercase();
        let is_svg = type_attr.contains("svg") || path_lower.ends_with(".svg");
        let is_ico = type_attr.contains("icon") && path_lower.ends_with(".ico");

        let score = if is_apple_touch {
            if sizes_val > 0 {
                260 + sizes_val
            } else {
                410
            }
        } else if is_svg {
            390
        } else if is_fluid {
            370
        } else if sizes_val > 0 {
            220 + sizes_val
        } else if path_lower.ends_with(".png") || path_lower.ends_with(".webp") {
            280
        } else if is_ico || path_lower.ends_with(".ico") {
            140
        } else {
            200
        };

        out.push(IconCandidate {
            url: resolved.to_string(),
            score,
        });
    }

    // Standard high-res root fallbacks (only tried if explicit links fail or don't exist)
    if let Ok(origin_root) = Url::parse(&format!("{}/", base_url.origin().ascii_serialization())) {
        for (path, score) in [
            ("apple-touch-icon.png", 250),
            ("apple-touch-icon-precomposed.png", 240),
            ("favicon.svg", 230),
            ("favicon-32x32.png", 160),
            ("favicon.ico", 100),
        ] {
            if let Ok(u) = origin_root.join(path) {
                out.push(IconCandidate {
                    url: u.to_string(),
                    score,
                });
            }
        }
    }

    // Deduplicate URLs keeping highest score, then sort descending by score.
    out.sort_by(|a, b| b.score.cmp(&a.score));
    let mut seen = HashSet::new();
    out.retain(|c| seen.insert(c.url.clone()));
    out
}

/// Validates image bytes and determines a safe MIME type (rejecting HTML/text 404 bodies).
pub(crate) fn detect_valid_icon_mime(bytes: &[u8], content_type: Option<&str>) -> Option<&'static str> {
    if bytes.len() < 8 || bytes.len() > MAX_ICON_BYTES {
        return None;
    }
    // PNG
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some("image/png");
    }
    // JPEG
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    // GIF
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    // WebP
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    // ICO / CUR
    if bytes.starts_with(&[0x00, 0x00, 0x01, 0x00]) || bytes.starts_with(&[0x00, 0x00, 0x02, 0x00])
    {
        return Some("image/x-icon");
    }
    // SVG
    let probe_len = bytes.len().min(1024);
    if let Ok(head) = std::str::from_utf8(&bytes[..probe_len]) {
        let low = head.trim_start().to_ascii_lowercase();
        let looks_svg = low.contains("<svg")
            && !low.contains("<!doctype html")
            && !low.contains("<html");
        if looks_svg {
            let ct_ok = content_type
                .map(|ct| {
                    let c = ct.to_ascii_lowercase();
                    c.contains("svg") || c.contains("xml") || c.contains("octet-stream")
                })
                .unwrap_or(true);
            if ct_ok {
                return Some("image/svg+xml");
            }
        }
    }
    None
}

async fn fetch_head_html(client: &reqwest::Client, url: &Url) -> Option<(String, Url)> {
    let mut resp = client
        .get(url.as_str())
        .header(reqwest::header::ACCEPT, "text/html,application/xhtml+xml;q=0.9,*/*;q=0.5")
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let final_url = resp.url().clone();
    let mut buf = Vec::with_capacity(16 * 1024);
    while let Ok(Some(chunk)) = resp.chunk().await {
        let remaining = MAX_HTML_BYTES.saturating_sub(buf.len());
        if remaining == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..chunk.len().min(remaining)]);
        if buf.len() >= MAX_HTML_BYTES {
            break;
        }
        // Stop reading once </head> has arrived
        if let Ok(s) = std::str::from_utf8(&buf) {
            if s.to_ascii_lowercase().contains("</head>") {
                break;
            }
        }
    }
    let html = String::from_utf8_lossy(&buf).into_owned();
    Some((html, final_url))
}

async fn download_valid_icon(client: &reqwest::Client, icon_url: &str) -> Option<String> {
    let resp = client
        .get(icon_url)
        .header(
            reqwest::header::ACCEPT,
            "image/avif,image/webp,image/png,image/svg+xml,image/*;q=0.8,*/*;q=0.5",
        )
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    if let Some(len) = resp.content_length() {
        if len as usize > MAX_ICON_BYTES {
            return None;
        }
    }
    let bytes = resp.bytes().await.ok()?;
    let mime = detect_valid_icon_mime(&bytes, content_type.as_deref())?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Some(format!("data:{mime};base64,{b64}"))
}

pub async fn fetch_shortcut_icon(data_dir: &Path, raw_url: &str) -> ShortcutIconResult {
    let Some((origin_key, parsed_url)) = cache_key_for_url(raw_url) else {
        return ShortcutIconResult {
            found: false,
            data_url: None,
            source_url: None,
        };
    };

    // 1. In-memory cache
    {
        let cache = mem_cache().lock().unwrap();
        if let Some(entry) = cache.get(&origin_key) {
            if entry.result.found || entry.fetched_at.elapsed() < CACHE_MISS_TTL {
                return entry.result.clone();
            }
        }
    }

    // 2. Disk cache
    if let Some(hit) = read_disk_cache(data_dir, &origin_key) {
        mem_cache().lock().unwrap().insert(
            origin_key,
            MemCacheEntry {
                fetched_at: Instant::now(),
                result: hit.clone(),
            },
        );
        return hit;
    }

    // 3. Discover highest-res icon candidates from page <head> + root fallbacks
    let client = http_client();
    let (html, base_url) = match fetch_head_html(client, &parsed_url).await {
        Some((h, final_u)) => (h, final_u),
        None => (String::new(), parsed_url.clone()),
    };
    let candidates = extract_icon_candidates(&html, &base_url);

    for cand in candidates.into_iter().take(10) {
        if let Some(data_url) = download_valid_icon(client, &cand.url).await {
            write_disk_cache(data_dir, &origin_key, &data_url, &cand.url);
            let res = ShortcutIconResult {
                found: true,
                data_url: Some(data_url),
                source_url: Some(cand.url),
            };
            mem_cache().lock().unwrap().insert(
                origin_key,
                MemCacheEntry {
                    fetched_at: Instant::now(),
                    result: res.clone(),
                },
            );
            return res;
        }
    }

    let miss = ShortcutIconResult {
        found: false,
        data_url: None,
        source_url: None,
    };
    mem_cache().lock().unwrap().insert(
        origin_key,
        MemCacheEntry {
            fetched_at: Instant::now(),
            result: miss.clone(),
        },
    );
    miss
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extract_icon_candidates_prefers_high_res_apple_touch_and_large_icons() {
        let html = r#"
            <html><head>
              <link rel="shortcut icon" href="/favicon.ico">
              <link rel="icon" type="image/png" sizes="32x32" href="/icon-32.png">
              <link rel="icon" type="image/png" sizes="144x144" href="https://cdn.example.com/icon-144.png">
              <link rel="apple-touch-icon" sizes="180x180" href="/apple-180.png">
              <link rel="icon" type="image/svg+xml" href="/logo.svg">
            </head><body></body></html>
        "#;
        let base = Url::parse("https://example.com/watch").unwrap();
        let cands = extract_icon_candidates(html, &base);
        assert_eq!(cands[0].url, "https://example.com/apple-180.png");
        assert_eq!(cands[1].url, "https://example.com/logo.svg");
        assert_eq!(cands[2].url, "https://cdn.example.com/icon-144.png");
        // 32x32 icon ranks above 16x16/ico fallback
        let pos_32 = cands.iter().position(|c| c.url.ends_with("/icon-32.png")).unwrap();
        let pos_ico = cands.iter().position(|c| c.url.ends_with("/favicon.ico")).unwrap();
        assert!(pos_32 < pos_ico);
    }

    #[test]
    fn detect_valid_icon_mime_validates_images_and_rejects_html() {
        assert_eq!(
            detect_valid_icon_mime(b"\x89PNG\r\n\x1a\n0000", Some("image/png")),
            Some("image/png")
        );
        assert_eq!(
            detect_valid_icon_mime(b"<svg xmlns='http://www.w3.org/2000/svg'></svg>", Some("image/svg+xml")),
            Some("image/svg+xml")
        );
        assert_eq!(
            detect_valid_icon_mime(b"<!DOCTYPE html><html><body>404</body></html>", Some("text/html")),
            None
        );
        assert_eq!(detect_valid_icon_mime(b"tiny", Some("image/png")), None);
    }
}
