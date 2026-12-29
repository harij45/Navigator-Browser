use crate::state::{
    default_title_for_url, win_wv_label, AppState, ChromeStateSnapshot, ContextMenuTarget,
};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

fn authorized_blob_downloads() -> &'static Mutex<HashMap<String, Instant>> {
    static MAP: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Marks a tab as having an active user-initiated context-menu blob download request.
pub fn authorize_blob_download_for_tab(tab_id: &str) {
    let mut map = authorized_blob_downloads().lock().unwrap();
    map.retain(|_, ts| ts.elapsed() < Duration::from_secs(60));
    map.insert(tab_id.to_string(), Instant::now());
}

fn consume_authorized_blob_download(tab_id: &str) -> bool {
    let mut map = authorized_blob_downloads().lock().unwrap();
    map.retain(|_, ts| ts.elapsed() < Duration::from_secs(60));
    map.remove(tab_id).is_some()
}

fn tab_open_rate_limiter() -> &'static Mutex<HashMap<String, VecDeque<Instant>>> {
    static MAP: OnceLock<Mutex<HashMap<String, VecDeque<Instant>>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn allow_tab_open_link(tab_id: &str) -> bool {
    let now = Instant::now();
    let mut map = tab_open_rate_limiter().lock().unwrap();
    let q = map.entry(tab_id.to_string()).or_default();
    while q.front().is_some_and(|t| now.duration_since(*t) > Duration::from_secs(2)) {
        q.pop_front();
    }
    if q.len() >= 10 {
        return false;
    }
    q.push_back(now);
    true
}

/// Verifies that a JS-reported URL shares the same origin as the authoritative `WKWebView` URL.
/// Returns the authoritative URL if a cross-origin spoof is attempted.
pub fn verify_reported_navigation_url(reported: &str, actual: Option<&Url>) -> String {
    let clean = reported.trim();
    let Some(actual_url) = actual else {
        return clean.to_string();
    };
    if !matches!(actual_url.scheme(), "http" | "https") {
        return actual_url.to_string();
    }
    if let Ok(rep_url) = Url::parse(clean) {
        if rep_url.origin() == actual_url.origin() {
            return clean.to_string();
        }
    }
    actual_url.to_string()
}
use tauri::{AppHandle, Emitter, Manager, State, Webview};
use tokio::sync::oneshot;
use url::Url;

pub fn reveal_path_in_file_manager(path: &std::path::Path) -> Result<(), String> {
    let _ = std::fs::create_dir_all(path);
    #[cfg(target_os = "macos")]
    let mut cmd = {
        let mut c = std::process::Command::new("open");
        c.arg(path);
        c
    };
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = std::process::Command::new("explorer");
        c.arg(path);
        c
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(path);
        c
    };
    cmd.spawn().map_err(|e| e.to_string())?;
    Ok(())
}

pub fn emit_chrome_state_snapshot_for_window(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    snapshot: &ChromeStateSnapshot,
) {
    crate::refresh_native_browser_tabs_menu(app, state);
    let _ = app.emit_to(win_wv_label(win_id, "browser-bar"), "chrome-state", snapshot.clone());
    let any_home_visible = if let Some(group) = snapshot
        .active_tab
        .as_ref()
        .and_then(|a| {
            snapshot
                .split_groups
                .iter()
                .find(|g| g.tab_ids.iter().any(|id| id == &a.id))
        })
    {
        group
            .tab_ids
            .iter()
            .filter_map(|id| snapshot.tabs.iter().find(|t| &t.id == id))
            .any(|t| t.is_home())
    } else {
        snapshot
            .active_tab
            .as_ref()
            .map(|t| t.is_home())
            .unwrap_or(true)
    };
    if any_home_visible {
        for slot in 0..=2 {
            let lbl = win_wv_label(win_id, crate::home_slot_base_label(slot));
            if app.get_webview(&lbl).is_some() {
                let _ = app.emit_to(lbl, "chrome-state", snapshot.clone());
            }
        }
    }
    if crate::is_tab_popover_visible_for(win_id) {
        let _ = app.emit_to(
            win_wv_label(win_id, "tab-popover"),
            "chrome-state",
            snapshot.clone(),
        );
    }
    if crate::is_menu_popover_visible_for(win_id) {
        let _ = app.emit_to(
            win_wv_label(win_id, "menu-popover"),
            "chrome-state",
            snapshot.clone(),
        );
    }
}

pub fn emit_chrome_state_for_window(app: &AppHandle, state: &AppState, win_id: &str) {
    let snapshot = state.snapshot_for_window(win_id);
    emit_chrome_state_snapshot_for_window(app, state, win_id, &snapshot);
}

pub fn emit_chrome_state_snapshot(
    app: &AppHandle,
    state: &AppState,
    snapshot: &ChromeStateSnapshot,
) {
    emit_chrome_state_snapshot_for_window(app, state, &snapshot.window_id, snapshot);
}

pub fn emit_chrome_state(app: &AppHandle, state: &AppState) {
    let wid = state.focused_window_id();
    emit_chrome_state_for_window(app, state, &wid);
}

pub fn emit_chrome_state_all_windows(app: &AppHandle, state: &AppState) {
    for wid in state.all_window_ids() {
        emit_chrome_state_for_window(app, state, &wid);
    }
}

pub async fn eval_tab_dispatch(
    app: &AppHandle,
    state: &AppState,
    tab_id: &str,
    payload: Value,
    wait_for_result: bool,
) -> Result<Value, String> {
    eval_tab_dispatch_with_timeout(app, state, tab_id, payload, wait_for_result, 30).await
}

pub async fn eval_tab_dispatch_with_timeout(
    app: &AppHandle,
    state: &AppState,
    tab_id: &str,
    mut payload: Value,
    wait_for_result: bool,
    timeout_secs: u64,
) -> Result<Value, String> {
    let webview = app
        .get_webview(tab_id)
        .ok_or_else(|| "Browser tab webview is not open.".to_string())?;

    // Resolve the token before registering any callback so an early error
    // cannot leave a dangling entry in `pending_callbacks`.
    let tab_bridge_token = state
        .tab_bridge_token_for(tab_id)
        .ok_or_else(|| "Tab bridge token unavailable.".to_string())?;

    let rx = if wait_for_result {
        let cb_id = uuid::Uuid::new_v4().to_string();
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("callbackId".to_string(), Value::String(cb_id.clone()));
        }
        let (tx, rx) = oneshot::channel();
        state
            .pending_callbacks
            .lock()
            .unwrap()
            .insert(cb_id.clone(), tx);
        Some((cb_id, rx))
    } else {
        None
    };

    let token_json = serde_json::to_string(&tab_bridge_token).map_err(|e| e.to_string())?;
    let payload_json = serde_json::to_string(&payload).map_err(|e| e.to_string())?;
    let script = format!(
        "(() => {{ const fn = window[Symbol.for('__wb_tab_dispatch')]; if (typeof fn === 'function') fn({token_json}, {payload_json}); }})();"
    );

    if let Err(err) = webview.eval(&script) {
        if let Some((cb_id, _)) = rx {
            state.pending_callbacks.lock().unwrap().remove(&cb_id);
        }
        return Err(err.to_string());
    }

    if let Some((cb_id, rx)) = rx {
        match tokio::time::timeout(Duration::from_secs(timeout_secs), rx).await {
            Ok(Ok(val)) => Ok(val),
            Ok(Err(_)) => Err("Browser tab callback channel closed.".to_string()),
            Err(_) => {
                state.pending_callbacks.lock().unwrap().remove(&cb_id);
                Err("Timed out waiting for browser tab response.".to_string())
            }
        }
    } else {
        Ok(json!({ "ok": true }))
    }
}

pub fn merge_json_patch(target: &mut Value, patch: &Value) {
    match (target, patch) {
        (Value::Object(t_map), Value::Object(p_map)) => {
            for (k, v) in p_map {
                if let Some(existing) = t_map.get_mut(k) {
                    merge_json_patch(existing, v);
                } else {
                    t_map.insert(k.clone(), v.clone());
                }
            }
        }
        (t, p) => {
            *t = p.clone();
        }
    }
}

fn opt_non_empty_str(msg: &Value, key: &str) -> Option<String> {
    msg.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn record_context_menu_target(state: &AppState, webview_label: &str, msg: &Value) {
    let selected_text = opt_non_empty_str(msg, "selectedText")
        .map(|s| s.chars().take(500).collect::<String>());
    let is_editable = msg
        .get("isEditable")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let target = ContextMenuTarget {
        webview_label: webview_label.to_string(),
        image_url: opt_non_empty_str(msg, "imageUrl"),
        media_url: opt_non_empty_str(msg, "mediaUrl"),
        link_url: opt_non_empty_str(msg, "linkUrl"),
        download_attr: opt_non_empty_str(msg, "downloadAttr"),
        page_url: opt_non_empty_str(msg, "pageUrl"),
        selected_text,
        is_editable,
        captured_at: Instant::now(),
    };
    *state.last_context_menu_target.lock().unwrap() = Some(target);
}

fn trigger_data_url_download_from_msg(
    app: &AppHandle,
    state: &Arc<AppState>,
    msg: &Value,
    is_private: bool,
) {
    let Some(data_url) = opt_non_empty_str(msg, "dataUrl") else {
        return;
    };
    let filename_hint = opt_non_empty_str(msg, "filenameHint");
    crate::downloader::start_data_url_download(
        app.clone(),
        state.clone(),
        data_url,
        filename_hint,
        is_private,
    );
}

#[tauri::command]
pub async fn tab_bridge_request(
    app: AppHandle,
    webview: Webview,
    state: State<'_, Arc<AppState>>,
    token: String,
    message: Value,
) -> Result<Value, String> {
    if !webview.label().starts_with("tab-")
        || !state.tab_bridge_token_matches(webview.label(), &token)
    {
        return Err("Unauthorized tab bridge call.".to_string());
    }
    let tab_id = webview.label().to_string();
    let win_id = webview.window().label().to_string();
    let msg_type = message.get("type").and_then(|v| v.as_str()).unwrap_or("");

    match msg_type {
        "BRIDGE_CALLBACK" => {
            if let Some(cb_id) = message.get("callbackId").and_then(|v| v.as_str()) {
                let result = message
                    .get("result")
                    .cloned()
                    .unwrap_or(json!({ "ok": true }));
                if let Some(tx) = state.pending_callbacks.lock().unwrap().remove(cb_id) {
                    let _ = tx.send(result);
                }
            }
            Ok(json!({ "ok": true }))
        }
        "OPEN_LINK_IN_TAB" => {
            if !allow_tab_open_link(&tab_id) {
                return Err("Too many tabs opened in a short period.".to_string());
            }
            let raw_url = message
                .get("url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let background = message
                .get("background")
                .and_then(|v| v.as_bool())
                .unwrap_or(true);
            if raw_url.starts_with("http://") || raw_url.starts_with("https://") {
                let _ = crate::open_url_in_new_tab_in_window(
                    &app,
                    state.inner(),
                    &win_id,
                    raw_url,
                    !background,
                    Some(&tab_id),
                )?;
            }
            Ok(json!({ "ok": true }))
        }
        "CYCLE_TAB" => {
            let delta = message.get("delta").and_then(|v| v.as_i64()).unwrap_or(1);
            let _ = crate::cycle_tab_in_window(&app, state.inner(), &win_id, delta);
            Ok(json!({ "ok": true }))
        }
        "PANE_FOCUS" => {
            let _ = crate::focus_split_pane_by_tab_id(&app, state.inner(), &win_id, &tab_id);
            Ok(json!({ "ok": true }))
        }
        "BACK_TRAP_DETECTED" => {
            let trapped_url = message
                .get("trappedUrl")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let via_url = message
                .get("viaUrl")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            crate::native::escape_back_trap_webview_native(&webview, trapped_url, via_url);
            Ok(json!({ "ok": true }))
        }
        "TAB_BLOCKED_COUNT" => {
            let host = message
                .get("host")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if !host.is_empty() && crate::content_filters::is_known_tracker_host(host) {
                let mut map = state.blocked_counts.lock().unwrap();
                let c = map.entry(tab_id.clone()).or_insert(0);
                *c = c.saturating_add(1);
            }
            Ok(json!({ "ok": true }))
        }
        "SCREEN_SHARING_STATE" => {
            let active = message
                .get("active")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let changed = {
                let mut guard = state.inner.write().unwrap();
                if let Some(tab) = guard.tab_by_id_mut(&tab_id) {
                    if tab.screen_sharing != active {
                        tab.screen_sharing = active;
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            };
            if changed {
                emit_chrome_state_for_window(&app, &state, &win_id);
            }
            Ok(json!({ "ok": true }))
        }
        "PAGE_NAVIGATED" => {
            state.blocked_counts.lock().unwrap().remove(&tab_id);
            let reported_url = message
                .get("url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            let actual_url = webview.url().ok();
            let url = verify_reported_navigation_url(reported_url, actual_url.as_ref());
            let title = message
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let raw_favicon = message
                .get("favicon")
                .and_then(|v| v.as_str())
                .map(|s| s.trim())
                .filter(|s| {
                    !s.is_empty()
                        && s.len() <= 32_768
                        && (s.starts_with("https://")
                            || s.starts_with("http://")
                            || s.starts_with("data:image/"))
                })
                .map(|s| s.to_string());
            let mut is_muted = false;
            let mut changed = false;
            let mut origin_changed_zoom: Option<f64> = None;
            let mut history_payload: Option<(String, String, Option<String>)> = None;
            if !url.is_empty() {
                let target_zoom = state.effective_zoom_for_url(&url);
                let mut guard = state.inner.write().unwrap();
                if let Some(entry) = guard.tab_by_id_mut(&tab_id) {
                    let prev_origin = Url::parse(&entry.url)
                        .ok()
                        .map(|u| u.origin().ascii_serialization());
                    let next_origin = Url::parse(&url)
                        .ok()
                        .map(|u| u.origin().ascii_serialization());
                    let next_favicon = if let Some(fav) = raw_favicon {
                        Some(fav)
                    } else if prev_origin != next_origin {
                        None
                    } else {
                        entry.favicon.clone()
                    };
                    let next_title = if !title.is_empty() {
                        title
                    } else {
                        default_title_for_url(&url)
                    };
                    if prev_origin != next_origin {
                        entry.reader_mode = false;
                        if (entry.zoom - target_zoom).abs() >= 0.01 {
                            entry.zoom = target_zoom;
                            origin_changed_zoom = Some(target_zoom);
                            changed = true;
                        }
                    }
                    if entry.url != url
                        || entry.favicon != next_favicon
                        || entry.title != next_title
                    {
                        entry.url = url.clone();
                        entry.favicon = next_favicon.clone();
                        entry.title = next_title.clone();
                        changed = true;
                    }
                    history_payload = Some((url, next_title, next_favicon));
                    is_muted = entry.muted;
                }
            }
            if let Some(z) = origin_changed_zoom {
                crate::native::set_webview_page_zoom_native(&webview, z);
            }
            if let Some((h_url, h_title, h_fav)) = history_payload {
                if state.record_history_visit_for_tab(&win_id, Some(&tab_id), &h_url, &h_title, h_fav) {
                    crate::emit_to_all_windows_chrome(&app, &state, "browser-history", "history-updated", ());
                }
            }
            if changed {
                state.persist_session_for_window(&win_id);
                emit_chrome_state_for_window(&app, &state, &win_id);
                let mut ext_props =
                    crate::webext::tab_props::URL | crate::webext::tab_props::TITLE;
                if origin_changed_zoom.is_some() {
                    ext_props |= crate::webext::tab_props::ZOOM_FACTOR;
                }
                crate::webext::notify_tab_properties_changed_native(&app, tab_id.clone(), ext_props);
            }
            crate::native::sync_webview_nav_state_native(&webview);
            Ok(json!({ "ok": true, "muted": is_muted }))
        }
        "QUERY_AUTOFILL_PROFILES" => {
            let ok_origin = webview
                .url()
                .ok()
                .is_some_and(|u| {
                    u.scheme() == "https"
                        || (u.scheme() == "http"
                            && matches!(
                                u.host_str().unwrap_or(""),
                                "localhost" | "127.0.0.1" | "::1"
                            ))
                });
            if !ok_origin {
                return Ok(json!({ "ok": true, "profiles": [] }));
            }
            let profiles = state.autofill.list();
            Ok(json!({ "ok": true, "profiles": profiles }))
        }
        "QUERY_SITE_PERMISSION" => {
            let raw_perm = message
                .get("permission")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let origin = webview
                .url()
                .ok()
                .filter(|u| matches!(u.scheme(), "http" | "https"))
                .map(|u| u.origin().ascii_serialization())
                .filter(|o| !o.is_empty() && o != "null")
                .unwrap_or_default();
            if origin.is_empty() {
                return Ok(json!({ "ok": true, "state": "denied" }));
            }
            let perm_state = state.effective_site_permission_state(&win_id, &origin, &raw_perm);
            Ok(json!({ "ok": true, "state": perm_state }))
        }
        "REQUEST_SITE_PERMISSION" => {
            let raw_perm = message
                .get("permission")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let perm = match raw_perm.as_str() {
                "camera" => "camera",
                "microphone" => "microphone",
                "location" | "geolocation" => "location",
                "notifications" | "notification" => "notifications",
                "clipboard" => "clipboard",
                "screen_capture" | "screencapture" | "display" => "screen_capture",
                _ => "",
            };
            // Always derive origin from authoritative WKWebView URL rather than trusting page JS
            let origin = webview
                .url()
                .ok()
                .filter(|u| matches!(u.scheme(), "http" | "https"))
                .map(|u| u.origin().ascii_serialization())
                .filter(|o| !o.is_empty() && o != "null")
                .unwrap_or_default();
            if origin.is_empty() || perm.is_empty() {
                return Ok(json!({ "ok": true, "allowed": false }));
            }
            let effective = state.effective_site_permission_state(&win_id, &origin, perm);
            let site_allowed = match effective {
                "granted" => true,
                "denied" => false,
                _ => {
                    let rx = crate::native::prompt_site_permission_native(
                        &app,
                        Some(tab_id.clone()),
                        origin.clone(),
                        perm.to_string(),
                    );
                    tokio::time::timeout(Duration::from_secs(60), rx)
                        .await
                        .ok()
                        .and_then(|r| r.ok())
                        .unwrap_or(false)
                }
            };
            if !site_allowed {
                return Ok(json!({ "ok": true, "allowed": false }));
            }
            let os_rx = crate::native::ensure_os_permission_native(&app, perm.to_string());
            let os_ok = tokio::time::timeout(Duration::from_secs(60), os_rx)
                .await
                .ok()
                .and_then(|r| r.ok())
                .unwrap_or(false);
            Ok(json!({ "ok": true, "allowed": os_ok }))
        }
        "SHOW_SITE_NOTIFICATION" => {
            let origin = webview
                .url()
                .ok()
                .filter(|u| matches!(u.scheme(), "http" | "https"))
                .map(|u| u.origin().ascii_serialization())
                .filter(|o| !o.is_empty() && o != "null")
                .unwrap_or_default();
            if origin.is_empty()
                || state.effective_site_permission_state(&win_id, &origin, "notifications")
                    != "granted"
            {
                return Ok(json!({ "ok": false }));
            }
            let host = url::Url::parse(&origin)
                .ok()
                .and_then(|u| u.host_str().map(|h| h.to_string()))
                .unwrap_or_else(|| origin.clone());
            let title = message
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .chars()
                .take(180)
                .collect::<String>();
            let body = message
                .get("body")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .chars()
                .take(500)
                .collect::<String>();
            crate::native::show_site_notification_native(&app, host, title, body);
            Ok(json!({ "ok": true }))
        }
        "TAB_AUDIO_STATE" => {
            let audible = message
                .get("audible")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let playing_video = message
                .get("playingVideo")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let pip_active = message
                .get("pipActive")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let is_muted = crate::update_tab_media_flags(
                &app,
                &state,
                &win_id,
                &tab_id,
                audible,
                playing_video,
                pip_active,
            );
            Ok(json!({ "ok": true, "muted": is_muted }))
        }
        "TAB_PIP_INTENT" => {
            crate::mark_tab_pip_intent(&app, &tab_id);
            Ok(json!({ "ok": true }))
        }
        "TOGGLE_TAB_PIP" => {
            crate::native::toggle_picture_in_picture_native(&webview);
            Ok(json!({ "ok": true }))
        }
        "CLOSE_PIP_KEEP_PLAYING" => {
            let closed = crate::close_active_pip_keep_playing(&app, &state);
            Ok(json!({ "ok": true, "closed": closed }))
        }
        "TAB_ELEMENT_FULLSCREEN" => {
            let active = message
                .get("active")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            crate::handle_tab_element_fullscreen_change(&app, &state, &tab_id, active);
            Ok(json!({ "ok": true }))
        }
        "CONTEXT_MENU_TARGET" => {
            record_context_menu_target(&state, webview.label(), &message);
            Ok(json!({ "ok": true }))
        }
        "DOWNLOAD_DATA_URL" => {
            // Only allow data-URL downloads initiated by a recent user context-menu action
            if !consume_authorized_blob_download(&tab_id) {
                return Err("Unauthorized download request.".to_string());
            }
            let is_private = state.is_window_private(&win_id);
            trigger_data_url_download_from_msg(&app, state.inner(), &message, is_private);
            Ok(json!({ "ok": true }))
        }
        "WEBEXT_STORE_STATUS" => {
            let store_source = message
                .get("storeSource")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let store_id = message
                .get("storeId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let supported = crate::webext::is_web_extension_supported_native();
            let installed = if !store_source.is_empty() && !store_id.is_empty() {
                let guard = state.inner.read().unwrap();
                guard
                    .browser_settings
                    .extensions
                    .web_extensions
                    .iter()
                    .find(|ext| {
                        ext.store_source.eq_ignore_ascii_case(&store_source)
                            && ext.store_id.eq_ignore_ascii_case(&store_id)
                    })
                    .map(|ext| (ext.id.clone(), ext.name.clone()))
            } else {
                None
            };
            Ok(json!({
                "ok": true,
                "supported": supported,
                "installed": installed.is_some(),
                "extId": installed.as_ref().map(|x| x.0.as_str()),
                "extName": installed.as_ref().map(|x| x.1.as_str()),
            }))
        }
        "WEBEXT_STORE_INSTALL" => {
            // Only allow store-initiated 1-click installs from Chrome Web Store or Firefox Add-ons tabs.
            let tab_host = webview
                .url()
                .ok()
                .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                .or_else(|| {
                    let guard = state.inner.read().unwrap();
                    guard
                        .tab_by_id(&tab_id)
                        .and_then(|t| Url::parse(&t.url).ok())
                        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                })
                .unwrap_or_default();
            let is_trusted_store = matches!(
                tab_host.as_str(),
                "chromewebstore.google.com" | "chrome.google.com" | "addons.mozilla.org"
            );
            if !is_trusted_store {
                return Err(
                    "Store install is only permitted from the Chrome Web Store or Firefox Add-ons."
                        .to_string(),
                );
            }
            let raw_url = message
                .get("url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim();
            if raw_url.is_empty() {
                return Err("Missing extension store URL.".to_string());
            }
            // Ensure the requested install URL itself points to a trusted store
            let install_host = Url::parse(raw_url)
                .ok()
                .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                .unwrap_or_default();
            if !matches!(
                install_host.as_str(),
                "chromewebstore.google.com" | "chrome.google.com" | "addons.mozilla.org"
            ) {
                return Err(
                    "Store install URL must belong to the Chrome Web Store or Firefox Add-ons."
                        .to_string(),
                );
            }
            let (record, _runtime) =
                crate::install_store_extension_from_url(&app, state.inner(), raw_url).await?;
            Ok(json!({
                "ok": true,
                "extension": {
                    "id": record.id,
                    "name": record.name,
                    "version": record.version,
                    "warning": record.warning,
                }
            }))
        }
        "WEBEXT_STORE_REMOVE" => {
            let tab_host = webview
                .url()
                .ok()
                .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                .or_else(|| {
                    let guard = state.inner.read().unwrap();
                    guard
                        .tab_by_id(&tab_id)
                        .and_then(|t| Url::parse(&t.url).ok())
                        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                })
                .unwrap_or_default();
            let is_trusted_store = matches!(
                tab_host.as_str(),
                "chromewebstore.google.com" | "chrome.google.com" | "addons.mozilla.org"
            );
            if !is_trusted_store {
                return Err(
                    "Store removal is only permitted from the Chrome Web Store or Firefox Add-ons."
                        .to_string(),
                );
            }
            let store_source = message
                .get("storeSource")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let store_id = message
                .get("storeId")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let found = if !store_source.is_empty() && !store_id.is_empty() {
                let guard = state.inner.read().unwrap();
                guard
                    .browser_settings
                    .extensions
                    .web_extensions
                    .iter()
                    .find(|ext| {
                        ext.store_source.eq_ignore_ascii_case(&store_source)
                            && ext.store_id.eq_ignore_ascii_case(&store_id)
                    })
                    .map(|ext| (ext.id.clone(), ext.name.clone(), ext.path.clone()))
            } else {
                None
            };
            let Some((ext_id, ext_name, ext_path)) = found else {
                return Ok(json!({ "ok": true, "removed": false, "installed": false }));
            };
            let confirmed =
                crate::webext::confirm_remove_web_extension_native(&app, ext_name)
                    .await
                    .unwrap_or(false);
            if !confirmed {
                return Ok(json!({ "ok": true, "removed": false, "installed": true }));
            }
            let updated = {
                let mut guard = state.inner.write().unwrap();
                guard
                    .browser_settings
                    .extensions
                    .web_extensions
                    .retain(|e| e.id != ext_id);
                guard.browser_settings.sanitize();
                guard.browser_settings.clone()
            };
            crate::settings::save_browser_settings(&state.data_dir, &updated)?;
            let _ = crate::sync_web_extensions_async(app.clone(), state.inner().clone()).await;
            crate::webext::remove_web_extension_package(&state.data_dir, &ext_path);
            crate::emit_to_all_windows_chrome(
                &app,
                state.inner(),
                "browser-settings",
                "settings-updated",
                crate::build_settings_payload(state.inner()),
            );
            Ok(json!({ "ok": true, "removed": true, "installed": false }))
        }
        "PREPARE_MEDIA_REMUX" => {
            let raw_url = message
                .get("url")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let referer = webview
                .url()
                .ok()
                .filter(|u| matches!(u.scheme(), "http" | "https"))
                .map(|u| u.to_string())
                .or_else(|| opt_non_empty_str(&message, "pageUrl"));
            if raw_url.is_empty() || (!raw_url.starts_with("http://") && !raw_url.starts_with("https://")) {
                return Ok(json!({ "ok": false, "error": "Invalid media URL." }));
            }
            if !state.media_remux.is_available() {
                return Ok(json!({ "ok": false, "available": false, "error": "ffmpeg not found." }));
            }
            let is_private = state.is_window_private(&win_id);
            let (ua, keep_signed_in) = {
                let guard = state.inner.read().unwrap();
                (
                    guard
                        .browser_settings
                        .effective_user_agent(crate::default_safari_ua())
                        .to_string(),
                    guard.browser_settings.keep_signed_in,
                )
            };
            let cookie_header = if let Ok(parsed_url) = Url::parse(&raw_url) {
                let cookie_rx = crate::native::get_cookie_header_for_url_native(
                    &app,
                    parsed_url,
                    is_private,
                    keep_signed_in,
                );
                tokio::time::timeout(Duration::from_millis(400), cookie_rx)
                    .await
                    .ok()
                    .and_then(|r| r.ok())
                    .flatten()
            } else {
                None
            };

            match state
                .media_remux
                .create_session(tab_id, raw_url, referer, cookie_header, ua)
                .await
            {
                Ok(hls_url) => Ok(json!({ "ok": true, "hlsUrl": hls_url })),
                Err(err) => Ok(json!({ "ok": false, "error": err })),
            }
        }
        "MEDIA_REMUX_STATUS" => {
            Ok(json!({ "ok": true, "available": state.media_remux.is_available() }))
        }
        "READER_MODE_STATE" => {
            let active = message
                .get("active")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let mut changed = false;
            {
                let mut guard = state.inner.write().unwrap();
                if let Some(entry) = guard.tab_by_id_mut(&tab_id) {
                    if entry.reader_mode != active {
                        entry.reader_mode = active;
                        changed = true;
                    }
                }
            }
            if changed {
                emit_chrome_state_for_window(&app, &state, &win_id);
            }
            Ok(json!({ "ok": true }))
        }
        "CLEANUP_MEDIA_REMUX" => {
            state.media_remux.cleanup_tab(&tab_id);
            Ok(json!({ "ok": true }))
        }
        "PASSWORD_QUERY" => {
            let parsed = webview.url().ok();
            let Some(url) = parsed.filter(|u| matches!(u.scheme(), "http" | "https")) else {
                return Ok(json!({ "ok": true, "credentials": [] }));
            };
            let host = url.host_str().unwrap_or("").to_ascii_lowercase();
            if host.is_empty() {
                return Ok(json!({ "ok": true, "credentials": [] }));
            }
            let host_clone = host.clone();
            let creds = tokio::task::spawn_blocking(move || {
                let mut out = crate::native::keychain_find_credentials_native(&host_clone);
                let alt_host = if let Some(stripped) = host_clone.strip_prefix("www.") {
                    stripped.to_string()
                } else {
                    format!("www.{host_clone}")
                };
                if !alt_host.is_empty() && alt_host != host_clone {
                    for c in crate::native::keychain_find_credentials_native(&alt_host) {
                        if !out
                            .iter()
                            .any(|e| e.username == c.username && e.password == c.password)
                        {
                            out.push(c);
                        }
                    }
                }
                out
            })
            .await
            .unwrap_or_default();
            Ok(json!({
                "ok": true,
                "host": host,
                "credentials": creds,
            }))
        }
        "PASSWORD_SAVE" => {
            if state.is_window_private(&win_id) {
                return Ok(json!({ "ok": false, "error": "Passwords are not saved in private windows." }));
            }
            let parsed = webview.url().ok();
            let Some(url) = parsed.filter(|u| matches!(u.scheme(), "http" | "https")) else {
                return Ok(json!({ "ok": false, "error": "Unsupported page URL." }));
            };
            let host = url.host_str().unwrap_or("").to_ascii_lowercase();
            let is_https = url.scheme() == "https";
            let username = message
                .get("username")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .to_string();
            let password = message
                .get("password")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if host.is_empty()
                || username.is_empty()
                || password.is_empty()
                || username.len() > 256
                || password.len() > 512
            {
                return Ok(json!({ "ok": false, "error": "Invalid credential payload." }));
            }
            let res = tokio::task::spawn_blocking(move || {
                crate::native::keychain_save_credential_native(&host, &username, &password, is_https)
            })
            .await
            .map_err(|e| e.to_string())?;
            match res {
                Ok(()) => Ok(json!({ "ok": true })),
                Err(err) => Ok(json!({ "ok": false, "error": err })),
            }
        }
        _ => Ok(json!({ "ok": true })),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_same_origin_navigation_and_blocks_cross_origin_spoof() {
        let actual = Url::parse("https://evil.example/phish").unwrap();
        // Same-origin SPA route update is accepted
        assert_eq!(
            verify_reported_navigation_url("https://evil.example/step-2?a=1", Some(&actual)),
            "https://evil.example/step-2?a=1"
        );
        // Cross-origin spoof attempt falls back to authoritative webview URL
        assert_eq!(
            verify_reported_navigation_url("https://bank.example/login", Some(&actual)),
            "https://evil.example/phish"
        );
    }

    #[test]
    fn blob_download_gate_requires_recent_authorization() {
        assert!(!consume_authorized_blob_download("tab-unauth-test"));
        authorize_blob_download_for_tab("tab-auth-test");
        assert!(consume_authorized_blob_download("tab-auth-test"));
        // Single-use token is consumed
        assert!(!consume_authorized_blob_download("tab-auth-test"));
    }
}
