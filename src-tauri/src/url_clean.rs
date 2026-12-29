//! Privacy-preserving tracking query parameter stripper.
//! Removes known analytics/ad-click parameters while preserving functional and OAuth/SSO parameters.

use url::Url;

const GLOBAL_TRACKING_PARAMS: &[&str] = &[
    "fbclid",
    "gclid",
    "dclid",
    "gbraid",
    "wbraid",
    "msclkid",
    "yclid",
    "mc_cid",
    "mc_eid",
    "igshid",
    "_hsenc",
    "_hsmi",
    "mkt_tok",
    "vero_id",
    "oly_enc_id",
    "oly_anon_id",
    "ref_src",
    "ref_url",
    "_openstat",
    "spm",
];

const OAUTH_PROTECTED_PARAMS: &[&str] = &[
    "code",
    "state",
    "redirect_uri",
    "client_id",
    "token",
    "access_token",
    "id_token",
    "nonce",
    "samlrequest",
    "samlresponse",
];

fn is_tracking_param(host: &str, key_lower: &str) -> bool {
    if key_lower.starts_with("utm_") {
        return true;
    }
    if GLOBAL_TRACKING_PARAMS.contains(&key_lower) {
        return true;
    }
    if key_lower == "si"
        && (host == "youtube.com"
            || host.ends_with(".youtube.com")
            || host == "youtu.be"
            || host == "open.spotify.com")
    {
        return true;
    }
    false
}

/// Returns `Some(cleaned_url)` if at least one tracking query parameter was removed,
/// or `None` if the URL was unchanged, non-HTTP(S), or looks like an OAuth/auth callback.
pub fn strip_tracking_params(raw_url: &str) -> Option<String> {
    let trimmed = raw_url.trim();
    let mut parsed = Url::parse(trimmed).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let _ = parsed.query()?;

    let path_lower = parsed.path().to_ascii_lowercase();
    if path_lower.contains("/oauth")
        || path_lower.contains("/authorize")
        || path_lower.contains("/saml")
        || path_lower.contains("/sso")
    {
        return None;
    }

    let pairs: Vec<(String, String)> = parsed
        .query_pairs()
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if pairs.is_empty() {
        return None;
    }

    if pairs
        .iter()
        .any(|(k, _)| OAUTH_PROTECTED_PARAMS.contains(&k.to_ascii_lowercase().as_str()))
    {
        return None;
    }

    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let kept: Vec<(String, String)> = pairs
        .iter()
        .filter(|(k, _)| !is_tracking_param(&host, &k.to_ascii_lowercase()))
        .cloned()
        .collect();

    if kept.len() == pairs.len() {
        return None;
    }

    if kept.is_empty() {
        parsed.set_query(None);
    } else {
        let mut ser = parsed.query_pairs_mut();
        ser.clear();
        for (k, v) in kept {
            ser.append_pair(&k, &v);
        }
        drop(ser);
    }

    let result = parsed.to_string();
    if result == trimmed {
        None
    } else {
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_known_tracking_params_and_preserves_real_params() {
        assert_eq!(
            strip_tracking_params("https://example.com/post?id=42&utm_source=x&fbclid=abc#top")
                .as_deref(),
            Some("https://example.com/post?id=42#top")
        );
        assert_eq!(
            strip_tracking_params("https://example.com/?gclid=123").as_deref(),
            Some("https://example.com/")
        );
        assert_eq!(
            strip_tracking_params("https://youtu.be/dQw4w9WgXcQ?si=share123&t=45").as_deref(),
            Some("https://youtu.be/dQw4w9WgXcQ?t=45")
        );
        // `si` on unrelated sites is untouched
        assert_eq!(strip_tracking_params("https://example.com/search?si=42"), None);
    }

    #[test]
    fn preserves_oauth_and_clean_urls() {
        assert_eq!(
            strip_tracking_params("https://auth.example.com/callback?code=abc&state=xyz&utm_source=x"),
            None
        );
        assert_eq!(
            strip_tracking_params("https://accounts.example.com/oauth2/authorize?utm_source=app&foo=1"),
            None
        );
        assert_eq!(strip_tracking_params("https://example.com/article?page=2"), None);
        assert_eq!(strip_tracking_params("navigator://settings"), None);
    }
}
