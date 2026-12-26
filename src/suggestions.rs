use crate::state::BrowserTab;
use crate::storage::{BookmarkEntry, HistoryEntry};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use url::Url;

pub const MAX_SUGGESTIONS: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SuggestionKind {
    Search,
    History,
    Bookmark,
    Tab,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SuggestionItem {
    pub kind: SuggestionKind,
    pub text: String,
    pub url: Option<String>,
    pub display_url: Option<String>,
    pub favicon: Option<String>,
    pub tab_id: Option<String>,
    pub score: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct InlineCompletion {
    pub completion: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalSuggestionsResult {
    pub seq: u64,
    pub query: String,
    pub is_empty_query: bool,
    pub items: Vec<SuggestionItem>,
    pub inline: Option<InlineCompletion>,
    pub allow_remote: bool,
    pub search_engine: String,
    pub search_engine_label: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSuggestionsResult {
    pub seq: u64,
    pub query: String,
    pub items: Vec<SuggestionItem>,
    pub stale: bool,
}

pub fn search_engine_label(engine: &str) -> &'static str {
    match engine {
        "google" => "Google",
        "brave" => "Brave Search",
        "bing" => "Bing",
        "kagi" => "Kagi",
        _ => "DuckDuckGo",
    }
}

pub fn build_suggest_endpoint_url(engine: &str, query: &str) -> Result<Url, String> {
    let trimmed = query.trim();
    match engine {
        "google" => Url::parse_with_params(
            "https://suggestqueries.google.com/complete/search",
            &[("client", "firefox"), ("q", trimmed)],
        ),
        "brave" => Url::parse_with_params(
            "https://search.brave.com/api/suggest",
            &[("q", trimmed)],
        ),
        "bing" => Url::parse_with_params(
            "https://api.bing.com/osjson.aspx",
            &[("query", trimmed)],
        ),
        "kagi" => Url::parse_with_params(
            "https://kagi.com/api/autosuggest",
            &[("q", trimmed)],
        ),
        _ => Url::parse_with_params(
            "https://duckduckgo.com/ac/",
            &[("q", trimmed), ("type", "list")],
        ),
    }
    .map_err(|e| format!("Failed to construct suggestion URL: {e}"))
}

/// Returns `true` when the input should NOT be sent to a remote suggestion service:
/// empty queries, URLs with a scheme, anything containing a dot with no spaces,
/// `localhost[:port]`, or IPv6 literals.
pub struct SearchShortcut {
    pub keyword: &'static str,
    pub label: &'static str,
    pub base_url: &'static str,
    pub query_param: &'static str,
}

pub const SEARCH_SHORTCUTS: &[SearchShortcut] = &[
    SearchShortcut {
        keyword: "g",
        label: "Google",
        base_url: "https://www.google.com/search",
        query_param: "q",
    },
    SearchShortcut {
        keyword: "ddg",
        label: "DuckDuckGo",
        base_url: "https://duckduckgo.com/",
        query_param: "q",
    },
    SearchShortcut {
        keyword: "yt",
        label: "YouTube",
        base_url: "https://www.youtube.com/results",
        query_param: "search_query",
    },
    SearchShortcut {
        keyword: "gh",
        label: "GitHub",
        base_url: "https://github.com/search",
        query_param: "q",
    },
    SearchShortcut {
        keyword: "w",
        label: "Wikipedia",
        base_url: "https://en.wikipedia.org/w/index.php",
        query_param: "search",
    },
    SearchShortcut {
        keyword: "r",
        label: "Reddit",
        base_url: "https://www.reddit.com/search/",
        query_param: "q",
    },
    SearchShortcut {
        keyword: "mdn",
        label: "MDN",
        base_url: "https://developer.mozilla.org/en-US/search",
        query_param: "q",
    },
    SearchShortcut {
        keyword: "amz",
        label: "Amazon",
        base_url: "https://www.amazon.com/s",
        query_param: "k",
    },
];

pub fn resolve_search_shortcut(raw: &str) -> Option<(&'static str, &'static str, String, String)> {
    let trimmed = raw.trim();
    let (kw_raw, rest) = trimmed.split_once(char::is_whitespace)?;
    let query = rest.trim();
    if query.is_empty() {
        return None;
    }
    let kw_lower = kw_raw.to_ascii_lowercase();
    let sc = SEARCH_SHORTCUTS.iter().find(|s| s.keyword == kw_lower)?;
    let url = Url::parse_with_params(sc.base_url, &[(sc.query_param, query)]).ok()?;
    Some((sc.keyword, sc.label, query.to_string(), url.to_string()))
}

pub fn should_skip_remote_suggestions(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('@') {
        return true;
    }
    if resolve_search_shortcut(trimmed).is_some() {
        return true;
    }
    let has_space = trimmed.chars().any(char::is_whitespace);
    if trimmed.contains("://") {
        return true;
    }
    if !has_space {
        // Any RFC 3986 scheme prefix such as http:, https:, file:, about:, navigator:, data:, javascript:, mailto:
        if let Some((prefix, _)) = trimmed.split_once(':') {
            let valid_scheme = !prefix.is_empty()
                && prefix.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                && prefix
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
            if valid_scheme {
                return true;
            }
        }
        // Any dot with no spaces looks like a domain/host/filename rather than a search query
        if trimmed.contains('.') {
            return true;
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower == "localhost"
            || lower.starts_with("localhost:")
            || lower.starts_with("localhost/")
            || lower.starts_with('[')
        {
            return true;
        }
    }
    false
}

/// Parses OpenSearch suggestion responses: `["query", ["s1", "s2", ...]]`
/// with a fallback for DuckDuckGo's `[{"phrase": "..."}]` format.
pub fn parse_opensearch_suggestions(body: &str) -> Vec<String> {
    let Ok(val) = serde_json::from_str::<serde_json::Value>(body) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    let Some(arr) = val.as_array() else {
        return out;
    };

    if let Some(suggestions) = arr.get(1).and_then(|v| v.as_array()) {
        for item in suggestions {
            if let Some(s) = item.as_str() {
                let clean = s.trim();
                if !clean.is_empty() && seen.insert(clean.to_ascii_lowercase()) {
                    out.push(clean.to_string());
                    if out.len() >= MAX_SUGGESTIONS {
                        break;
                    }
                }
            }
        }
        return out;
    }

    for item in arr {
        if let Some(s) = item.get("phrase").and_then(|v| v.as_str()) {
            let clean = s.trim();
            if !clean.is_empty() && seen.insert(clean.to_ascii_lowercase()) {
                out.push(clean.to_string());
                if out.len() >= MAX_SUGGESTIONS {
                    break;
                }
            }
        }
    }
    out
}

pub fn normalize_dedupe_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if let Ok(parsed) = Url::parse(trimmed) {
        if matches!(parsed.scheme(), "http" | "https") {
            let host = parsed
                .host_str()
                .unwrap_or("")
                .to_ascii_lowercase()
                .trim_start_matches("www.")
                .to_string();
            let port = parsed
                .port()
                .map(|p| format!(":{p}"))
                .unwrap_or_default();
            let path = parsed.path().trim_end_matches('/');
            let query = parsed
                .query()
                .map(|q| format!("?{q}"))
                .unwrap_or_default();
            return format!("{host}{port}{path}{query}");
        }
    }
    trimmed.trim_end_matches('/').to_ascii_lowercase()
}

pub fn format_display_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if trimmed.to_ascii_lowercase().starts_with("navigator://") {
        return trimmed.to_string();
    }
    if let Ok(parsed) = Url::parse(trimmed) {
        if let Some(host) = parsed.host_str() {
            let clean_host = host.strip_prefix("www.").unwrap_or(host);
            let port = parsed
                .port()
                .map(|p| format!(":{p}"))
                .unwrap_or_default();
            let mut rest = String::new();
            let p = parsed.path();
            if !(p == "/" && parsed.query().is_none() && parsed.fragment().is_none()) {
                if p.len() > 1 && p.ends_with('/') && parsed.query().is_none() && parsed.fragment().is_none() {
                    rest.push_str(&p[..p.len() - 1]);
                } else {
                    rest.push_str(p);
                }
            }
            if let Some(q) = parsed.query() {
                rest.push('?');
                rest.push_str(q);
            }
            if let Some(f) = parsed.fragment() {
                rest.push('#');
                rest.push_str(f);
            }
            return format!("{clean_host}{port}{rest}");
        }
    }
    trimmed
        .trim_start_matches("https://")
        .trim_start_matches("http://")
        .trim_start_matches("www.")
        .trim_end_matches('/')
        .to_string()
}

/// Frecency score combining visit count with smooth exponential-like recency decay.
pub fn compute_frecency(visit_count: u32, visited_at_rfc3339: &str, now: DateTime<Utc>) -> f64 {
    let age_hours = DateTime::parse_from_rfc3339(visited_at_rfc3339)
        .map(|dt| (now - dt.with_timezone(&Utc)).num_seconds().max(0) as f64 / 3600.0)
        .unwrap_or(24.0 * 90.0);
    let recency = 1.0 / (1.0 + (age_hours / 48.0).powf(0.75));
    let freq = 1.0 + (visit_count.max(1) as f64).ln_1p() * 1.85;
    recency * freq * 28.0
}

#[derive(Debug, Clone)]
struct AggregatedHistory {
    url: String,
    title: String,
    favicon: Option<String>,
    visit_count: u32,
    last_visited: String,
    last_visited_ts: i64,
}

fn aggregate_history(entries: &[HistoryEntry]) -> HashMap<String, AggregatedHistory> {
    let mut map: HashMap<String, AggregatedHistory> = HashMap::new();
    for entry in entries {
        let key = normalize_dedupe_url(&entry.url);
        if key.is_empty() {
            continue;
        }
        let ts = DateTime::parse_from_rfc3339(&entry.visited_at)
            .map(|dt| dt.timestamp())
            .unwrap_or(0);
        match map.get_mut(&key) {
            Some(existing) => {
                existing.visit_count = existing.visit_count.max(entry.visit_count).max(1);
                if ts > existing.last_visited_ts {
                    existing.last_visited_ts = ts;
                    existing.last_visited = entry.visited_at.clone();
                    existing.url = entry.url.clone();
                    if !entry.title.trim().is_empty() {
                        existing.title = entry.title.clone();
                    }
                    if entry.favicon.is_some() {
                        existing.favicon = entry.favicon.clone();
                    }
                } else {
                    if existing.title.trim().is_empty() && !entry.title.trim().is_empty() {
                        existing.title = entry.title.clone();
                    }
                    if existing.favicon.is_none() && entry.favicon.is_some() {
                        existing.favicon = entry.favicon.clone();
                    }
                }
            }
            None => {
                map.insert(
                    key,
                    AggregatedHistory {
                        url: entry.url.clone(),
                        title: entry.title.clone(),
                        favicon: entry.favicon.clone(),
                        visit_count: entry.visit_count.max(1),
                        last_visited: entry.visited_at.clone(),
                        last_visited_ts: ts,
                    },
                );
            }
        }
    }
    map
}

fn match_score(
    query_lower: &str,
    terms: &[&str],
    title: &str,
    url: &str,
    display_url: &str,
) -> Option<f64> {
    let title_lower = title.to_ascii_lowercase();
    let url_lower = url.to_ascii_lowercase();
    let disp_lower = display_url.to_ascii_lowercase();

    for term in terms {
        if !title_lower.contains(term) && !url_lower.contains(term) && !disp_lower.contains(term) {
            return None;
        }
    }

    let host_clean = disp_lower.split(['/', '?', '#']).next().unwrap_or("");
    let mut bonus = 0.0;

    if host_clean.starts_with(query_lower) {
        bonus += 145.0;
    } else if disp_lower.starts_with(query_lower) {
        bonus += 125.0;
    } else if url_lower.starts_with(query_lower) {
        bonus += 115.0;
    } else if host_clean.contains(query_lower) {
        bonus += 80.0;
    }

    if title_lower.starts_with(query_lower) {
        bonus += 85.0;
    } else if title_lower
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| !word.is_empty() && word.starts_with(query_lower))
    {
        bonus += 60.0;
    } else if title_lower.contains(query_lower) {
        bonus += 35.0;
    }

    if bonus == 0.0 {
        if disp_lower.contains(query_lower) {
            bonus += 30.0;
        } else {
            bonus += 42.0; // multi-word match spanning title and/or URL
        }
    }

    Some(bonus)
}

/// Computes an inline autocomplete candidate (e.g. typing `"red"` -> `"reddit.com"`).
pub fn compute_inline_completion(
    raw_query: &str,
    candidates: &[SuggestionItem],
) -> Option<InlineCompletion> {
    if raw_query.is_empty() || raw_query.chars().any(char::is_whitespace) {
        return None;
    }
    let q_lower = raw_query.to_ascii_lowercase();

    for item in candidates {
        let Some(ref raw_url) = item.url else {
            continue;
        };
        let Ok(parsed) = Url::parse(raw_url) else {
            continue;
        };
        if !matches!(parsed.scheme(), "http" | "https") {
            continue;
        }
        let Some(host) = parsed.host_str() else {
            continue;
        };
        let host_lower = host.to_ascii_lowercase();
        let host_clean = host_lower.strip_prefix("www.").unwrap_or(&host_lower);
        let port = parsed.port().map(|p| format!(":{p}")).unwrap_or_default();
        let host_with_port = format!("{host_clean}{port}");
        let full_host_with_port = format!("{host_lower}{port}");

        let path_part = {
            let p = parsed.path();
            if p == "/" && parsed.query().is_none() {
                String::new()
            } else if p.len() > 1 && p.ends_with('/') && parsed.query().is_none() {
                p[..p.len() - 1].to_string()
            } else {
                p.to_string()
            }
        };
        let query_part = parsed
            .query()
            .map(|q| format!("?{q}"))
            .unwrap_or_default();

        // Determine candidate text matching the user's exact prefix shape
        let (target_lower, target_url): (String, String) =
            if q_lower.starts_with("http://") || q_lower.starts_with("https://") {
                let scheme_end = q_lower.find("://").unwrap() + 3;
                let after = &q_lower[scheme_end..];
                let scheme = parsed.scheme();
                if !after.contains('/') {
                    let cand_with_www = format!("{scheme}://{full_host_with_port}");
                    let cand_clean = format!("{scheme}://{host_with_port}");
                    if cand_clean.starts_with(&q_lower) && cand_clean.len() > q_lower.len() {
                        (cand_clean.clone(), format!("{cand_clean}/"))
                    } else if cand_with_www.starts_with(&q_lower)
                        && cand_with_www.len() > q_lower.len()
                    {
                        (cand_with_www.clone(), format!("{cand_with_www}/"))
                    } else {
                        continue;
                    }
                } else {
                    let full_clean = format!("{scheme}://{host_with_port}{path_part}{query_part}");
                    let full_orig =
                        format!("{scheme}://{full_host_with_port}{path_part}{query_part}");
                    if full_orig.starts_with(&q_lower) && full_orig.len() > q_lower.len() {
                        (full_orig, raw_url.clone())
                    } else if full_clean.starts_with(&q_lower) && full_clean.len() > q_lower.len() {
                        (full_clean, raw_url.clone())
                    } else {
                        continue;
                    }
                }
            } else if q_lower.starts_with("www.") {
                let www_host = if host_lower.starts_with("www.") {
                    full_host_with_port.clone()
                } else {
                    format!("www.{host_with_port}")
                };
                if !q_lower.contains('/') {
                    if www_host.starts_with(&q_lower) && www_host.len() > q_lower.len() {
                        (www_host.clone(), format!("{}://{}/", parsed.scheme(), www_host))
                    } else {
                        continue;
                    }
                } else {
                    let www_full = format!("{www_host}{path_part}{query_part}");
                    if www_full.starts_with(&q_lower) && www_full.len() > q_lower.len() {
                        (www_full, raw_url.clone())
                    } else {
                        continue;
                    }
                }
            } else if !q_lower.contains('/') {
                if host_with_port.starts_with(&q_lower) && host_with_port.len() > q_lower.len() {
                    (
                        host_with_port.clone(),
                        format!("{}://{}/", parsed.scheme(), host_with_port),
                    )
                } else {
                    continue;
                }
            } else {
                let clean_full = format!("{host_with_port}{path_part}{query_part}");
                if clean_full.starts_with(&q_lower) && clean_full.len() > q_lower.len() {
                    (clean_full, raw_url.clone())
                } else {
                    continue;
                }
            };

        if let Some(suffix) = target_lower.get(raw_query.len()..) {
            if !suffix.is_empty() {
                return Some(InlineCompletion {
                    completion: format!("{raw_query}{suffix}"),
                    url: target_url,
                });
            }
        }
    }

    None
}

/// Builds ranked local suggestions (open tabs, bookmarks, history) and optional inline completion.
pub fn build_local_suggestions(
    raw_query: &str,
    tabs: &[BrowserTab],
    active_tab_id: Option<&str>,
    history: &[HistoryEntry],
    bookmarks: &[BookmarkEntry],
    now: DateTime<Utc>,
) -> (Vec<SuggestionItem>, Option<InlineCompletion>) {
    let trimmed = raw_query.trim();
    let hist_map = aggregate_history(history);

    let mut bookmark_keys: HashMap<String, &BookmarkEntry> = HashMap::new();
    for b in bookmarks {
        let key = normalize_dedupe_url(&b.url);
        if !key.is_empty() {
            bookmark_keys.entry(key).or_insert(b);
        }
    }

    // Empty query -> recent history & top sites ranked by frecency (plus bookmarks fallback)
    if trimmed.is_empty() {
        let mut by_url: HashMap<String, SuggestionItem> = HashMap::new();

        for (key, h) in &hist_map {
            let mut score = compute_frecency(h.visit_count, &h.last_visited, now);
            let kind = if bookmark_keys.contains_key(key) {
                score += 18.0;
                SuggestionKind::Bookmark
            } else {
                SuggestionKind::History
            };
            let title = if h.title.trim().is_empty() {
                format_display_url(&h.url)
            } else {
                h.title.clone()
            };
            let fav = h
                .favicon
                .clone()
                .or_else(|| bookmark_keys.get(key).and_then(|b| b.favicon.clone()));
            by_url.insert(
                key.clone(),
                SuggestionItem {
                    kind,
                    text: title,
                    url: Some(h.url.clone()),
                    display_url: Some(format_display_url(&h.url)),
                    favicon: fav,
                    tab_id: None,
                    score,
                },
            );
        }

        for b in bookmarks {
            let key = normalize_dedupe_url(&b.url);
            if key.is_empty() || by_url.contains_key(&key) {
                continue;
            }
            let title = if b.title.trim().is_empty() {
                format_display_url(&b.url)
            } else {
                b.title.clone()
            };
            by_url.insert(
                key,
                SuggestionItem {
                    kind: SuggestionKind::Bookmark,
                    text: title,
                    url: Some(b.url.clone()),
                    display_url: Some(format_display_url(&b.url)),
                    favicon: b.favicon.clone(),
                    tab_id: None,
                    score: 12.0,
                },
            );
        }

        let mut items: Vec<SuggestionItem> = by_url.into_values().collect();
        items.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| a.text.cmp(&b.text))
        });
        items.truncate(MAX_SUGGESTIONS);
        return (items, None);
    }

    let q_lower = trimmed.to_ascii_lowercase();

    // Omnibox @ scope filters (@tabs, @bookmarks, @history, @passwords)
    if q_lower == "@" {
        let hints = vec![
            SuggestionItem {
                kind: SuggestionKind::Search,
                text: "@tabs — Search open tabs".into(),
                url: None,
                display_url: Some("@tabs ".into()),
                favicon: None,
                tab_id: None,
                score: 100.0,
            },
            SuggestionItem {
                kind: SuggestionKind::Search,
                text: "@bookmarks — Search bookmarks".into(),
                url: None,
                display_url: Some("@bookmarks ".into()),
                favicon: None,
                tab_id: None,
                score: 99.0,
            },
            SuggestionItem {
                kind: SuggestionKind::Search,
                text: "@history — Search history".into(),
                url: None,
                display_url: Some("@history ".into()),
                favicon: None,
                tab_id: None,
                score: 98.0,
            },
            SuggestionItem {
                kind: SuggestionKind::Search,
                text: "@passwords — Open Passwords".into(),
                url: Some("navigator://passwords".into()),
                display_url: Some("navigator://passwords".into()),
                favicon: None,
                tab_id: None,
                score: 97.0,
            },
        ];
        return (hints, None);
    }

    if let Some((scope, sub_q)) = {
        let mut parts = q_lower.splitn(2, char::is_whitespace);
        let first = parts.next().unwrap_or("");
        let rest = parts.next().unwrap_or("").trim();
        match first {
            "@tabs" | "@t" => Some(("tabs", rest)),
            "@bookmarks" | "@b" => Some(("bookmarks", rest)),
            "@history" | "@h" => Some(("history", rest)),
            "@passwords" | "@p" => Some(("passwords", rest)),
            _ => None,
        }
    } {
        if scope == "passwords" {
            return (
                vec![SuggestionItem {
                    kind: SuggestionKind::Search,
                    text: "Open Passwords Manager".into(),
                    url: Some("navigator://passwords".into()),
                    display_url: Some("navigator://passwords".into()),
                    favicon: None,
                    tab_id: None,
                    score: 120.0,
                }],
                None,
            );
        }
        let sub_terms: Vec<&str> = sub_q.split_whitespace().collect();
        let mut scoped = Vec::new();
        match scope {
            "tabs" => {
                for tab in tabs {
                    if tab.url.trim().is_empty() {
                        continue;
                    }
                    let disp = format_display_url(&tab.url);
                    let title = if tab.title.trim().is_empty() {
                        disp.clone()
                    } else {
                        tab.title.clone()
                    };
                    let ok = sub_q.is_empty()
                        || match_score(sub_q, &sub_terms, &title, &tab.url, &disp).is_some();
                    if ok {
                        scoped.push(SuggestionItem {
                            kind: SuggestionKind::Tab,
                            text: title,
                            url: Some(tab.url.clone()),
                            display_url: Some(disp),
                            favicon: tab.favicon.clone(),
                            tab_id: Some(tab.id.clone()),
                            score: 100.0,
                        });
                    }
                }
            }
            "bookmarks" => {
                for b in bookmarks {
                    let disp = format_display_url(&b.url);
                    let title = if b.title.trim().is_empty() {
                        disp.clone()
                    } else {
                        b.title.clone()
                    };
                    let ok = sub_q.is_empty()
                        || match_score(sub_q, &sub_terms, &title, &b.url, &disp).is_some();
                    if ok {
                        scoped.push(SuggestionItem {
                            kind: SuggestionKind::Bookmark,
                            text: title,
                            url: Some(b.url.clone()),
                            display_url: Some(disp),
                            favicon: b.favicon.clone(),
                            tab_id: None,
                            score: 90.0,
                        });
                    }
                }
            }
            "history" => {
                for h in hist_map.values() {
                    let disp = format_display_url(&h.url);
                    let title = if h.title.trim().is_empty() {
                        disp.clone()
                    } else {
                        h.title.clone()
                    };
                    let m = if sub_q.is_empty() {
                        Some(0.0)
                    } else {
                        match_score(sub_q, &sub_terms, &title, &h.url, &disp)
                    };
                    if let Some(ms) = m {
                        let score = compute_frecency(h.visit_count, &h.last_visited, now) + ms;
                        scoped.push(SuggestionItem {
                            kind: SuggestionKind::History,
                            text: title,
                            url: Some(h.url.clone()),
                            display_url: Some(disp),
                            favicon: h.favicon.clone(),
                            tab_id: None,
                            score,
                        });
                    }
                }
                scoped.sort_by(|a, b| {
                    b.score
                        .partial_cmp(&a.score)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
            }
            _ => {}
        }
        scoped.truncate(MAX_SUGGESTIONS);
        return (scoped, None);
    }

    if let Some((_kw, label, query_text, target_url)) = resolve_search_shortcut(trimmed) {
        return (
            vec![SuggestionItem {
                kind: SuggestionKind::Search,
                text: format!("Search {label} for “{query_text}”"),
                url: Some(target_url),
                display_url: Some(label.to_string()),
                favicon: None,
                tab_id: None,
                score: 200.0,
            }],
            None,
        );
    }

    let terms: Vec<&str> = q_lower.split_whitespace().collect();
    if terms.is_empty() {
        return (Vec::new(), None);
    }

    let mut by_url: HashMap<String, SuggestionItem> = HashMap::new();

    // 1. Open tabs ("Switch to tab"), skipping the currently active tab
    for tab in tabs {
        if Some(tab.id.as_str()) == active_tab_id {
            continue;
        }
        if tab.url.trim().is_empty() {
            continue;
        }
        let disp = format_display_url(&tab.url);
        let title = if tab.title.trim().is_empty() {
            disp.clone()
        } else {
            tab.title.clone()
        };
        let Some(m_score) = match_score(&q_lower, &terms, &title, &tab.url, &disp) else {
            continue;
        };
        let key = normalize_dedupe_url(&tab.url);
        let hist_bonus = hist_map
            .get(&key)
            .map(|h| compute_frecency(h.visit_count, &h.last_visited, now) * 0.35)
            .unwrap_or(0.0);
        let score = 90.0 + m_score + hist_bonus;
        let tab_fav = tab
            .favicon
            .clone()
            .or_else(|| hist_map.get(&key).and_then(|h| h.favicon.clone()));
        by_url
            .entry(key)
            .and_modify(|existing| {
                if score > existing.score {
                    existing.score = score;
                }
                if existing.favicon.is_none() && tab_fav.is_some() {
                    existing.favicon = tab_fav.clone();
                }
            })
            .or_insert(SuggestionItem {
                kind: SuggestionKind::Tab,
                text: title,
                url: Some(tab.url.clone()),
                display_url: Some(disp),
                favicon: tab_fav,
                tab_id: Some(tab.id.clone()),
                score,
            });
    }

    // 2. Bookmarks
    for b in bookmarks {
        let disp = format_display_url(&b.url);
        let title = if b.title.trim().is_empty() {
            disp.clone()
        } else {
            b.title.clone()
        };
        let Some(m_score) = match_score(&q_lower, &terms, &title, &b.url, &disp) else {
            continue;
        };
        let key = normalize_dedupe_url(&b.url);
        let frecency = hist_map
            .get(&key)
            .map(|h| compute_frecency(h.visit_count, &h.last_visited, now))
            .unwrap_or(24.0);
        let score = 48.0 + frecency + m_score;

        match by_url.get_mut(&key) {
            Some(existing) => {
                // Keep open tab as "Switch to tab", just boost its rank if bookmark scored higher
                if score > existing.score {
                    existing.score = score;
                }
            }
            None => {
                let b_fav = b
                    .favicon
                    .clone()
                    .or_else(|| hist_map.get(&key).and_then(|h| h.favicon.clone()));
                by_url.insert(
                    key,
                    SuggestionItem {
                        kind: SuggestionKind::Bookmark,
                        text: title,
                        url: Some(b.url.clone()),
                        display_url: Some(disp),
                        favicon: b_fav,
                        tab_id: None,
                        score,
                    },
                );
            }
        }
    }

    // 3. History ranked by frecency
    for (key, h) in &hist_map {
        let disp = format_display_url(&h.url);
        let title = if h.title.trim().is_empty() {
            disp.clone()
        } else {
            h.title.clone()
        };
        let Some(m_score) = match_score(&q_lower, &terms, &title, &h.url, &disp) else {
            continue;
        };
        let frecency = compute_frecency(h.visit_count, &h.last_visited, now);
        let score = frecency + m_score;

        match by_url.get_mut(key) {
            Some(existing) => {
                if score > existing.score {
                    existing.score = score;
                }
            }
            None => {
                by_url.insert(
                    key.clone(),
                    SuggestionItem {
                        kind: SuggestionKind::History,
                        text: title,
                        url: Some(h.url.clone()),
                        display_url: Some(disp),
                        favicon: h.favicon.clone(),
                        tab_id: None,
                        score,
                    },
                );
            }
        }
    }

    let mut ranked: Vec<SuggestionItem> = by_url.into_values().collect();
    ranked.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.text.cmp(&b.text))
    });

    // Compute inline autocomplete against top URL matches (also check active tab if nothing else matched)
    let mut inline = compute_inline_completion(raw_query, &ranked);
    if inline.is_none() {
        if let Some(active_id) = active_tab_id {
            if let Some(active_tab) = tabs.iter().find(|t| t.id == active_id && t.is_web()) {
                let active_item = SuggestionItem {
                    kind: SuggestionKind::History,
                    text: active_tab.title.clone(),
                    url: Some(active_tab.url.clone()),
                    display_url: Some(format_display_url(&active_tab.url)),
                    favicon: active_tab.favicon.clone(),
                    tab_id: None,
                    score: 0.0,
                };
                inline = compute_inline_completion(raw_query, &[active_item]);
            }
        }
    }

    ranked.truncate(MAX_SUGGESTIONS);
    (ranked, inline)
}

pub struct SuggestionManager {
    client: reqwest::Client,
    latest_seq: AtomicU64,
    in_flight: Mutex<Option<tokio::task::AbortHandle>>,
}

impl SuggestionManager {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_millis(2500))
            .user_agent(crate::default_safari_ua())
            .build()
            .expect("failed to build reqwest suggestion client");
        Self {
            client,
            latest_seq: AtomicU64::new(0),
            in_flight: Mutex::new(None),
        }
    }

    pub fn advance_and_cancel(&self, seq: u64) {
        self.latest_seq.fetch_max(seq, Ordering::SeqCst);
        if let Some(handle) = self.in_flight.lock().unwrap().take() {
            handle.abort();
        }
    }

    pub fn cancel_current(&self) {
        self.latest_seq.fetch_add(1, Ordering::SeqCst);
        if let Some(handle) = self.in_flight.lock().unwrap().take() {
            handle.abort();
        }
    }

    pub async fn fetch_remote_suggestions(
        &self,
        engine: &str,
        query: &str,
        seq: u64,
    ) -> RemoteSuggestionsResult {
        if should_skip_remote_suggestions(query) {
            return RemoteSuggestionsResult {
                seq,
                query: query.to_string(),
                items: Vec::new(),
                stale: false,
            };
        }

        let prev_max = self.latest_seq.fetch_max(seq, Ordering::SeqCst);
        if seq < prev_max {
            return RemoteSuggestionsResult {
                seq,
                query: query.to_string(),
                items: Vec::new(),
                stale: true,
            };
        }

        let Ok(url) = build_suggest_endpoint_url(engine, query) else {
            return RemoteSuggestionsResult {
                seq,
                query: query.to_string(),
                items: Vec::new(),
                stale: false,
            };
        };

        let client = self.client.clone();
        let task = tokio::spawn(async move {
            let resp = client
                .get(url)
                .header(reqwest::header::ACCEPT, "application/json, text/plain, */*")
                .send()
                .await
                .ok()?;
            if !resp.status().is_success() {
                return None;
            }
            let body = resp.text().await.ok()?;
            Some(parse_opensearch_suggestions(&body))
        });

        let abort_handle = task.abort_handle();
        {
            let mut slot = self.in_flight.lock().unwrap();
            if let Some(prev) = slot.replace(abort_handle) {
                prev.abort();
            }
        }

        let result = task.await;

        let is_stale = self.latest_seq.load(Ordering::SeqCst) > seq;
        match result {
            Ok(Some(phrases)) if !is_stale => {
                let items = phrases
                    .into_iter()
                    .enumerate()
                    .map(|(idx, phrase)| SuggestionItem {
                        kind: SuggestionKind::Search,
                        text: phrase,
                        url: None,
                        display_url: None,
                        favicon: None,
                        tab_id: None,
                        score: 60.0 - (idx as f64) * 3.0,
                    })
                    .collect();
                RemoteSuggestionsResult {
                    seq,
                    query: query.to_string(),
                    items,
                    stale: false,
                }
            }
            Err(join_err) if join_err.is_cancelled() => RemoteSuggestionsResult {
                seq,
                query: query.to_string(),
                items: Vec::new(),
                stale: true,
            },
            _ => RemoteSuggestionsResult {
                seq,
                query: query.to_string(),
                items: Vec::new(),
                stale: is_stale,
            },
        }
    }
}

impl Default for SuggestionManager {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_urls_and_allows_search_queries() {
        assert!(should_skip_remote_suggestions(""));
        assert!(should_skip_remote_suggestions("   "));
        assert!(should_skip_remote_suggestions("https://reddit.com"));
        assert!(should_skip_remote_suggestions("http://example.com/a"));
        assert!(should_skip_remote_suggestions("navigator://history"));
        assert!(should_skip_remote_suggestions("about:blank"));
        assert!(should_skip_remote_suggestions("reddit.com"));
        assert!(should_skip_remote_suggestions("docs.rs/tauri"));
        assert!(should_skip_remote_suggestions("localhost"));
        assert!(should_skip_remote_suggestions("localhost:3000"));
        assert!(should_skip_remote_suggestions("127.0.0.1:8080"));

        assert!(!should_skip_remote_suggestions("rust"));
        assert!(!should_skip_remote_suggestions("rust async traits"));
        assert!(!should_skip_remote_suggestions("what is 3.14 pi"));
        assert!(!should_skip_remote_suggestions("weather today"));
    }

    #[test]
    fn parses_opensearch_and_duckduckgo_formats() {
        let ddg = r#"["rust", ["rust language", "rust programming", "rust language", "rustup"]]"#;
        assert_eq!(
            parse_opensearch_suggestions(ddg),
            vec!["rust language", "rust programming", "rustup"]
        );

        let phrase_fmt = r#"[{"phrase":"weather"}, {"phrase":"weather radar"}]"#;
        assert_eq!(
            parse_opensearch_suggestions(phrase_fmt),
            vec!["weather", "weather radar"]
        );
    }

    #[test]
    fn frecency_ranks_frequent_and_recent_above_stale() {
        let now = Utc::now();
        let recent = (now - chrono::Duration::minutes(10)).to_rfc3339();
        let old = (now - chrono::Duration::days(45)).to_rfc3339();

        let history = vec![
            HistoryEntry {
                id: "1".into(),
                url: "https://old-reddit-fan.com/".into(),
                title: "Old Site".into(),
                favicon: None,
                visited_at: old,
                visit_count: 1,
            },
            HistoryEntry {
                id: "2".into(),
                url: "https://www.reddit.com/r/rust".into(),
                title: "Rust on Reddit".into(),
                favicon: None,
                visited_at: recent.clone(),
                visit_count: 15,
            },
            HistoryEntry {
                id: "3".into(),
                url: "https://redfin.com/".into(),
                title: "Redfin".into(),
                favicon: None,
                visited_at: recent,
                visit_count: 1,
            },
        ];

        let (items, inline) = build_local_suggestions("red", &[], None, &history, &[], now);
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].url.as_deref(), Some("https://www.reddit.com/r/rust"));
        assert_eq!(
            inline,
            Some(InlineCompletion {
                completion: "reddit.com".into(),
                url: "https://reddit.com/".into(),
            })
        );
    }

    #[test]
    fn empty_query_returns_top_sites_and_open_tabs_surface_switch_to_tab() {
        let now = Utc::now();
        let recent = (now - chrono::Duration::minutes(5)).to_rfc3339();
        let history = vec![HistoryEntry {
            id: "1".into(),
            url: "https://github.com/tauri-apps/tauri".into(),
            title: "Tauri".into(),
            favicon: None,
            visited_at: recent,
            visit_count: 8,
        }];
        let bookmarks = vec![BookmarkEntry {
            id: "b1".into(),
            url: "https://docs.rs/".into(),
            title: "Docs.rs".into(),
            favicon: None,
            folder: "Dev".into(),
            created_at: now.to_rfc3339(),
        }];
        let tabs = vec![
            BrowserTab::new_home("tab-1".into()),
            BrowserTab::for_url("tab-2".into(), "https://github.com/tauri-apps/tauri"),
        ];

        let (empty_items, empty_inline) =
            build_local_suggestions("", &tabs, Some("tab-1"), &history, &bookmarks, now);
        assert!(empty_inline.is_none());
        assert_eq!(empty_items.len(), 2);
        assert_eq!(
            empty_items[0].url.as_deref(),
            Some("https://github.com/tauri-apps/tauri")
        );

        let (matched, inline) =
            build_local_suggestions("git", &tabs, Some("tab-1"), &history, &bookmarks, now);
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].kind, SuggestionKind::Tab);
        assert_eq!(matched[0].tab_id.as_deref(), Some("tab-2"));
        assert_eq!(
            inline.as_ref().map(|c| c.completion.as_str()),
            Some("github.com")
        );
    }

    #[test]
    fn resolves_search_shortcuts_and_scope_filters() {
        let now = Utc::now();
        let sc = resolve_search_shortcut("yt lofi beats").expect("yt shortcut");
        assert_eq!(sc.0, "yt");
        assert_eq!(sc.1, "YouTube");
        assert_eq!(sc.2, "lofi beats");
        assert!(sc.3.starts_with("https://www.youtube.com/results?search_query=lofi"));
        assert!(should_skip_remote_suggestions("yt lofi beats"));
        assert!(should_skip_remote_suggestions("@tabs foo"));

        let tabs = vec![BrowserTab::for_url("tab-1".into(), "https://docs.rs/tauri")];
        let (hints, _) = build_local_suggestions("@", &tabs, None, &[], &[], now);
        assert_eq!(hints.len(), 4);

        let (scoped, _) = build_local_suggestions("@tabs docs", &tabs, None, &[], &[], now);
        assert_eq!(scoped.len(), 1);
        assert_eq!(scoped[0].kind, SuggestionKind::Tab);

        let (pw, _) = build_local_suggestions("@passwords", &tabs, None, &[], &[], now);
        assert_eq!(pw.len(), 1);
        assert_eq!(pw[0].url.as_deref(), Some("navigator://passwords"));
    }
}
