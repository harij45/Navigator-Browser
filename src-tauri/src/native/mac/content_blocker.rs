use block2::RcBlock;
use objc2::rc::Retained;
use objc2::MainThreadMarker;
use objc2_foundation::{NSError, NSString};
use objc2_web_kit::{WKContentRuleList, WKContentRuleListStore, WKUserContentController, WKWebView};
use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};

const ADS_RULE_LIST_ID: &str = "navigator-blocker-ads-v2";
const ANNOYANCES_RULE_LIST_ID: &str = "navigator-blocker-annoyances-v2";
const CUSTOM_RULE_LIST_ID: &str = "navigator-blocker-custom-v2";

thread_local! {
    static CACHED_ADS_LIST: RefCell<Option<Retained<WKContentRuleList>>> = const { RefCell::new(None) };
    static CACHED_ANNOYANCES_LIST: RefCell<Option<Retained<WKContentRuleList>>> = const { RefCell::new(None) };
    static CACHED_CUSTOM_LIST: RefCell<Option<Retained<WKContentRuleList>>> = const { RefCell::new(None) };
    static CACHED_ADS_KEY: RefCell<String> = const { RefCell::new(String::new()) };
    static CACHED_ANNOYANCES_KEY: RefCell<String> = const { RefCell::new(String::new()) };
    static CACHED_CUSTOM_KEY: RefCell<String> = const { RefCell::new(String::new()) };
    static CACHED_ENABLED: RefCell<bool> = const { RefCell::new(true) };
    static CACHED_ADS_ON: RefCell<bool> = const { RefCell::new(true) };
    static CACHED_ANNOYANCES_ON: RefCell<bool> = const { RefCell::new(true) };
    static CACHED_CUSTOM_ON: RefCell<bool> = const { RefCell::new(false) };
}

#[allow(dead_code)]
pub fn build_content_blocker_rules_json(allowlist: &[String]) -> String {
    let mut raw = String::new();
    for domain in crate::content_filters::BUILTIN_TRACKER_AND_AD_DOMAINS {
        raw.push_str("||");
        raw.push_str(domain);
        raw.push_str("^\n");
    }
    crate::content_filters::compile_abp_to_wk_rules(
        &raw,
        allowlist,
        crate::content_filters::MAX_ADS_RULES,
    )
    .0
}

pub unsafe fn attach_cached_content_blocker_on_main(ucc: &WKUserContentController) {
    if !CACHED_ENABLED.with(|c| *c.borrow()) {
        return;
    }
    if CACHED_ADS_ON.with(|c| *c.borrow()) {
        CACHED_ADS_LIST.with(|cell| {
            if let Some(ref list) = *cell.borrow() {
                ucc.addContentRuleList(list);
            }
        });
    }
    if CACHED_ANNOYANCES_ON.with(|c| *c.borrow()) {
        CACHED_ANNOYANCES_LIST.with(|cell| {
            if let Some(ref list) = *cell.borrow() {
                ucc.addContentRuleList(list);
            }
        });
    }
    if CACHED_CUSTOM_ON.with(|c| *c.borrow()) {
        CACHED_CUSTOM_LIST.with(|cell| {
            if let Some(ref list) = *cell.borrow() {
                ucc.addContentRuleList(list);
            }
        });
    }
}

fn apply_rule_lists_to_labels(app: &AppHandle, enabled: bool, labels: &[String]) {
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

fn compile_and_cache_slot(
    app: &AppHandle,
    store: &WKContentRuleListStore,
    list_id: &'static str,
    json_rules: String,
    key: String,
    slot: u8, // 0 = ads, 1 = annoyances, 2 = custom
    labels: Arc<Mutex<Vec<String>>>,
) {
    let ns_id = NSString::from_str(list_id);
    let ns_rules = NSString::from_str(&json_rules);
    let app_cb = app.clone();
    let block = RcBlock::new(
        move |list_ptr: *mut WKContentRuleList, err_ptr: *mut NSError| {
            if !err_ptr.is_null() || list_ptr.is_null() {
                return;
            }
            let Some(list) = (unsafe { Retained::retain(list_ptr) }) else {
                return;
            };
            match slot {
                0 => {
                    CACHED_ADS_LIST.with(|c| *c.borrow_mut() = Some(list));
                    CACHED_ADS_KEY.with(|c| *c.borrow_mut() = key.clone());
                }
                1 => {
                    CACHED_ANNOYANCES_LIST.with(|c| *c.borrow_mut() = Some(list));
                    CACHED_ANNOYANCES_KEY.with(|c| *c.borrow_mut() = key.clone());
                }
                _ => {
                    CACHED_CUSTOM_LIST.with(|c| *c.borrow_mut() = Some(list));
                    CACHED_CUSTOM_KEY.with(|c| *c.borrow_mut() = key.clone());
                }
            }
            let enabled_now = CACHED_ENABLED.with(|c| *c.borrow());
            let lbls = labels.lock().unwrap().clone();
            apply_rule_lists_to_labels(&app_cb, enabled_now, &lbls);
        },
    );
    unsafe {
        store.compileContentRuleListForIdentifier_encodedContentRuleList_completionHandler(
            Some(&ns_id),
            Some(&ns_rules),
            Some(&block),
        );
    }
}

pub fn sync_content_blocker_lists_native(
    app: &AppHandle,
    enabled: bool,
    allowlist: Vec<String>,
    ads_enabled: bool,
    annoyances_enabled: bool,
    custom_rules: Vec<String>,
    data_dir: PathBuf,
    webview_labels: Vec<String>,
) {
    let app_main = app.clone();
    let _ = app.run_on_main_thread(move || {
        CACHED_ENABLED.with(|c| *c.borrow_mut() = enabled);
        CACHED_ADS_ON.with(|c| *c.borrow_mut() = ads_enabled);
        CACHED_ANNOYANCES_ON.with(|c| *c.borrow_mut() = annoyances_enabled);
        CACHED_CUSTOM_ON.with(|c| *c.borrow_mut() = !custom_rules.is_empty());

        if !enabled {
            apply_rule_lists_to_labels(&app_main, false, &webview_labels);
            return;
        }

        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let Some(store) = (unsafe { WKContentRuleListStore::defaultStore(mtm) }) else {
            return;
        };

        let allow_key = allowlist.join(",");
        let labels_arc = Arc::new(Mutex::new(webview_labels.clone()));
        let mut any_recompiled = false;

        // 0: Ads & Trackers
        if ads_enabled {
            let ads_file_mtime = std::fs::metadata(
                crate::content_filters::filter_lists_dir(&data_dir).join("ads.txt"),
            )
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
            let key = format!("ads|{allow_key}|{ads_file_mtime}");
            let cached = CACHED_ADS_KEY.with(|c| *c.borrow() == key)
                && CACHED_ADS_LIST.with(|c| c.borrow().is_some());
            if !cached {
                any_recompiled = true;
                let (json_rules, _) =
                    crate::content_filters::build_ads_rules_json(&data_dir, &allowlist);
                compile_and_cache_slot(
                    &app_main,
                    &store,
                    ADS_RULE_LIST_ID,
                    json_rules,
                    key,
                    0,
                    labels_arc.clone(),
                );
            }
        }

        // 1: Cookie Banners & Annoyances (cosmetic hiding)
        if annoyances_enabled {
            let key = format!("annoy|{allow_key}");
            let cached = CACHED_ANNOYANCES_KEY.with(|c| *c.borrow() == key)
                && CACHED_ANNOYANCES_LIST.with(|c| c.borrow().is_some());
            if !cached {
                any_recompiled = true;
                let (json_rules, _) =
                    crate::content_filters::build_annoyances_rules_json(&data_dir, &allowlist);
                compile_and_cache_slot(
                    &app_main,
                    &store,
                    ANNOYANCES_RULE_LIST_ID,
                    json_rules,
                    key,
                    1,
                    labels_arc.clone(),
                );
            }
        }

        // 2: Custom User Rules
        if !custom_rules.is_empty() {
            let key = format!("custom|{allow_key}|{}", custom_rules.join("\n"));
            let cached = CACHED_CUSTOM_KEY.with(|c| *c.borrow() == key)
                && CACHED_CUSTOM_LIST.with(|c| c.borrow().is_some());
            if !cached {
                any_recompiled = true;
                let (json_rules, count) =
                    crate::content_filters::build_custom_rules_json(&custom_rules, &allowlist);
                if count > 0 {
                    compile_and_cache_slot(
                        &app_main,
                        &store,
                        CUSTOM_RULE_LIST_ID,
                        json_rules,
                        key,
                        2,
                        labels_arc.clone(),
                    );
                } else {
                    CACHED_CUSTOM_ON.with(|c| *c.borrow_mut() = false);
                    CACHED_CUSTOM_LIST.with(|c| *c.borrow_mut() = None);
                }
            }
        } else {
            CACHED_CUSTOM_ON.with(|c| *c.borrow_mut() = false);
            CACHED_CUSTOM_LIST.with(|c| *c.borrow_mut() = None);
            CACHED_CUSTOM_KEY.with(|c| c.borrow_mut().clear());
        }

        if !any_recompiled {
            apply_rule_lists_to_labels(&app_main, true, &webview_labels);
        }
    });
}

pub fn sync_content_blocker_native(
    app: &AppHandle,
    enabled: bool,
    allowlist: Vec<String>,
    webview_labels: Vec<String>,
) {
    let dummy_dir = std::env::temp_dir().join("navigator-filters-fallback");
    sync_content_blocker_lists_native(
        app,
        enabled,
        allowlist,
        true,
        true,
        Vec::new(),
        dummy_dir,
        webview_labels,
    );
}
