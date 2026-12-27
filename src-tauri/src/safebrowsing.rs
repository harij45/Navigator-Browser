use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{OnceLock, RwLock};
use url::Url;

const MAX_FEED_URLS: usize = 20_000;
const MAX_FEED_HOSTS: usize = 15_000;
const FEED_REFRESH_SECS: i64 = 6 * 3600;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ThreatKind {
    Phishing,
    Malware,
    Deceptive,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreatMatch {
    pub kind: ThreatKind,
    pub host: String,
    pub reason: String,
    pub source: &'static str,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct SafeBrowsingDiskCache {
    updated_at_unix: i64,
    phishing_urls: Vec<String>,
    phishing_hosts: Vec<String>,
    malware_urls: Vec<String>,
    malware_hosts: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SafeBrowsingStatus {
    pub enabled: bool,
    pub phishing_count: usize,
    pub malware_count: usize,
    pub updated_at_unix: i64,
}

#[derive(Default)]
struct SafeBrowsingData {
    cache_path: Option<PathBuf>,
    updated_at_unix: i64,
    phishing_urls: HashSet<String>,
    phishing_hosts: HashSet<String>,
    malware_urls: HashSet<String>,
    malware_hosts: HashSet<String>,
    session_allowed_hosts: HashSet<String>,
}

static SAFE_BROWSING_ENABLED: AtomicBool = AtomicBool::new(true);
static SAFE_BROWSING_DATA: OnceLock<RwLock<SafeBrowsingData>> = OnceLock::new();

fn store() -> &'static RwLock<SafeBrowsingData> {
    SAFE_BROWSING_DATA.get_or_init(|| RwLock::new(SafeBrowsingData::default()))
}

pub fn set_enabled(enabled: bool) {
    SAFE_BROWSING_ENABLED.store(enabled, Ordering::SeqCst);
}

pub fn is_enabled() -> bool {
    SAFE_BROWSING_ENABLED.load(Ordering::SeqCst)
}

pub fn init_from_disk(data_dir: &Path, enabled: bool) {
    set_enabled(enabled);
    let cache_path = data_dir.join("safebrowsing_cache.json");
    let loaded = std::fs::read_to_string(&cache_path)
        .ok()
        .and_then(|raw| serde_json::from_str::<SafeBrowsingDiskCache>(&raw).ok());
    let mut guard = store().write().unwrap();
    guard.cache_path = Some(cache_path);
    if let Some(cache) = loaded {
        guard.updated_at_unix = cache.updated_at_unix;
        guard.phishing_urls = cache.phishing_urls.into_iter().collect();
        guard.phishing_hosts = cache.phishing_hosts.into_iter().collect();
        guard.malware_urls = cache.malware_urls.into_iter().collect();
        guard.malware_hosts = cache.malware_hosts.into_iter().collect();
    }
}

pub fn status() -> SafeBrowsingStatus {
    let guard = store().read().unwrap();
    SafeBrowsingStatus {
        enabled: is_enabled(),
        phishing_count: guard.phishing_urls.len() + guard.phishing_hosts.len(),
        malware_count: guard.malware_urls.len() + guard.malware_hosts.len(),
        updated_at_unix: guard.updated_at_unix,
    }
}

pub fn allow_host_for_session(host: &str) {
    let h = host.trim().to_ascii_lowercase();
    if !h.is_empty() {
        store().write().unwrap().session_allowed_hosts.insert(h);
    }
}

pub fn needs_background_refresh() -> bool {
    if !is_enabled() {
        return false;
    }
    let now = chrono::Utc::now().timestamp();
    let guard = store().read().unwrap();
    guard.updated_at_unix == 0 || now.saturating_sub(guard.updated_at_unix) >= FEED_REFRESH_SECS
}

/// Refresh local threat feeds in the background without ever sending user browsing history
/// or URLs to any external server.
pub async fn refresh_feeds_in_background() {
    if !is_enabled() {
        return;
    }
    let Ok(client) = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(18))
        .user_agent("Navigator-SafeBrowsing/1.0")
        .build()
    else {
        return;
    };

    let (openphish_res, urlhaus_res) = tokio::join!(
        async {
            match client.get("https://openphish.com/feed.txt").send().await {
                Ok(resp) if resp.status().is_success() => resp.text().await.ok(),
                _ => None,
            }
        },
        async {
            match client
                .get("https://urlhaus.abuse.ch/downloads/text_online/")
                .send()
                .await
            {
                Ok(resp) if resp.status().is_success() => resp.text().await.ok(),
                _ => None,
            }
        }
    );

    if openphish_res.is_none() && urlhaus_res.is_none() {
        return;
    }

    let (p_urls, p_hosts) = openphish_res
        .as_deref()
        .map(parse_threat_feed_lines)
        .unwrap_or_default();
    let (m_urls, m_hosts) = urlhaus_res
        .as_deref()
        .map(parse_threat_feed_lines)
        .unwrap_or_default();

    let now = chrono::Utc::now().timestamp();
    let disk_cache_write: Option<(PathBuf, SafeBrowsingDiskCache)> = {
        let mut guard = store().write().unwrap();
        if !p_urls.is_empty() || !p_hosts.is_empty() {
            guard.phishing_urls = p_urls;
            guard.phishing_hosts = p_hosts;
        }
        if !m_urls.is_empty() || !m_hosts.is_empty() {
            guard.malware_urls = m_urls;
            guard.malware_hosts = m_hosts;
        }
        guard.updated_at_unix = now;
        guard.cache_path.clone().map(|path| {
            (
                path,
                SafeBrowsingDiskCache {
                    updated_at_unix: now,
                    phishing_urls: guard.phishing_urls.iter().cloned().collect(),
                    phishing_hosts: guard.phishing_hosts.iter().cloned().collect(),
                    malware_urls: guard.malware_urls.iter().cloned().collect(),
                    malware_hosts: guard.malware_hosts.iter().cloned().collect(),
                },
            )
        })
    };

    if let Some((path, cache)) = disk_cache_write {
        if let Ok(json) = serde_json::to_string(&cache) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, json).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }
}

fn normalize_url_for_lookup(parsed: &Url) -> String {
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let path = parsed.path().trim_end_matches('/');
    if path.is_empty() {
        host
    } else {
        format!("{host}{path}")
    }
}

fn parse_threat_feed_lines(body: &str) -> (HashSet<String>, HashSet<String>) {
    let mut urls = HashSet::new();
    let mut hosts = HashSet::new();
    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let Ok(parsed) = Url::parse(trimmed) else {
            continue;
        };
        if !matches!(parsed.scheme(), "http" | "https") {
            continue;
        }
        let Some(host) = parsed.host_str() else {
            continue;
        };
        let host_lower = host.to_ascii_lowercase();
        if is_local_or_private_host(&host_lower) {
            continue;
        }
        if urls.len() < MAX_FEED_URLS {
            urls.insert(normalize_url_for_lookup(&parsed));
        }
        // Only host-block non-shared hosting domains (never block github.com/google.com/etc. wholesale)
        if hosts.len() < MAX_FEED_HOSTS
            && !is_shared_platform_host(&host_lower)
            && (parsed.path() == "/" || parsed.path().is_empty())
        {
            hosts.insert(host_lower);
        }
    }
    (urls, hosts)
}

fn is_local_or_private_host(host: &str) -> bool {
    let h = host.trim_matches(|c| c == '[' || c == ']');
    if h == "localhost" || h.ends_with(".localhost") || h.ends_with(".local") {
        return true;
    }
    if let Ok(ip) = h.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_unspecified()
            }
            IpAddr::V6(v6) => v6.is_loopback() || v6.is_unspecified(),
        };
    }
    false
}

fn is_shared_platform_host(host: &str) -> bool {
    const SHARED: &[&str] = &[
        "github.com",
        "github.io",
        "githubusercontent.com",
        "google.com",
        "googleapis.com",
        "googleusercontent.com",
        "firebaseapp.com",
        "web.app",
        "pages.dev",
        "workers.dev",
        "vercel.app",
        "netlify.app",
        "amazonaws.com",
        "cloudfront.net",
        "azurewebsites.net",
        "dropbox.com",
        "docs.google.com",
        "drive.google.com",
        "sites.google.com",
        "notion.site",
        "discord.com",
        "discordapp.com",
        "blogspot.com",
        "wordpress.com",
    ];
    SHARED
        .iter()
        .any(|s| host == *s || host.ends_with(&format!(".{s}")))
}

fn is_official_brand_domain(host: &str, official_suffixes: &[&str]) -> bool {
    official_suffixes
        .iter()
        .any(|s| host == *s || host.ends_with(&format!(".{s}")))
}

/// Evaluate a top-level navigation URL against cached threat feeds and local phishing/malware
/// heuristics. Designed to be fast (<50µs), synchronous, and 100% privacy-preserving.
pub fn check_navigation_url(raw_url: &str) -> Option<ThreatMatch> {
    if !is_enabled() {
        return None;
    }
    let parsed = Url::parse(raw_url.trim()).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let host_lower = parsed.host_str()?.to_ascii_lowercase();
    if is_local_or_private_host(&host_lower) {
        return None;
    }

    // 0. Session allowlist ("Proceed anyway")
    {
        let guard = store().read().unwrap();
        if guard.session_allowed_hosts.contains(&host_lower) {
            return None;
        }
    }

    // 1. Standard Safe Browsing test URLs (matches Chrome / Safari test endpoints)
    if host_lower == "testsafebrowsing.appspot.com" {
        let p = parsed.path().to_ascii_lowercase();
        if p.contains("malware") {
            return Some(ThreatMatch {
                kind: ThreatKind::Malware,
                host: host_lower,
                reason: "This test page simulates a known malware distribution site.".to_string(),
                source: "Safe Browsing Test",
            });
        }
        if p.contains("phishing") || p.contains("unwanted") {
            return Some(ThreatMatch {
                kind: ThreatKind::Phishing,
                host: host_lower,
                reason: "This test page simulates a deceptive phishing website.".to_string(),
                source: "Safe Browsing Test",
            });
        }
    }

    // 2. Cached local threat feeds (OpenPhish / URLhaus)
    let lookup_key = normalize_url_for_lookup(&parsed);
    {
        let guard = store().read().unwrap();
        if guard.malware_urls.contains(&lookup_key) || guard.malware_hosts.contains(&host_lower) {
            return Some(ThreatMatch {
                kind: ThreatKind::Malware,
                host: host_lower,
                reason: "This URL matches an active malware distribution threat list (URLhaus)."
                    .to_string(),
                source: "URLhaus",
            });
        }
        if guard.phishing_urls.contains(&lookup_key) || guard.phishing_hosts.contains(&host_lower) {
            return Some(ThreatMatch {
                kind: ThreatKind::Phishing,
                host: host_lower,
                reason: "This URL matches a reported phishing attack feed (OpenPhish).".to_string(),
                source: "OpenPhish",
            });
        }
    }

    // 3. Heuristic: Credential-disguise userinfo URL (`https://accounts.google.com@evil.xyz`)
    let user = parsed.username();
    if !user.is_empty() && (user.contains('.') || user.contains("login") || user.contains("secure"))
    {
        return Some(ThreatMatch {
            kind: ThreatKind::Deceptive,
            host: host_lower,
            reason: "This link uses a deceptive username prefix to disguise its true destination."
                .to_string(),
            source: "Heuristic",
        });
    }

    // 4. Heuristic: Punycode / IDN homograph spoofing of major brands
    if host_lower.split('.').any(|lbl| lbl.starts_with("xn--")) {
        let path_lc = parsed.path().to_ascii_lowercase();
        let has_cred_path = path_lc.contains("login")
            || path_lc.contains("signin")
            || path_lc.contains("verify")
            || path_lc.contains("account")
            || path_lc.contains("wallet");
        let looks_like_brand_spoof = host_lower.contains("pple")
            || host_lower.contains("gogle")
            || host_lower.contains("payp")
            || host_lower.contains("micosoft")
            || host_lower.contains("amaz")
            || host_lower.contains("iclo")
            || host_lower.contains("gith")
            || has_cred_path;
        if looks_like_brand_spoof {
            return Some(ThreatMatch {
                kind: ThreatKind::Phishing,
                host: host_lower,
                reason: "This internationalized domain (IDN) looks like a lookalike spoofing attack."
                    .to_string(),
                source: "IDN Homograph Guard",
            });
        }
    }

    // 5. Heuristic: Brand-impersonation + urgency/credential lure on unofficial domain
    const PROTECTED_BRANDS: &[(&str, &[&str])] = &[
        ("apple", &["apple.com", "icloud.com"]),
        ("icloud", &["icloud.com", "apple.com"]),
        ("paypal", &["paypal.com", "paypalobjects.com"]),
        ("google", &["google.com", "googleapis.com", "gstatic.com", "youtube.com"]),
        ("microsoft", &["microsoft.com", "live.com", "office.com", "microsoftonline.com", "azure.com"]),
        ("amazon", &["amazon.com", "amazon.in", "amazon.co.uk", "amazon.de", "amazon.ca", "amazonaws.com"]),
        ("netflix", &["netflix.com"]),
        ("github", &["github.com", "github.io", "githubusercontent.com"]),
        ("coinbase", &["coinbase.com"]),
        ("binance", &["binance.com"]),
        ("stripe", &["stripe.com"]),
        ("facebook", &["facebook.com", "fb.com", "meta.com"]),
        ("instagram", &["instagram.com"]),
        ("whatsapp", &["whatsapp.com"]),
        ("chase", &["chase.com"]),
        ("bankofamerica", &["bankofamerica.com"]),
    ];
    const PHISH_LURE_TOKENS: &[&str] = &[
        "verify",
        "verification",
        "suspended",
        "suspend",
        "unlock",
        "confirm",
        "signin",
        "sign-in",
        "login",
        "log-in",
        "secure",
        "security",
        "update",
        "billing",
        "account",
        "recovery",
        "wallet",
        "password",
        "support-team",
        "auth",
    ];
    const HIGH_ABUSE_TLDS: &[&str] = &[
        ".tk", ".ml", ".ga", ".cf", ".gq", ".top", ".xyz", ".cfd", ".sbs", ".icu", ".buzz",
        ".click", ".loan", ".work", ".zip", ".mov", ".rest", ".cam",
    ];

    let labels: Vec<&str> = host_lower.split('.').collect();
    let domain_body = if labels.len() >= 2 {
        labels[..labels.len() - 1].join(".")
    } else {
        host_lower.clone()
    };
    let has_high_abuse_tld = HIGH_ABUSE_TLDS.iter().any(|tld| host_lower.ends_with(tld));

    for (brand, officials) in PROTECTED_BRANDS {
        if is_official_brand_domain(&host_lower, officials) {
            continue;
        }
        if domain_body.contains(brand) {
            let lure_hits = PHISH_LURE_TOKENS
                .iter()
                .filter(|tok| domain_body.contains(**tok))
                .count();
            if lure_hits >= 2 || (lure_hits >= 1 && (has_high_abuse_tld || domain_body.matches('-').count() >= 2)) {
                return Some(ThreatMatch {
                    kind: ThreatKind::Phishing,
                    host: host_lower,
                    reason: format!(
                        "This domain appears to impersonate {brand} with credential-harvesting patterns."
                    ),
                    source: "Phishing Guard",
                });
            }
        }
    }

    // 6. Heuristic: Raw public IP serving executable download or credential lure
    let bare_host = host_lower.trim_matches(|c| c == '[' || c == ']');
    if bare_host.parse::<IpAddr>().is_ok() {
        let path_lc = parsed.path().to_ascii_lowercase();
        if path_lc.ends_with(".exe")
            || path_lc.ends_with(".scr")
            || path_lc.ends_with(".bat")
            || path_lc.ends_with(".msi")
            || path_lc.ends_with(".apk")
        {
            return Some(ThreatMatch {
                kind: ThreatKind::Malware,
                host: host_lower,
                reason: "Direct executable downloads from raw public IP addresses are commonly used by malware.".to_string(),
                source: "Malware Guard",
            });
        }
    }

    None
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn build_safe_browsing_warning_html(blocked_url: &str, verdict: &ThreatMatch) -> String {
    let (headline, lead) = match verdict.kind {
        ThreatKind::Malware => (
            "Dangerous malware site ahead",
            "Navigator Safe Browsing blocked this page because it may try to install harmful software on your Mac.",
        ),
        ThreatKind::Phishing => (
            "Deceptive site ahead",
            "Attackers on this site may trick you into revealing passwords, credit cards, or personal information.",
        ),
        ThreatKind::Deceptive => (
            "Suspicious link blocked",
            "This link appears crafted to disguise its real destination.",
        ),
    };
    let encoded_url = percent_encoding::utf8_percent_encode(
        blocked_url,
        percent_encoding::NON_ALPHANUMERIC,
    )
    .to_string();
    let safe_url = escape_html(blocked_url);
    let safe_host = escape_html(&verdict.host);
    let safe_reason = escape_html(&verdict.reason);
    let safe_source = escape_html(verdict.source);

    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>{headline}</title>
<style>
  :root {{ color-scheme: dark; }}
  * {{ box-sizing: border-box; margin: 0; padding: 0; }}
  body {{
    min-height: 100vh; display: flex; align-items: center; justify-content: center;
    padding: 32px;
    background: radial-gradient(circle at 20% 0%, #5b1220 0%, #260a10 55%, #16070a 100%);
    color: #fff5f6;
    font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", sans-serif;
  }}
  .card {{
    width: 100%; max-width: 560px; padding: 32px; border-radius: 18px;
    background: rgba(24, 9, 13, 0.82);
    border: 1px solid rgba(251, 113, 133, 0.34);
    box-shadow: 0 24px 60px rgba(0, 0, 0, 0.55);
  }}
  .icon {{
    width: 46px; height: 46px; border-radius: 13px; margin-bottom: 18px;
    display: flex; align-items: center; justify-content: center;
    background: rgba(244, 63, 94, 0.22); color: #fda4af;
    border: 1px solid rgba(251, 113, 133, 0.36);
  }}
  h1 {{ font-size: 22px; font-weight: 700; letter-spacing: -0.02em; margin-bottom: 10px; }}
  .lead {{ font-size: 14px; line-height: 1.55; color: #fecdd3; margin-bottom: 18px; }}
  .meta {{
    font-size: 12.5px; line-height: 1.5; padding: 12px 14px; border-radius: 10px;
    background: rgba(255, 255, 255, 0.05); border: 1px solid rgba(255, 255, 255, 0.09);
    color: #ffe4e6; margin-bottom: 22px; word-break: break-all;
  }}
  .meta strong {{ color: #ffffff; }}
  .actions {{ display: flex; align-items: center; justify-content: space-between; gap: 12px; flex-wrap: wrap; }}
  .btn-safe {{
    display: inline-flex; align-items: center; gap: 8px;
    padding: 10px 18px; border-radius: 10px; text-decoration: none;
    background: #ffffff; color: #1b070b; font-size: 13.5px; font-weight: 650;
    cursor: pointer; border: none;
  }}
  .btn-safe:hover {{ background: #ffe4e6; }}
  details {{ margin-top: 18px; font-size: 12.5px; color: #fda4af; }}
  summary {{ cursor: pointer; user-select: none; color: #fecdd3; }}
  .detail-body {{ margin-top: 10px; line-height: 1.55; color: #fecdd3; }}
  .unsafe-link {{
    display: inline-block; margin-top: 10px; color: #fda4af; text-decoration: underline;
    font-weight: 550;
  }}
  .unsafe-link:hover {{ color: #ffffff; }}
</style>
</head>
<body>
  <div class="card">
    <div class="icon">
      <svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.1" stroke-linecap="round" stroke-linejoin="round">
        <path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"></path>
        <line x1="12" y1="8" x2="12" y2="12"></line>
        <line x1="12" y1="16" x2="12.01" y2="16"></line>
      </svg>
    </div>
    <h1>{headline}</h1>
    <p class="lead">{lead}</p>
    <div class="meta">
      <div><strong>Blocked host:</strong> {safe_host}</div>
      <div style="margin-top:4px;opacity:0.9;">{safe_reason} ({safe_source})</div>
    </div>
    <div class="actions">
      <a class="btn-safe" href="navigator-sb-back://">Go Back to Safety</a>
    </div>
    <details>
      <summary>Details &amp; advanced options</summary>
      <div class="detail-body">
        <div>URL: <code>{safe_url}</code></div>
        <div>Navigator checks URLs locally against cached threat lists and phishing heuristics without sending your browsing history to external servers.</div>
        <a class="unsafe-link" href="navigator-sb-allow://{encoded_url}">Visit {safe_host} anyway (unsafe)</a>
      </div>
    </details>
  </div>
</body>
</html>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_legitimate_and_local_urls() {
        set_enabled(true);
        assert!(check_navigation_url("https://accounts.google.com/signin").is_none());
        assert!(check_navigation_url("https://appleid.apple.com/account").is_none());
        assert!(check_navigation_url("https://github.com/login").is_none());
        assert!(check_navigation_url("https://www.paypal.com/signin").is_none());
        assert!(check_navigation_url("http://localhost:3000/login").is_none());
        assert!(check_navigation_url("http://127.0.0.1:8080/app.exe").is_none());
    }

    #[test]
    fn blocks_phishing_malware_userinfo_and_test_urls() {
        set_enabled(true);
        assert_eq!(
            check_navigation_url("https://testsafebrowsing.appspot.com/s/phishing.html")
                .map(|m| m.kind),
            Some(ThreatKind::Phishing)
        );
        assert_eq!(
            check_navigation_url("https://testsafebrowsing.appspot.com/s/malware.html")
                .map(|m| m.kind),
            Some(ThreatKind::Malware)
        );
        assert_eq!(
            check_navigation_url("https://paypal-verify-account-login.xyz/auth")
                .map(|m| m.kind),
            Some(ThreatKind::Phishing)
        );
        assert_eq!(
            check_navigation_url("https://accounts.google.com@evil-login.net/step1")
                .map(|m| m.kind),
            Some(ThreatKind::Deceptive)
        );
        assert_eq!(
            check_navigation_url("https://xn--pple-43d.com/signin").map(|m| m.kind),
            Some(ThreatKind::Phishing)
        );
        assert_eq!(
            check_navigation_url("http://203.0.113.55/dropper.exe").map(|m| m.kind),
            Some(ThreatKind::Malware)
        );

        // Session allowlist permits explicit user override
        allow_host_for_session("paypal-verify-account-login.xyz");
        assert!(check_navigation_url("https://paypal-verify-account-login.xyz/auth").is_none());
    }
}
