//! Updatable ABP/domain/cosmetic filter-list compiler for WebKit's `WKContentRuleListStore`.
//! Compiles network blocking, exception (`@@`), and cosmetic hiding (`##selector`) rules
//! into valid, bounded `WKContentRuleList` JSON arrays with offline built-in fallbacks.

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub const MAX_ADS_RULES: usize = 25_000;
pub const MAX_ANNOYANCES_RULES: usize = 10_000;
pub const MAX_CUSTOM_RULES: usize = 2_000;
pub const MAX_CUSTOM_RULE_LINES: usize = 500;
const FILTER_REFRESH_SECS: i64 = 24 * 3600;
const MAX_DOWNLOAD_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default, rename_all = "camelCase")]
pub struct FilterListSettings {
    pub ads_and_trackers: bool,
    pub cookie_annoyances: bool,
    pub custom_rules: Vec<String>,
    pub last_updated_unix: i64,
}

impl Default for FilterListSettings {
    fn default() -> Self {
        Self {
            ads_and_trackers: true,
            cookie_annoyances: true,
            custom_rules: Vec::new(),
            last_updated_unix: 0,
        }
    }
}

impl FilterListSettings {
    pub fn sanitize(&mut self) {
        let mut seen = HashSet::new();
        let mut clean = Vec::new();
        for raw in &self.custom_rules {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('!') || line.len() > 300 {
                continue;
            }
            if seen.insert(line.to_string()) {
                clean.push(line.to_string());
                if clean.len() >= MAX_CUSTOM_RULE_LINES {
                    break;
                }
            }
        }
        self.custom_rules = clean;
    }
}

pub const BUILTIN_TRACKER_AND_AD_DOMAINS: &[&str] = &[
    "doubleclick.net",
    "googlesyndication.com",
    "googleadservices.com",
    "adservice.google.com",
    "pagead2.googlesyndication.com",
    "google-analytics.com",
    "googletagmanager.com",
    "googletagservices.com",
    "adnxs.com",
    "criteo.com",
    "criteo.net",
    "taboola.com",
    "outbrain.com",
    "scorecardresearch.com",
    "quantserve.com",
    "hotjar.com",
    "mixpanel.com",
    "segment.io",
    "segment.com",
    "amazon-adsystem.com",
    "ads.yahoo.com",
    "adsystem.com",
    "pubmatic.com",
    "rubiconproject.com",
    "openx.net",
    "casalemedia.com",
    "advertising.com",
    "adsrvr.org",
    "demdex.net",
    "krxd.net",
    "bluekai.com",
    "exelator.com",
    "rlcdn.com",
    "tapad.com",
    "moatads.com",
    "doubleverify.com",
    "adsafeprotected.com",
    "bat.bing.com",
    "snap.licdn.com",
    "ads-twitter.com",
    "static.ads-twitter.com",
    "analytics.tiktok.com",
    "pixel.facebook.com",
    "connect.facebook.net",
    "mgid.com",
    "revcontent.com",
    "popads.net",
    "popcash.net",
    "propellerads.com",
    "adsterra.com",
    "chartbeat.com",
    "newrelic.com",
    "bam.nr-data.net",
    "fullstory.com",
    "mouseflow.com",
    "crazyegg.com",
    "clarity.ms",
    "amplitude.com",
    "heapanalytics.com",
    "bugsnag.com",
    "optimizely.com",
    "kissmetrics.com",
    "omtrdc.net",
    "2o7.net",
    "imrworldwide.com",
    "branch.io",
    "appsflyer.com",
    "adjust.com",
    "smartadserver.com",
    "yieldmo.com",
    "sharethrough.com",
    "triplelift.com",
    "33across.com",
    "bidswitch.net",
    "indexww.com",
    "lijit.com",
    "mediavine.com",
    "adthrive.com",
    "cafemedia.com",
    "buysellads.com",
    "carbonads.com",
    "flashtalking.com",
    "serving-sys.com",
    "sizmek.com",
    "teads.tv",
    "spotxchange.com",
    "freewheel.tv",
    "zedo.com",
    "yieldlab.net",
    "gumgum.com",
    "sovrn.com",
    "liadm.com",
    "media.net",
    "shareasale.com",
    "awin1.com",
    "adroll.com",
    "exponential.com",
    "tribalfusion.com",
    "advertising.apple.com",
    "events.redditmedia.com",
    "tr.snapchat.com",
    "sc-static.net",
    "ct.pinterest.com",
];

pub const BUILTIN_ANNOYANCE_SELECTORS: &[&str] = &[
    "#onetrust-banner-sdk",
    "#onetrust-consent-sdk",
    ".qc-cmp2-container",
    "#CybotCookiebotDialog",
    "#CybotCookiebotDialogBodyUnderlay",
    ".fc-consent-root",
    ".fc-dialog-overlay",
    "#didomi-host",
    ".didomi-popup-container",
    "#sp_message_container_main",
    ".cc-window",
    ".cc-banner",
    "#cookie-law-info-bar",
    "#cookieNotice",
    "#gdpr-cookie-message",
    ".cookie-consent-banner",
    ".cookie-banner-wrapper",
    "#usercentrics-root",
    ".osano-cm-window",
    "#truste-consent-track",
    ".truste_overlay",
    "#consent_blackbar",
    ".eu-cookie-compliance-banner",
];

pub fn filter_lists_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("filter-lists")
}

pub fn needs_filter_list_refresh(last_updated_unix: i64) -> bool {
    let now = chrono::Utc::now().timestamp();
    last_updated_unix == 0 || now.saturating_sub(last_updated_unix) >= FILTER_REFRESH_SECS
}

pub fn is_known_tracker_host(host: &str) -> bool {
    let clean = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if clean.is_empty() {
        return false;
    }
    BUILTIN_TRACKER_AND_AD_DOMAINS
        .iter()
        .any(|d| clean == *d || clean.ends_with(&format!(".{d}")))
}

fn is_valid_domain(domain: &str) -> bool {
    if domain.is_empty() || domain.len() > 253 || !domain.contains('.') {
        return false;
    }
    if domain.starts_with('.') || domain.ends_with('.') || domain.contains("..") {
        return false;
    }
    domain
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
}

fn escape_domain_regex(domain: &str) -> String {
    let mut out = String::with_capacity(domain.len() + 4);
    for ch in domain.chars() {
        if ch == '.' {
            out.push_str("\\.");
        } else {
            out.push(ch);
        }
    }
    out
}

fn is_safe_css_selector(sel: &str) -> bool {
    if sel.is_empty() || sel.len() > 200 {
        return false;
    }
    // Reject unbalanced quotes/brackets or characters WebKit content blocker rejects.
    if sel.contains('{') || sel.contains('}') || sel.contains(';') || sel.contains('\\') {
        return false;
    }
    sel.is_ascii()
        && sel.bytes().all(|b| (0x20..=0x7e).contains(&b))
        && (sel.starts_with('#')
            || sel.starts_with('.')
            || sel.starts_with('[')
            || sel.starts_with("div")
            || sel.starts_with("section")
            || sel.starts_with("aside"))
}

fn normalize_allowlist(allowlist: &[String]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for raw in allowlist {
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
        if is_valid_domain(&h) && seen.insert(h.clone()) {
            out.push(format!("*{h}"));
        }
    }
    out
}

/// Compiles ABP (`||domain^`, `@@||domain^`, `##.sel`, `site.com##.sel`), hosts (`0.0.0.0 domain`),
/// and plain-domain rules into WebKit `WKContentRuleList` JSON.
pub fn compile_abp_to_wk_rules(raw: &str, allowlist: &[String], max_rules: usize) -> (String, usize) {
    let unless_domains = normalize_allowlist(allowlist);
    let mut block_rules: Vec<Value> = Vec::new();
    let mut allow_rules: Vec<Value> = Vec::new();
    let mut cosmetic_global: Vec<String> = Vec::new();
    let mut cosmetic_scoped: Vec<Value> = Vec::new();

    let mut seen_domains = HashSet::new();
    let mut seen_allows = HashSet::new();
    let mut seen_global_sel = HashSet::new();

    for raw_line in raw.lines() {
        let line = raw_line.trim();
        if line.is_empty()
            || line.starts_with('!')
            || line.starts_with('#') && !line.starts_with("##")
            || line.starts_with('[')
            || line.contains("#@#")
            || line.contains("#?#")
        {
            continue;
        }

        // Cosmetic hiding rule: "##.selector" or "domain.com,other.org##.selector"
        if let Some((domains_part, sel_part)) = line.split_once("##") {
            let selector = sel_part.trim();
            if !is_safe_css_selector(selector) {
                continue;
            }
            let domains_trim = domains_part.trim();
            if domains_trim.is_empty() {
                if seen_global_sel.insert(selector.to_string()) {
                    cosmetic_global.push(selector.to_string());
                }
            } else {
                let mut if_domains = Vec::new();
                for d in domains_trim.split(',') {
                    let clean = d.trim().trim_start_matches('~').to_ascii_lowercase();
                    if d.trim().starts_with('~') {
                        continue;
                    }
                    if is_valid_domain(&clean) {
                        if_domains.push(format!("*{clean}"));
                    }
                }
                if !if_domains.is_empty() && cosmetic_scoped.len() + block_rules.len() < max_rules {
                    let mut trigger = json!({
                        "url-filter": ".*",
                        "if-domain": if_domains,
                    });
                    if !unless_domains.is_empty() {
                        trigger["unless-domain"] = json!(unless_domains);
                    }
                    cosmetic_scoped.push(json!({
                        "trigger": trigger,
                        "action": {
                            "type": "css-display-none",
                            "selector": selector,
                        }
                    }));
                }
            }
            continue;
        }

        // Exception rule: "@@||domain.com^"
        if let Some(rest) = line.strip_prefix("@@||") {
            let domain = rest
                .split(&['^', '/', '$'][..])
                .next()
                .unwrap_or("")
                .trim()
                .trim_start_matches("*.")
                .to_ascii_lowercase();
            if is_valid_domain(&domain) && seen_allows.insert(domain.clone()) {
                let escaped = escape_domain_regex(&domain);
                allow_rules.push(json!({
                    "trigger": {
                        "url-filter": format!("^https?://([a-z0-9-]+\\.)*{escaped}/"),
                    },
                    "action": { "type": "ignore-previous-rules" }
                }));
            }
            continue;
        }

        // ABP network rule: "||domain.com^$options"
        if let Some(rest) = line.strip_prefix("||") {
            let (target, opts_opt) = match rest.split_once('$') {
                Some((t, o)) => (t, Some(o)),
                None => (rest, None),
            };
            let domain = target
                .split(&['^', '/'][..])
                .next()
                .unwrap_or("")
                .trim()
                .trim_start_matches("*.")
                .to_ascii_lowercase();
            if !is_valid_domain(&domain) || !seen_domains.insert(domain.clone()) {
                continue;
            }
            let mut resource_types: Vec<&str> = Vec::new();
            let mut third_party = true;
            if let Some(opts) = opts_opt {
                for opt in opts.split(',').map(|s| s.trim().to_ascii_lowercase()) {
                    match opt.as_str() {
                        "~third-party" | "first-party" => third_party = false,
                        "third-party" | "3p" => third_party = true,
                        "script" => resource_types.push("script"),
                        "image" => resource_types.push("image"),
                        "stylesheet" => resource_types.push("style-sheet"),
                        "xmlhttprequest" | "xhr" => resource_types.push("raw"),
                        "font" => resource_types.push("font"),
                        "document" => resource_types.push("document"),
                        _ => {}
                    }
                }
            }
            if block_rules.len() >= max_rules {
                continue;
            }
            let escaped = escape_domain_regex(&domain);
            let mut trigger = json!({
                "url-filter": format!("^https?://([a-z0-9-]+\\.)*{escaped}/"),
            });
            if third_party {
                trigger["load-type"] = json!(["third-party"]);
            }
            if !resource_types.is_empty() {
                trigger["resource-type"] = json!(resource_types);
            }
            if !unless_domains.is_empty() {
                trigger["unless-domain"] = json!(unless_domains);
            }
            block_rules.push(json!({
                "trigger": trigger,
                "action": { "type": "block" }
            }));
            continue;
        }

        // Hosts-file format ("0.0.0.0 ads.example.com") or bare domain ("ads.example.com")
        let candidate = if let Some(rest) = line
            .strip_prefix("0.0.0.0")
            .or_else(|| line.strip_prefix("127.0.0.1"))
        {
            rest.split_whitespace().next().unwrap_or("")
        } else if !line.contains(' ') && !line.contains('/') && !line.contains('$') {
            line
        } else {
            ""
        };
        let domain = candidate
            .trim()
            .trim_start_matches('.')
            .trim_end_matches('.')
            .to_ascii_lowercase();
        if is_valid_domain(&domain)
            && seen_domains.insert(domain.clone())
            && block_rules.len() < max_rules
        {
            let escaped = escape_domain_regex(&domain);
            let mut trigger = json!({
                "url-filter": format!("^https?://([a-z0-9-]+\\.)*{escaped}/"),
                "load-type": ["third-party"],
            });
            if !unless_domains.is_empty() {
                trigger["unless-domain"] = json!(unless_domains);
            }
            block_rules.push(json!({
                "trigger": trigger,
                "action": { "type": "block" }
            }));
        }
    }

    // Batch global cosmetic selectors into chunks of 40 so total rule count stays tiny & fast.
    let mut final_rules: Vec<Value> = Vec::new();
    final_rules.extend(block_rules);
    for chunk in cosmetic_global.chunks(40) {
        if final_rules.len() >= max_rules {
            break;
        }
        let mut trigger = json!({ "url-filter": ".*" });
        if !unless_domains.is_empty() {
            trigger["unless-domain"] = json!(unless_domains);
        }
        final_rules.push(json!({
            "trigger": trigger,
            "action": {
                "type": "css-display-none",
                "selector": chunk.join(", "),
            }
        }));
    }
    for rule in cosmetic_scoped {
        if final_rules.len() >= max_rules {
            break;
        }
        final_rules.push(rule);
    }
    // Exception rules MUST come after block rules so WebKit's `ignore-previous-rules` takes effect.
    final_rules.extend(allow_rules);
    final_rules.truncate(max_rules);

    let count = final_rules.len();
    let encoded = serde_json::to_string(&final_rules).unwrap_or_else(|_| "[]".to_string());
    (encoded, count)
}

pub fn build_ads_rules_json(data_dir: &Path, allowlist: &[String]) -> (String, usize) {
    let mut combined = String::with_capacity(64 * 1024);
    for domain in BUILTIN_TRACKER_AND_AD_DOMAINS {
        combined.push_str("||");
        combined.push_str(domain);
        combined.push_str("^\n");
    }
    let cached_path = filter_lists_dir(data_dir).join("ads.txt");
    if let Ok(extra) = std::fs::read_to_string(&cached_path) {
        combined.push('\n');
        combined.push_str(&extra);
    }
    compile_abp_to_wk_rules(&combined, allowlist, MAX_ADS_RULES)
}

pub fn build_annoyances_rules_json(data_dir: &Path, allowlist: &[String]) -> (String, usize) {
    let mut combined = String::with_capacity(8 * 1024);
    for sel in BUILTIN_ANNOYANCE_SELECTORS {
        combined.push_str("##");
        combined.push_str(sel);
        combined.push('\n');
    }
    let cached_path = filter_lists_dir(data_dir).join("annoyances.txt");
    if let Ok(extra) = std::fs::read_to_string(&cached_path) {
        combined.push('\n');
        combined.push_str(&extra);
    }
    compile_abp_to_wk_rules(&combined, allowlist, MAX_ANNOYANCES_RULES)
}

pub fn build_custom_rules_json(custom_rules: &[String], allowlist: &[String]) -> (String, usize) {
    if custom_rules.is_empty() {
        return ("[]".to_string(), 0);
    }
    let raw = custom_rules.join("\n");
    compile_abp_to_wk_rules(&raw, allowlist, MAX_CUSTOM_RULES)
}

/// Fetches updated open filter lists in the background without sending any user browsing data.
/// Returns `Ok(timestamp_unix)` when at least one list updated successfully.
pub async fn refresh_filter_lists_in_background(data_dir: &Path) -> Result<i64, String> {
    let dir = filter_lists_dir(data_dir);
    let _ = std::fs::create_dir_all(&dir);

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .user_agent("Navigator-ContentFilter/1.0")
        .build()
        .map_err(|e| format!("HTTP client error: {e}"))?;

    let ads_url = "https://pgl.yoyo.org/adservers/serverlist.php?hostformat=adblockplus&showintro=0&mimetype=plaintext";
    let resp = client
        .get(ads_url)
        .send()
        .await
        .map_err(|e| format!("Failed to fetch filter list: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Filter list server returned HTTP {}.", resp.status().as_u16()));
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Failed to read filter list body: {e}"))?;
    if bytes.len() > MAX_DOWNLOAD_BYTES {
        return Err("Filter list exceeded size limit.".to_string());
    }
    let body = String::from_utf8_lossy(&bytes);
    let (_, count) = compile_abp_to_wk_rules(&body, &[], MAX_ADS_RULES);
    if count < 50 {
        return Err("Downloaded filter list contained too few valid rules.".to_string());
    }

    let tmp = dir.join("ads.txt.tmp");
    let dst = dir.join("ads.txt");
    std::fs::write(&tmp, body.as_bytes()).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &dst).map_err(|e| e.to_string())?;
    Ok(chrono::Utc::now().timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_network_exception_hosts_and_cosmetic_rules() {
        let raw = r#"
! Comment line
[Adblock Plus 2.0]
||ads.example.com^$third-party
||cdn.tracker.net^$script,image
0.0.0.0 bad.host.org
@@||cdn.tracker.net^
##.cookie-nag
##.ad-box
news.example.org##.paywall-banner
bad selector { color: red; }
"#;
        let (json_str, count) = compile_abp_to_wk_rules(raw, &["trusted.com".into()], 100);
        let rules: Vec<Value> = serde_json::from_str(&json_str).unwrap();
        assert_eq!(rules.len(), count);
        assert!(rules.len() >= 5);

        // Exception rule must be placed after block rules
        let ignore_idx = rules
            .iter()
            .position(|r| r["action"]["type"] == "ignore-previous-rules")
            .unwrap();
        let last_block_idx = rules
            .iter()
            .rposition(|r| r["action"]["type"] == "block")
            .unwrap();
        assert!(ignore_idx > last_block_idx);

        // Global cosmetic rules batched cleanly
        let global_cosmetic = rules
            .iter()
            .find(|r| r["action"]["type"] == "css-display-none" && r["trigger"]["if-domain"].is_null())
            .unwrap();
        let sel = global_cosmetic["action"]["selector"].as_str().unwrap();
        assert!(sel.contains(".cookie-nag") && sel.contains(".ad-box"));

        // Scoped cosmetic rule has if-domain
        assert!(rules.iter().any(|r| {
            r["action"]["type"] == "css-display-none"
                && r["action"]["selector"] == ".paywall-banner"
                && r["trigger"]["if-domain"][0] == "*news.example.org"
        }));

        // Allowlist applied via unless-domain
        assert_eq!(rules[0]["trigger"]["unless-domain"][0], "*trusted.com");
    }

    #[test]
    fn enforces_max_rules_cap_and_sanitize() {
        let mut raw = String::new();
        for i in 0..100 {
            raw.push_str(&format!("||tracker{i}.example.com^\n"));
        }
        let (_, count) = compile_abp_to_wk_rules(&raw, &[], 20);
        assert_eq!(count, 20);

        let mut cfg = FilterListSettings {
            custom_rules: vec![
                "! comment".into(),
                "  ||ads.foo.com^ ".into(),
                "||ads.foo.com^".into(),
                "".into(),
            ],
            ..Default::default()
        };
        cfg.sanitize();
        assert_eq!(cfg.custom_rules, vec!["||ads.foo.com^"]);
    }

    #[test]
    fn tracker_host_detection_matches_subdomains() {
        assert!(is_known_tracker_host("doubleclick.net"));
        assert!(is_known_tracker_host("stats.g.doubleclick.net"));
        assert!(!is_known_tracker_host("github.com"));
    }
}
