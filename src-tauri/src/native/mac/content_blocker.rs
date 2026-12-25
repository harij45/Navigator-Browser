use block2::RcBlock;
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_foundation::{NSError, NSString};
use objc2_web_kit::{WKContentRuleList, WKContentRuleListStore, WKUserContentController, WKWebView};
use std::cell::RefCell;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};

const RULE_LIST_ID: &str = "navigator-content-blocker-v1";

const TRACKER_AND_AD_DOMAINS: &[&str] = &[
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
];

thread_local! {
    static CACHED_RULE_LIST: RefCell<Option<Retained<WKContentRuleList>>> = const { RefCell::new(None) };
    static CACHED_ENABLED: RefCell<bool> = const { RefCell::new(true) };
    static CACHED_RULES_KEY: RefCell<String> = const { RefCell::new(String::new()) };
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

pub fn build_content_blocker_rules_json(allowlist: &[String]) -> String {
    let unless_domains: Vec<String> = allowlist
        .iter()
        .map(|h| h.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|h| !h.is_empty())
        .map(|h| format!("*{h}"))
        .collect();

    let mut rules = Vec::with_capacity(TRACKER_AND_AD_DOMAINS.len());
    for domain in TRACKER_AND_AD_DOMAINS {
        let escaped = escape_domain_regex(domain);
        let mut trigger = serde_json::json!({
            "url-filter": format!("^https?://([a-z0-9-]+\\.)*{escaped}/"),
            "load-type": ["third-party"],
        });
        if !unless_domains.is_empty() {
            if let Some(obj) = trigger.as_object_mut() {
                obj.insert("unless-domain".to_string(), serde_json::json!(unless_domains));
            }
        }
        rules.push(serde_json::json!({
            "trigger": trigger,
            "action": { "type": "block" }
        }));
    }
    serde_json::to_string(&rules).unwrap_or_else(|_| "[]".to_string())
}

pub unsafe fn attach_cached_content_blocker_on_main(ucc: &WKUserContentController) {
    let enabled = CACHED_ENABLED.with(|c| *c.borrow());
    if !enabled {
        return;
    }
    CACHED_RULE_LIST.with(|cell| {
        if let Some(ref list) = *cell.borrow() {
            ucc.addContentRuleList(list);
        }
    });
}

fn apply_rule_list_to_labels(app: &AppHandle, enabled: bool, labels: &[String]) {
    for label in labels {
        if let Some(wv) = app.get_webview(label) {
            let _ = wv.with_webview(move |pv| unsafe {
                let wk = pv.inner() as *const WKWebView;
                if wk.is_null() {
                    return;
                }
                let ucc = (*wk).configuration().userContentController();
                ucc.removeAllContentRuleLists();
                if enabled {
                    attach_cached_content_blocker_on_main(&ucc);
                }
            });
        }
    }
}

pub fn sync_content_blocker_native(
    app: &AppHandle,
    enabled: bool,
    allowlist: Vec<String>,
    webview_labels: Vec<String>,
) {
    let app_main = app.clone();
    let _ = app.run_on_main_thread(move || {
        CACHED_ENABLED.with(|c| *c.borrow_mut() = enabled);

        let key = format!("{}|{}", if enabled { 1 } else { 0 }, allowlist.join(","));
        if !enabled {
            CACHED_RULES_KEY.with(|c| *c.borrow_mut() = key);
            apply_rule_list_to_labels(&app_main, false, &webview_labels);
            return;
        }

        let already_compiled = CACHED_RULES_KEY.with(|c| *c.borrow() == key)
            && CACHED_RULE_LIST.with(|cell| cell.borrow().is_some());
        if already_compiled {
            apply_rule_list_to_labels(&app_main, true, &webview_labels);
            return;
        }

        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let Some(store) = (unsafe { WKContentRuleListStore::defaultStore(mtm) }) else {
            return;
        };
        let json_rules = build_content_blocker_rules_json(&allowlist);
        let ns_id = NSString::from_str(RULE_LIST_ID);
        let ns_rules = NSString::from_str(&json_rules);

        let app_cb = app_main.clone();
        let labels_cb = Arc::new(Mutex::new(webview_labels));
        let key_cb = key.clone();

        let block = RcBlock::new(
            move |list_ptr: *mut WKContentRuleList, err_ptr: *mut NSError| {
                if !err_ptr.is_null() || list_ptr.is_null() {
                    return;
                }
                let retained = unsafe { Retained::retain(list_ptr) };
                let Some(list) = retained else {
                    return;
                };
                CACHED_RULE_LIST.with(|cell| {
                    *cell.borrow_mut() = Some(list);
                });
                CACHED_RULES_KEY.with(|c| *c.borrow_mut() = key_cb.clone());
                let enabled_now = CACHED_ENABLED.with(|c| *c.borrow());
                let labels = labels_cb.lock().unwrap().clone();
                apply_rule_list_to_labels(&app_cb, enabled_now, &labels);
            },
        );
        unsafe {
            store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
                Some(&ns_id),
                Some(&ns_rules),
                Some(&block),
            );
        }
    });
}
