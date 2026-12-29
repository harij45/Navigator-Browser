pub mod native;
pub mod bridge;
pub mod content_filters;
pub mod downloader;
pub mod downloads;
pub mod history_db;
pub mod importer;
pub mod media_remux;
pub mod passwords_csv;
pub mod performance;
pub mod safebrowsing;
pub mod scripts;
pub mod settings;
pub mod shortcut_icons;
pub mod state;
pub mod storage;
pub mod suggestions;
pub mod updater;
pub mod url_clean;
pub mod webext;

use crate::native::ContextDownloadKind;
use crate::bridge::{
    emit_chrome_state, emit_chrome_state_all_windows, emit_chrome_state_for_window,
    emit_chrome_state_snapshot_for_window, eval_tab_dispatch, merge_json_patch,
    reveal_path_in_file_manager, tab_bridge_request,
};
use crate::downloader::{start_data_url_download, start_http_download};
use crate::downloads::{
    effective_download_dir, guess_filename_from_url, open_downloaded_file,
    reveal_file_in_file_manager, unique_destination_path, DownloadItem, DownloadState,
    DownloadsSnapshot,
};
use crate::scripts::build_tab_init_script;
use crate::settings::{
    load_home_background_data_url, remove_home_background_files, save_browser_settings,
    save_home_background, BrowserSettings,
};
use crate::state::{
    default_title_for_url, win_wv_label, AppState, BrowserTab, ChromeStateSnapshot, InternalPage,
    WindowTabState,
};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tauri::menu::{
    CheckMenuItem, Menu, MenuItem, MenuItemKind, PredefinedMenuItem, Submenu, WINDOW_SUBMENU_ID,
};

static BYPASS_QUIT_CONFIRM: AtomicBool = AtomicBool::new(false);
static SUPPRESS_AUTO_EXIT_ON_LAST_WINDOW_CLOSE: AtomicBool = AtomicBool::new(false);

pub fn set_bypass_quit_confirm(val: bool) {
    BYPASS_QUIT_CONFIRM.store(val, Ordering::SeqCst);
}

pub fn should_bypass_quit_confirm() -> bool {
    BYPASS_QUIT_CONFIRM.load(Ordering::SeqCst)
}

#[cfg(target_os = "macos")]
pub fn set_suppress_auto_exit_on_last_window_close(val: bool) {
    SUPPRESS_AUTO_EXIT_ON_LAST_WINDOW_CLOSE.store(val, Ordering::SeqCst);
}

#[cfg(target_os = "macos")]
pub fn take_suppress_auto_exit_on_last_window_close() -> bool {
    SUPPRESS_AUTO_EXIT_ON_LAST_WINDOW_CLOSE.swap(false, Ordering::SeqCst)
}

fn count_open_web_tabs(state: &Arc<AppState>) -> (usize, usize) {
    let guard = state.inner.read().unwrap();
    let mut total_web_tabs = 0usize;
    let mut web_windows = 0usize;
    for w in guard.windows.values() {
        let count = w.web_tab_count();
        if count > 0 {
            total_web_tabs += count;
            web_windows += 1;
        }
    }
    (total_web_tabs, web_windows)
}

const EXTENSIONS_SUBMENU_ID: &str = "menu_extensions_submenu";
use tauri::webview::{DownloadEvent, NewWindowResponse, PageLoadEvent, WebviewBuilder};
use tauri::window::WindowBuilder;
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Rect, State, WebviewUrl,
    WebviewWindowBuilder, WindowEvent,
};
use url::Url;


mod commands;
mod popovers;
mod tab_ops;
mod window_ops;
mod app_menu;
mod context_actions;
mod internal_windows;
mod layout;
mod media;
mod settings_apply;

pub(crate) use app_menu::*;
pub(crate) use context_actions::*;
pub use internal_windows::{
    open_or_focus_about_window, open_or_focus_downloads_window,
    open_or_focus_internal_page, open_or_focus_internal_page_in_window,
    open_or_focus_performance_window, open_or_focus_settings_window,
};
pub(crate) use internal_windows::*;
pub(crate) use layout::*;
pub(crate) use media::*;
pub use settings_apply::{
    apply_browser_settings_live, enforce_max_alive_webviews,
    reset_all_browser_tabs_to_home, reset_all_browser_tabs_to_home_in_window,
};
pub(crate) use settings_apply::*;

pub(crate) use commands::install_store_extension_from_url;
pub(crate) use popovers::*;
pub use tab_ops::{
    close_tab_by_id, create_new_home_tab, create_new_home_tab_in_window, cycle_tab,
    cycle_tab_in_window, open_url_in_new_tab, open_url_in_new_tab_in_window,
    reopen_closed_tab_in_window, reset_active_tab_to_home_in_window,
    select_tab_by_shortcut_index_in_window, switch_to_tab,
};
pub(crate) use tab_ops::*;
pub use window_ops::{create_browser_window, parse_launch_options, LaunchOptions};
pub(crate) use window_ops::*;

pub(crate) fn default_safari_ua() -> &'static str {
    crate::native::default_safari_ua()
}
pub(crate) const TOP_BAR_H: f64 = 40.0;
pub(crate) const BOOKMARKS_BAR_H: f64 = 28.0;
pub(crate) const TRAFFIC_LIGHT_X: f64 = 13.0;
pub(crate) const FRAME_INSET: f64 = 8.0;
pub(crate) const CARD_RADIUS: f64 = 10.0;

pub(crate) fn top_chrome_height(state: &AppState) -> f64 {
    if state.inner.read().unwrap().browser_settings.show_bookmarks_bar {
        TOP_BAR_H + BOOKMARKS_BAR_H
    } else {
        TOP_BAR_H
    }
}

pub(crate) fn emit_bookmarks_updated(app: &AppHandle, state: &AppState) {
    emit_to_all_windows_chrome(app, state, "browser-bookmarks", "bookmarks-updated", ());
    emit_to_all_windows_chrome(app, state, "browser-bar", "bookmarks-updated", ());
}

pub(crate) fn toggle_bookmarks_bar(app: &AppHandle, state: &Arc<AppState>) -> Result<bool, String> {
    let (next, updated) = {
        let mut guard = state.inner.write().unwrap();
        let next = !guard.browser_settings.show_bookmarks_bar;
        guard.browser_settings.show_bookmarks_bar = next;
        guard.browser_settings.sanitize();
        (next, guard.browser_settings.clone())
    };
    save_browser_settings(&state.data_dir, &updated)?;
    apply_browser_settings_live(app, state);
    Ok(next)
}

pub fn emit_to_all_windows_chrome<S: serde::Serialize + Clone>(
    app: &AppHandle,
    state: &AppState,
    base_label: &str,
    event: &str,
    payload: S,
) {
    for wid in state.all_window_ids() {
        let _ = app.emit_to(win_wv_label(&wid, base_label), event, payload.clone());
    }
}

pub(crate) fn window_id_for_webview(webview: &tauri::Webview, state: &AppState) -> String {
    let win = webview.window();
    let lbl = win.label();
    if state.inner.read().unwrap().windows.contains_key(lbl) {
        lbl.to_string()
    } else {
        state.focused_window_id()
    }
}

pub fn is_tab_popover_visible_for(win_id: &str) -> bool {
    tab_popover_map()
        .lock()
        .unwrap()
        .get(win_id)
        .map(|s| s.visible)
        .unwrap_or(false)
}

pub fn is_menu_popover_visible_for(win_id: &str) -> bool {
    menu_popover_map()
        .lock()
        .unwrap()
        .get(win_id)
        .map(|s| s.visible)
        .unwrap_or(false)
}

pub fn is_tab_popover_visible() -> bool {
    tab_popover_map()
        .lock()
        .unwrap()
        .values()
        .any(|s| s.visible)
}

pub fn is_menu_popover_visible() -> bool {
    menu_popover_map()
        .lock()
        .unwrap()
        .values()
        .any(|s| s.visible)
}

pub(crate) fn attach_download_handler<R: tauri::Runtime>(
    builder: WebviewBuilder<R>,
    app: &AppHandle,
    state: &Arc<AppState>,
) -> WebviewBuilder<R> {
    let app_dl = app.clone();
    let state_dl = state.clone();
    builder.on_download(move |webview, event| match event {
        DownloadEvent::Requested { url, destination } => {
            clear_tab_loading_state(&app_dl, &state_dl, webview.label());
            let is_private = state_dl.is_tab_private(webview.label());
            if matches!(url.scheme(), "http" | "https") {
                let suggested = Some(destination.clone());
                let referer = webview.url().ok().map(|u| u.to_string());
                start_http_download(
                    app_dl.clone(),
                    state_dl.clone(),
                    url.clone(),
                    suggested,
                    referer,
                    is_private,
                );
                return false;
            }

            // blob: / data: downloads
            let dl_dir = {
                let guard = state_dl.inner.read().unwrap();
                effective_download_dir(&guard.browser_settings.downloads.download_dir)
            };
            let _ = std::fs::create_dir_all(&dl_dir);
            let filename = guess_filename_from_url(&url, Some(destination.as_path()));
            let target_path = unique_destination_path(&dl_dir, &filename);
            *destination = target_path.clone();

            let final_name = target_path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(&filename)
                .to_string();
            let id = uuid::Uuid::new_v4().to_string();
            state_dl.downloads.insert_item(DownloadItem {
                id,
                is_private,
                url: url.to_string(),
                filename: final_name,
                path: target_path.to_string_lossy().to_string(),
                host: "local".to_string(),
                total_bytes: None,
                downloaded_bytes: 0,
                speed_bps: 0.0,
                eta_seconds: None,
                state: DownloadState::Downloading,
                error: None,
                started_at: chrono::Utc::now().to_rfc3339(),
                finished_at: None,
                accepts_ranges: false,
                part_path: None,
            });
            emit_downloads_state(&app_dl, &state_dl);
            show_download_toast_if_enabled(&app_dl, &state_dl);
            true
        }
        DownloadEvent::Finished { url, path, success } => {
            // HTTP/HTTPS downloads are owned by reqwest (start_http_download); ignore
            // cancelled WKDownload callbacks so they never race or mark them failed.
            if matches!(url.scheme(), "http" | "https") {
                return true;
            }
            if let Some(id) = state_dl.downloads.find_active_by_url(url.as_str()) {
                let final_bytes = path
                    .as_ref()
                    .and_then(|p| std::fs::metadata(p).ok())
                    .map(|m| m.len());
                state_dl.downloads.finish_item(
                    &id,
                    if success {
                        DownloadState::Completed
                    } else {
                        DownloadState::Failed
                    },
                    path,
                    final_bytes,
                    if success {
                        None
                    } else {
                        Some("Download failed.".to_string())
                    },
                );
                emit_downloads_state(&app_dl, &state_dl);
                schedule_download_toast_auto_hide(&app_dl, &state_dl);
            }
            true
        }
        _ => true,
    })
}


pub(crate) fn reload_tab_by_id(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
) -> Result<(), String> {
    let (win_id, tab_url, was_sleeping) = {
        let guard = state.inner.read().unwrap();
        let Some(tab) = guard.tab_by_id(tab_id) else {
            return Ok(());
        };
        if !tab.is_web() {
            return Ok(());
        }
        (
            guard.window_id_for_tab(tab_id),
            tab.url.clone(),
            tab.sleeping,
        )
    };
    if let Some(sv) = app.get_webview(tab_id) {
        if let Some(pdf_path) = extract_local_pdf_path(&tab_url) {
            crate::native::load_file_url_native(&sv, &pdf_path);
        } else {
            if let Some(wid) = win_id.as_deref() {
                {
                    let mut guard = state.inner.write().unwrap();
                    if let Some(tab) = guard.tab_by_id_mut(tab_id) {
                        tab.loading = true;
                        tab.progress = 0.08;
                    }
                }
                let _ = app.emit_to(
                    win_wv_label(wid, "browser-bar"),
                    "tab-load-progress",
                    json!({ "tabId": tab_id, "progress": 0.08, "loading": true }),
                );
                emit_chrome_state_for_window(app, state, wid);
            }
            crate::native::reload_webview_native(&sv, Some(tab_url));
            start_tab_progress_poller(app.clone(), state.clone(), tab_id.to_string());
        }
        return Ok(());
    }
    if was_sleeping || !tab_url.is_empty() {
        let is_visible = win_id
            .as_deref()
            .and_then(|wid| {
                state
                    .inner
                    .read()
                    .unwrap()
                    .window(wid)
                    .map(|w| w.visible_tab_ids().iter().any(|id| id == tab_id))
            })
            .unwrap_or(true);
        ensure_tab_webview(app, state, tab_id, &tab_url, is_visible)?;
        if let Some(tab) = state.inner.write().unwrap().tab_by_id_mut(tab_id) {
            tab.sleeping = false;
        }
        if let Some(wid) = win_id {
            emit_chrome_state_for_window(app, state, &wid);
            apply_layout_for_window(app, state, &wid);
        }
    }
    Ok(())
}

pub fn should_allow_popup_window(url: &Url, has_popup_size: bool) -> bool {
    if !has_popup_size {
        return false;
    }
    let scheme = url.scheme();
    if scheme == "about" {
        return true;
    }
    if scheme != "http" && scheme != "https" {
        return false;
    }
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    let path = url.path().to_ascii_lowercase();
    let query = url.query().unwrap_or("").to_ascii_lowercase();

    if matches!(
        host.as_str(),
        "accounts.google.com"
            | "appleid.apple.com"
            | "idmsa.apple.com"
            | "login.microsoftonline.com"
            | "login.live.com"
            | "accounts.spotify.com"
            | "auth.openai.com"
            | "id.atlassian.com"
            | "login.yahoo.com"
            | "signin.aws.amazon.com"
    ) || host.ends_with(".auth0.com")
        || host.ends_with(".okta.com")
        || host.ends_with(".clerk.accounts.dev")
        || host.ends_with(".amazoncognito.com")
        || host.starts_with("accounts.")
        || host.starts_with("auth.")
        || host.starts_with("login.")
        || host.starts_with("signin.")
        || host.starts_with("sso.")
        || host.starts_with("oauth.")
    {
        return true;
    }

    if (host == "github.com" && path.starts_with("/login/oauth"))
        || ((host == "facebook.com" || host == "www.facebook.com") && path.contains("/dialog/oauth"))
        || ((host == "discord.com" || host == "www.discord.com") && path.starts_with("/oauth2"))
        || ((host == "x.com" || host == "twitter.com") && path.contains("/oauth"))
        || ((host == "reddit.com" || host == "www.reddit.com") && path.starts_with("/api/v1/authorize"))
        || path.starts_with("/__/auth/")
    {
        return true;
    }

    let auth_query = query.contains("redirect_uri=")
        || query.contains("client_id=")
        || query.contains("response_type=");
    if query.contains("redirect_uri=") && query.contains("client_id=") {
        return true;
    }

    if has_popup_size {
        let auth_path = path.contains("oauth")
            || path.contains("authorize")
            || path.contains("signin")
            || path.contains("sign-in")
            || path.contains("/login")
            || path.contains("/oidc")
            || path.contains("/sso")
            || path.contains("/saml")
            || path.contains("/idp")
            || path.contains("/auth/");
        if auth_path || auth_query {
            return true;
        }
    }

    false
}

pub(crate) fn clear_tab_loading_state(app: &AppHandle, state: &AppState, tab_id: &str) {
    let win_opt = {
        let mut guard = state.inner.write().unwrap();
        let wid = guard.window_id_for_tab(tab_id);
        if let Some(tab) = guard.tab_by_id_mut(tab_id) {
            if tab.loading || tab.progress > 0.0 {
                tab.loading = false;
                tab.progress = 0.0;
                wid
            } else {
                None
            }
        } else {
            None
        }
    };
    if let Some(wid) = win_opt {
        let _ = app.emit_to(
            win_wv_label(&wid, "browser-bar"),
            "tab-load-progress",
            json!({ "tabId": tab_id, "progress": 0.0, "loading": false }),
        );
        emit_chrome_state_for_window(app, state, &wid);
    }
}

fn tab_progress_poller_gen() -> &'static std::sync::Mutex<HashMap<String, u64>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<HashMap<String, u64>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

pub(crate) fn start_tab_progress_poller(app: AppHandle, state: Arc<AppState>, tab_id: String) {
    let my_gen = {
        let mut map = tab_progress_poller_gen().lock().unwrap();
        let next = map.get(&tab_id).copied().unwrap_or(0).wrapping_add(1);
        map.insert(tab_id.clone(), next);
        next
    };
    tauri::async_runtime::spawn(async move {
        let started = std::time::Instant::now();
        let mut last_sent = -1.0_f64;
        while started.elapsed() < std::time::Duration::from_secs(20) {
            if tab_progress_poller_gen()
                .lock()
                .unwrap()
                .get(&tab_id)
                .copied()
                != Some(my_gen)
            {
                return;
            }
            let (still_loading, wid_opt) = {
                let guard = state.inner.read().unwrap();
                (
                    guard.tab_by_id(&tab_id).map(|t| t.loading).unwrap_or(false),
                    guard.window_id_for_tab(&tab_id),
                )
            };
            if !still_loading {
                return;
            }
            let Some(wv) = app.get_webview(&tab_id) else {
                clear_tab_loading_state(&app, &state, &tab_id);
                return;
            };
            let rx = crate::native::read_webview_progress_native(&wv);
            let (is_loading, prog) = tokio::time::timeout(std::time::Duration::from_millis(250), rx)
                .await
                .ok()
                .and_then(|r| r.ok())
                .unwrap_or((still_loading, last_sent.max(0.1)));
            if tab_progress_poller_gen()
                .lock()
                .unwrap()
                .get(&tab_id)
                .copied()
                != Some(my_gen)
            {
                return;
            }
            let clamped = prog.clamp(0.06, 1.0);
            if !is_loading {
                clear_tab_loading_state(&app, &state, &tab_id);
                return;
            }
            if (clamped - last_sent).abs() >= 0.015 {
                last_sent = clamped;
                if let Some(tab) = state.inner.write().unwrap().tab_by_id_mut(&tab_id) {
                    tab.progress = clamped;
                }
                if let Some(wid) = wid_opt {
                    let _ = app.emit_to(
                        win_wv_label(&wid, "browser-bar"),
                        "tab-load-progress",
                        json!({ "tabId": tab_id, "progress": clamped, "loading": true }),
                    );
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(140)).await;
        }
        // Safety net: if a blocked tracker or ad iframe kept WKWebView.isLoading true
        // past the timeout, clear the spinner so Reload never stays stuck as Stop.
        if tab_progress_poller_gen()
            .lock()
            .unwrap()
            .get(&tab_id)
            .copied()
            == Some(my_gen)
        {
            clear_tab_loading_state(&app, &state, &tab_id);
        }
    });
}

pub fn ensure_tab_webview(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
    initial_url: &str,
    visible_hint: bool,
) -> Result<(), String> {
    let win_id = state
        .inner
        .read()
        .unwrap()
        .window_id_for_tab(tab_id)
        .unwrap_or_else(|| state.focused_window_id());
    if app.get_webview(tab_id).is_some() {
        state.inner.write().unwrap().touch_tab_lru_in(&win_id, tab_id);
        return Ok(());
    }
    let window = app
        .get_window(&win_id)
        .ok_or_else(|| format!("Window '{win_id}' not found."))?;

    // Built-in local image viewer tab (`navigator://image?path=...`)
    if let Some(img_path) = extract_image_viewer_path(initial_url) {
        let focused = state
            .inner
            .read()
            .unwrap()
            .window(&win_id)
            .map(|w| w.window_focused)
            .unwrap_or(true);
        let is_fs = is_window_fullscreen(&window);
        let inset = if is_fs { 0.0 } else { FRAME_INSET };
        let radius = if is_fs { 0.0 } else { CARD_RADIUS };
        let border_alpha = if is_fs {
            0.0
        } else if focused {
            0.10
        } else {
            0.05
        };
        let top_h = top_chrome_height(state);
        let encoded = percent_encoding::utf8_percent_encode(
            &img_path.to_string_lossy(),
            percent_encoding::NON_ALPHANUMERIC,
        )
        .to_string();
        let (is_priv, is_light) = {
            let guard = state.inner.read().unwrap();
            (
                guard.window(&win_id).map(|w| w.is_private).unwrap_or(false),
                resolve_effective_is_light(&guard.browser_settings.theme),
            )
        };
        let (_, base_bg, _) = theme_colors(is_priv, is_light);
        let builder = WebviewBuilder::new(
            tab_id,
            WebviewUrl::App(format!("image-viewer.html?path={encoded}").into()),
        )
        .accept_first_mouse(true)
        .disable_drag_drop_handler()
        .background_color(base_bg);
        let wv = window
            .add_child(
                builder,
                LogicalPosition::new(inset, top_h),
                LogicalSize::new(600.0, 600.0),
            )
            .map_err(|e| e.to_string())?;
        if !visible_hint {
            hide_webview_cached(&wv);
        }
        crate::native::configure_child_webview_autoresizing(
            &wv,
            crate::native::ChildWebviewResizeMode::ContentFill,
        );
        crate::native::install_webview_drag_drop_hook(&wv);
        crate::native::style_webview_card(&wv, radius, border_alpha);
        {
            let mut guard = state.inner.write().unwrap();
            if let Some(tab) = guard.tab_by_id_mut(tab_id) {
                tab.loading = false;
                tab.progress = 0.0;
                tab.title = default_title_for_url(initial_url);
            }
            if let Some(win) = guard.window_mut(&win_id) {
                win.created_tab_webviews.insert(tab_id.to_string());
                win.touch_tab_lru(tab_id);
            }
        }
        enforce_max_alive_webviews(app, state);
        return Ok(());
    }

    if let Some(vs_id) = extract_view_source_id(initial_url) {
        let is_fs = is_window_fullscreen(&window);
        let inset = if is_fs { 0.0 } else { FRAME_INSET };
        let radius = if is_fs { 0.0 } else { CARD_RADIUS };
        let focused_win = state
            .inner
            .read()
            .unwrap()
            .window(&win_id)
            .map(|w| w.window_focused)
            .unwrap_or(true);
        let border_alpha = if is_fs { 0.0 } else if focused_win { 0.10 } else { 0.05 };
        let top_h = top_chrome_height(state);
        let encoded = percent_encoding::utf8_percent_encode(
            &vs_id,
            percent_encoding::NON_ALPHANUMERIC,
        )
        .to_string();
        let (is_priv, is_light) = {
            let guard = state.inner.read().unwrap();
            (
                guard.window(&win_id).map(|w| w.is_private).unwrap_or(false),
                resolve_effective_is_light(&guard.browser_settings.theme),
            )
        };
        let (_, base_bg, _) = theme_colors(is_priv, is_light);
        let init_js = build_chrome_init_script(&win_id, is_priv, is_light);
        let builder = WebviewBuilder::new(
            tab_id,
            WebviewUrl::App(format!("view-source.html?id={encoded}").into()),
        )
        .accept_first_mouse(true)
        .disable_drag_drop_handler()
        .background_color(base_bg)
        .initialization_script(&init_js);
        let wv = window
            .add_child(
                builder,
                LogicalPosition::new(inset, top_h),
                LogicalSize::new(600.0, 600.0),
            )
            .map_err(|e| e.to_string())?;
        if !visible_hint {
            hide_webview_cached(&wv);
        }
        crate::native::configure_child_webview_autoresizing(
            &wv,
            crate::native::ChildWebviewResizeMode::ContentFill,
        );
        crate::native::style_webview_card(&wv, radius, border_alpha);
        {
            let mut guard = state.inner.write().unwrap();
            if let Some(tab) = guard.tab_by_id_mut(tab_id) {
                tab.loading = false;
                tab.progress = 0.0;
                tab.title = default_title_for_url(initial_url);
            }
            if let Some(win) = guard.window_mut(&win_id) {
                win.created_tab_webviews.insert(tab_id.to_string());
                win.touch_tab_lru(tab_id);
            }
        }
        enforce_max_alive_webviews(app, state);
        return Ok(());
    }

    let parsed_url: Url = initial_url
        .parse()
        .map_err(|_| "Invalid tab URL.".to_string())?;
    let local_pdf_path = extract_local_pdf_path(initial_url);

    let (ua, is_custom_ua, perms, allow_pip_fs, suspend_hidden, keep_signed_in, is_private_win, focused, is_active_tab) = {
        let guard = state.inner.read().unwrap();
        let s = &guard.browser_settings;
        let win = guard.window(&win_id);
        let custom = s.user_agent_mode == "custom" && !s.custom_user_agent.trim().is_empty();
        (
            s.effective_user_agent(default_safari_ua()).to_string(),
            custom,
            s.permissions.clone(),
            s.allow_pip_and_fullscreen,
            s.suspend_hidden_browser,
            s.keep_signed_in,
            win.map(|w| w.is_private).unwrap_or(false),
            win.map(|w| w.window_focused).unwrap_or(true),
            win.and_then(|w| w.active_tab_id.as_deref()) == Some(tab_id),
        )
    };
    let page_zoom = state.effective_zoom_for_url(initial_url);
    {
        let mut guard = state.inner.write().unwrap();
        if let Some(t) = guard.tab_by_id_mut(tab_id) {
            t.zoom = page_zoom;
        }
    }

    let state_for_load = state.clone();
    let tab_id_for_load = tab_id.to_string();
    let app_for_nw = app.clone();
    let state_for_nw = state.clone();
    let tab_id_for_nw = tab_id.to_string();

    let initial_webview_url = if local_pdf_path.is_some() {
        Url::parse("about:blank").expect("valid about:blank url")
    } else {
        parsed_url.clone()
    };

    // Each tab webview gets its own bridge token so a leaked token is only
    // valid for the tab it came from.
    let tab_bridge_token = state.issue_tab_bridge_token(tab_id);
    let media_remux_available = state.media_remux.is_available();
    #[allow(unused_mut)]
    let mut raw_builder = WebviewBuilder::new(tab_id, WebviewUrl::External(initial_webview_url))
        .accept_first_mouse(true)
        .disable_drag_drop_handler()
        .initialization_script(build_tab_init_script(
            &tab_bridge_token,
            &perms,
            media_remux_available,
        ));

    let persistent_store = keep_signed_in && !is_private_win;
    let mut attached_custom_cfg = false;

    // Always attach the shared WKWebExtensionController on macOS 15.4+ (and use the owning
    // WKWebExtensionContext.webViewConfiguration when opening extension pages like Options).
    // The configuration also sets `applicationNameForUserAgent` to match the host Safari
    // version across pages, popups, Web Workers, and Service Workers.
    #[cfg(target_os = "macos")]
    if let Some(cfg) = crate::webext::create_tab_webview_configuration_native(
        app,
        persistent_store,
        is_private_win,
        Some(initial_url.to_string()),
        allow_pip_fs,
    ) {
        raw_builder = raw_builder.with_webview_configuration(cfg);
        attached_custom_cfg = true;
    }

    // Only override customUserAgent when the user explicitly selected a custom UA or when
    // running without our macOS WKWebViewConfiguration (so native Safari UA stays authentic).
    if is_custom_ua || !attached_custom_cfg {
        raw_builder = raw_builder.user_agent(&ua);
    }

    if !persistent_store && !attached_custom_cfg {
        raw_builder = raw_builder.incognito(true);
    }

    let builder = attach_download_handler(
        raw_builder
            .on_permission_request(|_, _| tauri::webview::PermissionResponse::Deny)
            .on_new_window(move |url, features| {
                let has_popup_size = features.size().is_some();
                if should_allow_popup_window(&url, has_popup_size) {
                    return NewWindowResponse::Allow;
                }
                if matches!(
                    url.scheme(),
                    "http" | "https" | "webkit-extension" | "safari-web-extension"
                ) {
                    let target = url.to_string();
                    let app_c = app_for_nw.clone();
                    let state_c = state_for_nw.clone();
                    let after_id = tab_id_for_nw.clone();
                    let _ = app_for_nw.run_on_main_thread(move || {
                        let wid = state_c
                            .inner
                            .read()
                            .unwrap()
                            .window_id_for_tab(&after_id)
                            .unwrap_or_else(|| state_c.focused_window_id());
                        let _ = open_url_in_new_tab_in_window(
                            &app_c,
                            &state_c,
                            &wid,
                            &target,
                            true,
                            Some(&after_id),
                        );
                    });
                }
                NewWindowResponse::Deny
            })
            .on_page_load(move |webview, payload| {
                let url_str = payload.url().to_string();
                if url_str == "about:blank" || url_str.is_empty() {
                    return;
                }
                let started = matches!(payload.event(), PageLoadEvent::Started);
                let owner_win_id = webview.window().label().to_string();
                let mut should_mute = false;
                let mut record_hist: Option<(String, String, Option<String>)> = None;
                {
                    let mut guard = state_for_load.inner.write().unwrap();
                    if let Some(entry) = guard.tab_by_id_mut(&tab_id_for_load) {
                        let prev_url = entry.url.clone();
                        let prev_origin = Url::parse(&prev_url)
                            .ok()
                            .map(|u| u.origin().ascii_serialization());
                        let next_origin = Url::parse(&url_str)
                            .ok()
                            .map(|u| u.origin().ascii_serialization());
                        entry.loading = started;
                        entry.progress = if started { 0.12 } else { 1.0 };
                        entry.url = url_str.clone();
                        if prev_origin != next_origin {
                            entry.favicon = None;
                        }
                        if started {
                            entry.audible = false;
                        }
                        if started
                            || entry.title.is_empty()
                            || entry.title == "New Tab"
                            || prev_url != url_str
                        {
                            entry.title = default_title_for_url(&url_str);
                        }
                        if !started {
                            record_hist = Some((
                                entry.url.clone(),
                                entry.title.clone(),
                                entry.favicon.clone(),
                            ));
                        }
                        should_mute = entry.muted;
                    }
                }
                if should_mute {
                    apply_tab_muted_to_webview(&webview, true);
                }
                if started {
                    hide_omnibox_popover_now(webview.app_handle(), &owner_win_id);
                    let _ = webview.app_handle().emit_to(
                        win_wv_label(&owner_win_id, "browser-bar"),
                        "tab-load-progress",
                        json!({ "tabId": tab_id_for_load, "progress": 0.12, "loading": true }),
                    );
                    start_tab_progress_poller(
                        webview.app_handle().clone(),
                        state_for_load.clone(),
                        tab_id_for_load.clone(),
                    );
                } else {
                    let _ = webview.app_handle().emit_to(
                        win_wv_label(&owner_win_id, "browser-bar"),
                        "tab-load-progress",
                        json!({ "tabId": tab_id_for_load, "progress": 1.0, "loading": false }),
                    );
                    if let Ok(parsed) = Url::parse(&url_str) {
                        if let Some(host) = parsed.host_str() {
                            if host.eq_ignore_ascii_case("chromewebstore.google.com")
                                || host.eq_ignore_ascii_case("chrome.google.com")
                                || host.eq_ignore_ascii_case("addons.mozilla.org")
                            {
                                let _ = webview.eval(crate::scripts::store_ext_helper_script());
                            }
                        }
                    }
                    if let Some((h_url, h_title, h_fav)) = record_hist {
                        if state_for_load.record_history_visit_for_tab(
                            &owner_win_id,
                            Some(&tab_id_for_load),
                            &h_url,
                            &h_title,
                            h_fav,
                        ) {
                            emit_to_all_windows_chrome(
                                webview.app_handle(),
                                &state_for_load,
                                "browser-history",
                                "history-updated",
                                (),
                            );
                        }
                    }
                    state_for_load.persist_session_for_window(&owner_win_id);
                }
                emit_chrome_state_for_window(webview.app_handle(), &state_for_load, &owner_win_id);
                crate::webext::notify_tab_properties_changed_native(
                    webview.app_handle(),
                    tab_id_for_load.clone(),
                    crate::webext::tab_props::LOADING
                        | crate::webext::tab_props::URL
                        | crate::webext::tab_props::TITLE,
                );
            }),
        app,
        state,
    );

    let is_fs = is_window_fullscreen(&window);
    let inset = if is_fs { 0.0 } else { FRAME_INSET };
    let radius = if is_fs { 0.0 } else { CARD_RADIUS };
    let border_alpha = if is_fs {
        0.0
    } else if focused {
        0.10
    } else {
        0.05
    };
    let top_h = top_chrome_height(state);
    let (init_w, init_h) = window
        .inner_size()
        .ok()
        .map(|phys| {
            let scale = window.scale_factor().unwrap_or(1.0);
            let logical: LogicalSize<f64> = phys.to_logical(scale);
            let w = (logical.width.max(480.0) - 2.0 * inset).max(320.0);
            let h = (logical.height.max(360.0) - top_h - inset).max(120.0);
            (w, h)
        })
        .unwrap_or((1000.0, 700.0));
    let wv = window
        .add_child(
            builder,
            LogicalPosition::new(inset, top_h),
            LogicalSize::new(init_w, init_h),
        )
        .map_err(|e| e.to_string())?;

    if !visible_hint {
        hide_webview_cached(&wv);
    }

    crate::native::configure_tab_webview_native(
        &wv,
        page_zoom,
        allow_pip_fs,
        suspend_hidden,
        true,
        radius,
        border_alpha,
        Some(initial_url.to_string()),
    );
    crate::webext::notify_tab_opened_native(
        app,
        tab_id.to_string(),
        Some(wv.clone()),
        is_active_tab,
    );
    if let Some(ref pdf_path) = local_pdf_path {
        crate::native::load_file_url_native(&wv, pdf_path);
    }

    {
        let mut guard = state.inner.write().unwrap();
        if let Some(win) = guard.window_mut(&win_id) {
            win.created_tab_webviews.insert(tab_id.to_string());
            win.touch_tab_lru(tab_id);
        }
    }
    let evict_app = app.clone();
    let evict_state = state.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(120)).await;
        enforce_max_alive_webviews(&evict_app, &evict_state);
    });
    Ok(())
}


pub fn run() {
    let launch_opts = parse_launch_options(std::env::args());

    tauri::Builder::default()
        .setup(move |app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .unwrap_or_else(|_| std::env::temp_dir().join("navigator-data"));
            let _ = std::fs::create_dir_all(&data_dir);

            let state = Arc::new(AppState::new_with_options(
                data_dir,
                launch_opts.is_private,
                launch_opts.new_window,
                launch_opts.initial_url.as_deref(),
            ));
            app.manage(state.clone());

            // Initialize local Phishing / Malware Safe Browsing cache and schedule periodic feed updates.
            {
                let sb_enabled = state.inner.read().unwrap().browser_settings.safe_browsing_enabled;
                crate::safebrowsing::init_from_disk(&state.data_dir, sb_enabled);
                tauri::async_runtime::spawn(async {
                    tokio::time::sleep(std::time::Duration::from_secs(4)).await;
                    if crate::safebrowsing::needs_background_refresh() {
                        crate::safebrowsing::refresh_feeds_in_background().await;
                    }
                    let mut interval = tokio::time::interval(std::time::Duration::from_secs(6 * 3600));
                    interval.tick().await;
                    loop {
                        interval.tick().await;
                        if crate::safebrowsing::is_enabled() {
                            crate::safebrowsing::refresh_feeds_in_background().await;
                        }
                    }
                });
            }

            let state_perm_lookup = state.clone();
            let state_perm_save = state.clone();
            let app_perm_save = app.handle().clone();
            crate::native::register_site_permission_callbacks(
                move |origin, perm| {
                    let wid = state_perm_lookup.focused_window_id();
                    state_perm_lookup.get_site_permission(&wid, origin, perm)
                },
                move |origin, perm, decision| {
                    let wid = state_perm_save.focused_window_id();
                    state_perm_save.set_site_permission(&wid, origin, perm, decision);
                    if !state_perm_save.is_window_private(&wid) {
                        let rules = state_perm_save.site_permissions.list();
                        emit_to_all_windows_chrome(
                            &app_perm_save,
                            &state_perm_save,
                            "browser-settings",
                            "site-permissions-updated",
                            json!({ "rules": rules }),
                        );
                    }
                },
            );

            let app_perm_prompt = app.handle().clone();
            let state_perm_prompt = state.clone();
            crate::native::register_site_permission_prompt_callback(move |req, responder| {
                let app_c = app_perm_prompt.clone();
                let state_c = state_perm_prompt.clone();
                let responder_cell = std::sync::Arc::new(std::sync::Mutex::new(Some(responder)));
                let fallback_cell = responder_cell.clone();
                let scheduled = app_perm_prompt.run_on_main_thread(move || {
                    if let Some(cb) = responder_cell.lock().unwrap().take() {
                        crate::popovers::show_permission_popover(&app_c, &state_c, req, cb);
                    }
                });
                if scheduled.is_err() {
                    if let Some(cb) = fallback_cell.lock().unwrap().take() {
                        cb(false, false);
                    }
                }
            });

            let app_nav_idle = app.handle().clone();
            let state_nav_idle = state.clone();
            crate::native::register_navigation_idle_callback(move |tab_id| {
                clear_tab_loading_state(&app_nav_idle, &state_nav_idle, tab_id);
            });
            let app_pdf_mime = app.handle().clone();
            let state_pdf_mime = state.clone();
            crate::native::register_pdf_mime_changed_callback(move |tab_id, _is_pdf| {
                let wid_opt = state_pdf_mime.inner.read().unwrap().window_id_for_tab(tab_id);
                if let Some(wid) = wid_opt {
                    let app_c = app_pdf_mime.clone();
                    let state_c = state_pdf_mime.clone();
                    let _ = app_pdf_mime.run_on_main_thread(move || {
                        apply_layout_for_window(&app_c, &state_c, &wid);
                        emit_chrome_state_for_window(&app_c, &state_c, &wid);
                    });
                }
            });
            let app_nav_hist = app.handle().clone();
            let state_nav_hist = state.clone();
            crate::native::register_nav_history_state_callback(
                move |tab_id, can_go_back, can_go_forward| {
                    let changed_win = {
                        let mut guard = state_nav_hist.inner.write().unwrap();
                        let wid = guard.window_id_for_tab(tab_id);
                        if let Some(tab) = guard.tab_by_id_mut(tab_id) {
                            if tab.can_go_back != can_go_back || tab.can_go_forward != can_go_forward {
                                tab.can_go_back = can_go_back;
                                tab.can_go_forward = can_go_forward;
                                wid
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    };
                    if let Some(wid) = changed_win {
                        emit_chrome_state_for_window(&app_nav_hist, &state_nav_hist, &wid);
                    }
                },
            );
            let app_http_dl = app.handle().clone();
            let state_http_dl = state.clone();
            crate::native::register_http_download_callback(
                move |tab_id, url_str, suggested_name, referer, is_main_frame| {
                    if is_main_frame {
                        clear_tab_loading_state(&app_http_dl, &state_http_dl, tab_id);
                    }
                    if let Ok(parsed) = Url::parse(url_str) {
                        let suggested = suggested_name
                            .map(|s| s.trim().to_string())
                            .filter(|s| !s.is_empty())
                            .map(PathBuf::from);
                        let is_private = state_http_dl.is_tab_private(tab_id);
                        start_http_download(
                            app_http_dl.clone(),
                            state_http_dl.clone(),
                            parsed,
                            suggested,
                            referer,
                            is_private,
                        );
                    }
                },
            );
            if !launch_opts.is_private {
                crate::native::clear_service_worker_registrations_native(app.handle());
            }

            let app_cm = app.handle().clone();
            let state_cm = state.clone();
            crate::native::register_context_menu_download_handler(
                move |kind, webview_label, page_url| {
                    handle_context_menu_download(
                        app_cm.clone(),
                        state_cm.clone(),
                        kind,
                        webview_label,
                        page_url,
                    );
                },
            );
            let state_cm_info = state.clone();
            crate::native::register_context_menu_info_provider(
                move |webview_label, page_url| {
                    provide_context_menu_page_info(&state_cm_info, webview_label, page_url)
                },
            );
            let app_cm_act = app.handle().clone();
            let state_cm_act = state.clone();
            crate::native::register_context_menu_action_handler(
                move |action, webview_label, page_url| {
                    handle_context_menu_action(
                        app_cm_act.clone(),
                        state_cm_act.clone(),
                        action,
                        webview_label,
                        page_url,
                    );
                },
            );
            let app_fd = app.handle().clone();
            let state_fd = state.clone();
            crate::native::register_file_drop_callback(move |webview_label, paths| {
                if paths.is_empty() {
                    return;
                }
                let app_main = app_fd.clone();
                let state_main = state_fd.clone();
                let _ = app_fd.run_on_main_thread(move || {
                    let wid = webview_label
                        .as_deref()
                        .and_then(|lbl| {
                            let guard = state_main.inner.read().unwrap();
                            if let Some(w) = guard.window_id_for_tab(lbl) {
                                return Some(w);
                            }
                            drop(guard);
                            app_main.get_webview(lbl).and_then(|wv| {
                                let wlbl = wv.window().label().to_string();
                                if state_main.inner.read().unwrap().windows.contains_key(&wlbl) {
                                    Some(wlbl)
                                } else {
                                    None
                                }
                            })
                        })
                        .unwrap_or_else(|| state_main.focused_window_id());
                    let total = paths.len();
                    for (idx, path) in paths.into_iter().enumerate() {
                        let switch_to = idx + 1 == total;
                        let _ = open_local_file_in_browser(
                            &app_main,
                            &state_main,
                            &wid,
                            &path,
                            switch_to,
                        );
                    }
                });
            });

            let initial_pos = launch_opts.window_x.zip(launch_opts.window_y);
            let window = attach_browser_window_chrome_and_events(
                app.handle(),
                &state,
                "main",
                launch_opts.is_private,
                initial_pos,
                true,
            )
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))?;

            app_menu::install_app_menu(app, &state)?;


            crate::webext::init_web_extension_host(app.handle().clone(), state.clone());
            {
                let pdf_app = app.handle().clone();
                let pdf_state = state.clone();
                crate::native::register_pdf_view_callback(move |ev| match ev {
                    crate::native::PdfViewEvent::StateChanged {
                        win_id,
                        tab_id,
                        page,
                        page_count,
                        zoom,
                        zoom_mode,
                    } => {
                        {
                            let mut map = pdf_viewer_chrome_map().lock().unwrap();
                            let st = map.entry(win_id.clone()).or_default();
                            st.last_page = page;
                            st.last_zoom = zoom;
                            st.zoom_mode = zoom_mode.clone();
                        }
                        let is_priv = pdf_state.is_window_private(&win_id);
                        if !is_priv {
                            if let Some(pref_key) =
                                crate::commands::pdf_pref_key_for_tab(&pdf_state, &tab_id)
                            {
                                pdf_state.pdf_prefs.set(&pref_key, page, zoom, &zoom_mode);
                            }
                        }
                        let payload = json!({
                            "page": page,
                            "pageCount": page_count,
                            "zoom": zoom,
                            "zoomMode": zoom_mode,
                        });
                        let _ = pdf_app.emit_to(
                            win_wv_label(&win_id, "pdf-viewer-bar"),
                            "pdf-viewer-state",
                            payload.clone(),
                        );
                        let _ = pdf_app.emit_to(
                            win_wv_label(&win_id, "pdf-viewer-sidebar"),
                            "pdf-viewer-state",
                            payload,
                        );
                    }
                    crate::native::PdfViewEvent::DocumentMutated {
                        win_id,
                        tab_id,
                        output_path,
                    } => {
                        let _ = crate::commands::commit_external_pdf_mutation(
                            &pdf_app,
                            &pdf_state,
                            &win_id,
                            &tab_id,
                            output_path,
                        );
                    }
                    crate::native::PdfViewEvent::Shortcut { win_id, action } => {
                        let _ = pdf_app.emit_to(
                            win_wv_label(&win_id, "pdf-viewer-bar"),
                            "pdf-viewer-shortcut",
                            json!({ "action": action }),
                        );
                    }
                });
            }
            {
                let div_app = app.handle().clone();
                let div_state = state.clone();
                crate::native::register_split_divider_callback(move |ev| match ev {
                    crate::native::SplitDividerEvent::Drag {
                        win_id,
                        divider_index,
                        window_x,
                    } => {
                        let Some(window) = div_app.get_window(&win_id) else {
                            return;
                        };
                        let Ok(phys_size) = window.inner_size() else {
                            return;
                        };
                        let scale = window.scale_factor().unwrap_or(1.0);
                        let logical: LogicalSize<f64> = phys_size.to_logical(scale);
                        let win_w = logical.width.max(480.0);
                        let is_fs = is_window_fullscreen(&window);
                        let inset = if is_fs { 0.0 } else { FRAME_INSET };
                        let full_w = (win_w - 2.0 * inset).max(320.0);

                        let adjusted = {
                            let mut guard = div_state.inner.write().unwrap();
                            let Some(win) = guard.window_mut(&win_id) else {
                                return;
                            };
                            let Some(group) = win.active_split_group() else {
                                return;
                            };
                            let gid = group.id.clone();
                            let n = group.tab_ids.len();
                            if n < 2 {
                                return;
                            }
                            let usable_w = (full_w - SPLIT_GAP * ((n - 1) as f64)).max(200.0);
                            let frac = ((window_x - inset) - (divider_index as f64) * SPLIT_GAP)
                                / usable_w;
                            win.adjust_split_divider(&gid, divider_index, frac)
                        };
                        if adjusted {
                            apply_layout_for_window(&div_app, &div_state, &win_id);
                        }
                    }
                    crate::native::SplitDividerEvent::EndDrag { win_id } => {
                        div_state.persist_session_for_window(&win_id);
                        emit_chrome_state_for_window(&div_app, &div_state, &win_id);
                    }
                    crate::native::SplitDividerEvent::Reset { win_id, .. } => {
                        let reset = {
                            let mut guard = div_state.inner.write().unwrap();
                            let Some(win) = guard.window_mut(&win_id) else {
                                return;
                            };
                            let Some(gid) = win.active_split_group().map(|g| g.id.clone()) else {
                                return;
                            };
                            win.reset_split_ratios(&gid)
                        };
                        if reset {
                            apply_layout_for_window_animated(&div_app, &div_state, &win_id);
                            div_state.persist_session_for_window(&win_id);
                            emit_chrome_state_for_window(&div_app, &div_state, &win_id);
                        }
                    }
                    crate::native::SplitDividerEvent::SwapAdjacent {
                        win_id,
                        divider_index,
                    } => {
                        let left_tid = {
                            let guard = div_state.inner.read().unwrap();
                            guard
                                .window(&win_id)
                                .and_then(|w| w.active_split_group())
                                .and_then(|g| g.tab_ids.get(divider_index).cloned())
                        };
                        if let Some(tid) = left_tid {
                            let _ = move_split_pane_in_window(&div_app, &div_state, &win_id, &tid, 1);
                        }
                    }
                    crate::native::SplitDividerEvent::NewSplitTab { win_id } => {
                        let _ = split_with_new_tab_in_window(&div_app, &div_state, &win_id);
                    }
                    crate::native::SplitDividerEvent::RemovePane { win_id, pane_index } => {
                        let target_tid = {
                            let guard = div_state.inner.read().unwrap();
                            guard
                                .window(&win_id)
                                .and_then(|w| w.active_split_group())
                                .and_then(|g| g.tab_ids.get(pane_index).cloned())
                        };
                        if let Some(tid) = target_tid {
                            let _ = unsplit_tab_in_window(&div_app, &div_state, &win_id, &tid, false);
                        }
                    }
                    crate::native::SplitDividerEvent::UnsplitAll { win_id } => {
                        let first_tid = {
                            let guard = div_state.inner.read().unwrap();
                            guard
                                .window(&win_id)
                                .and_then(|w| w.active_split_group())
                                .and_then(|g| g.tab_ids.first().cloned())
                        };
                        if let Some(tid) = first_tid {
                            let _ = unsplit_tab_in_window(&div_app, &div_state, &win_id, &tid, true);
                        }
                    }
                    crate::native::SplitDividerEvent::ClosePane { win_id, pane_index } => {
                        let target_tid = {
                            let guard = div_state.inner.read().unwrap();
                            guard
                                .window(&win_id)
                                .and_then(|w| w.active_split_group())
                                .and_then(|g| g.tab_ids.get(pane_index).cloned())
                        };
                        if let Some(tid) = target_tid {
                            let _ = close_tab_by_id(&div_app, &div_state, &tid);
                        }
                    }
                });
            }
            // Start loading enabled WebExtensions immediately so contexts are registered
            // as early as possible during startup.
            {
                let ext_app = app.handle().clone();
                let ext_state = state.clone();
                tauri::async_runtime::spawn(async move {
                    let webext_on = ext_state
                        .inner
                        .read()
                        .unwrap()
                        .browser_settings
                        .extensions
                        .experimental_web_extensions;
                    if webext_on {
                        let status =
                            sync_web_extensions_async(ext_app.clone(), ext_state.clone()).await;
                        if !status.loaded_ids.is_empty() {
                            // Give the initial window layout and first navigation a brief beat
                            // to settle, then reload any visible HTTP(S) tabs that started
                            // before async extension registration finished so content scripts
                            // attach cleanly without stranding a provisional load.
                            tokio::time::sleep(std::time::Duration::from_millis(180)).await;
                            let visible_web_tabs: Vec<String> = {
                                let guard = ext_state.inner.read().unwrap();
                                guard
                                    .focused_window()
                                    .map(|w| {
                                        w.visible_tab_ids()
                                            .into_iter()
                                            .filter(|tid| {
                                                w.tab_by_id(tid).is_some_and(|t| {
                                                    t.is_web()
                                                        && !t.sleeping
                                                        && (t.url.starts_with("http://")
                                                            || t.url.starts_with("https://"))
                                                })
                                            })
                                            .collect()
                                    })
                                    .unwrap_or_default()
                            };
                            for tid in visible_web_tabs {
                                if ext_app.get_webview(&tid).is_some() {
                                    let _ = reload_tab_by_id(&ext_app, &ext_state, &tid);
                                }
                            }
                        }
                    }
                });
            }
            {
                let ext_upd_app = app.handle().clone();
                let ext_upd_state = state.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
                    let mut interval =
                        tokio::time::interval(std::time::Duration::from_secs(12 * 60 * 60));
                    loop {
                        interval.tick().await;
                        let (enabled, exts) = {
                            let g = ext_upd_state.inner.read().unwrap();
                            (
                                g.browser_settings.extensions.experimental_web_extensions,
                                g.browser_settings.extensions.web_extensions.clone(),
                            )
                        };
                        if !enabled || exts.is_empty() {
                            continue;
                        }
                        let mut found = Vec::new();
                        for ext in &exts {
                            if let Some(cand) = crate::webext::check_extension_update(ext).await {
                                found.push(cand);
                            }
                        }
                        if !found.is_empty() {
                            {
                                let mut map = ext_upd_state.extension_updates.lock().unwrap();
                                for c in &found {
                                    map.insert(c.id.clone(), c.clone());
                                }
                            }
                            emit_extensions_updated(&ext_upd_app, &ext_upd_state);
                        }
                    }
                });
            }
            {
                let upd_app = app.handle().clone();
                let upd_state = state.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                    if !upd_state.updater.snapshot().repo.is_empty() {
                        let first = crate::updater::check_for_updates(
                            upd_app.clone(),
                            upd_state.clone(),
                        )
                        .await;
                        if first.status == "error" {
                            tokio::time::sleep(std::time::Duration::from_secs(30)).await;
                            if !upd_state.updater.snapshot().repo.is_empty() {
                                let _ = crate::updater::check_for_updates(
                                    upd_app.clone(),
                                    upd_state.clone(),
                                )
                                .await;
                            }
                        }
                    }
                    let mut interval =
                        tokio::time::interval(std::time::Duration::from_secs(3 * 60 * 60));
                    interval.tick().await; // skip immediate first tick
                    loop {
                        interval.tick().await;
                        let snap = upd_state.updater.snapshot();
                        if !snap.repo.is_empty()
                            && !matches!(
                                snap.status.as_str(),
                                "checking" | "downloading" | "verifying" | "ready" | "installing"
                            )
                        {
                            let _ = crate::updater::check_for_updates(
                                upd_app.clone(),
                                upd_state.clone(),
                            )
                            .await;
                        }
                    }
                });
            }
            {
                let (initial_tabs, active_id, initial_web, initial_internal) = {
                    let guard = state.inner.read().unwrap();
                    let win = guard.window("main");
                    (
                        win.map(|w| w.tabs.iter().map(|t| t.id.clone()).collect::<Vec<_>>())
                            .unwrap_or_default(),
                        win.and_then(|w| w.active_tab_id.clone()),
                        win.and_then(|w| w.active_tab())
                            .filter(|t| t.is_web())
                            .map(|t| (t.id.clone(), t.url.clone())),
                        win.and_then(|w| w.active_tab())
                            .and_then(|t| t.internal_page()),
                    )
                };
                for tid in initial_tabs {
                    if initial_web.as_ref().is_some_and(|(web_tid, _)| web_tid == &tid) {
                        continue;
                    }
                    let is_active = active_id.as_deref() == Some(tid.as_str());
                    crate::webext::notify_tab_opened_native(app.handle(), tid, None, is_active);
                }
                if let Some(page) = initial_internal {
                    let _ = ensure_internal_webview(app.handle(), &state, "main", page);
                } else if let Some((tab_id, url)) = initial_web {
                    let _ = ensure_tab_webview(app.handle(), &state, &tab_id, &url, true);
                }
            }
            apply_layout_for_window(app.handle(), &state, "main");
            {
                let cache_limit = state.inner.read().unwrap().browser_settings.cache_size_limit_mb;
                if cache_limit > 0 {
                    enforce_cache_size_limit_async(app.handle().clone(), cache_limit);
                }
            }
            if launch_opts.is_private || launch_opts.new_window {
                crate::native::activate_app_native(app.handle());
                let _ = window.set_focus();
            }
            if let Some(bar) = app.handle().get_webview(&win_wv_label("main", "browser-bar")) {
                let _ = bar.set_focus();
            }

            let hide_app = app.handle().clone();
            let hide_state = state.clone();
            {
                let (perms, https_only, strip_params, cb_on, cb_allow, filter_lists) = {
                    let g = state.inner.read().unwrap();
                    (
                        g.browser_settings.permissions.clone(),
                        g.browser_settings.https_only_mode,
                        g.browser_settings.strip_tracking_params,
                        g.browser_settings.content_blocker_enabled,
                        g.browser_settings.content_blocker_allowlist.clone(),
                        g.browser_settings.filter_lists.clone(),
                    )
                };
                crate::native::set_site_permission_defaults(
                    perms.camera == "ask",
                    perms.microphone == "ask",
                    perms.location == "ask",
                    perms.notifications == "ask",
                );
                crate::native::set_autoplay_policy_native(&perms.autoplay);
                crate::native::set_strip_tracking_params_native(strip_params);
                crate::native::set_https_only_mode_native(https_only);
                crate::native::sync_content_blocker_lists_native(
                    app.handle(),
                    cb_on,
                    cb_allow,
                    filter_lists.ads_and_trackers,
                    filter_lists.cookie_annoyances,
                    filter_lists.custom_rules,
                    state.data_dir.clone(),
                    Vec::new(),
                );
                if cb_on && crate::content_filters::needs_filter_list_refresh(filter_lists.last_updated_unix) {
                    let fl_app = app.handle().clone();
                    let fl_state = state.clone();
                    tauri::async_runtime::spawn(async move {
                        if let Ok(ts) = crate::content_filters::refresh_filter_lists_in_background(&fl_state.data_dir).await {
                            let updated = {
                                let mut g = fl_state.inner.write().unwrap();
                                g.browser_settings.filter_lists.last_updated_unix = ts;
                                g.browser_settings.clone()
                            };
                            let _ = crate::settings::save_browser_settings(&fl_state.data_dir, &updated);
                            apply_browser_settings_live(&fl_app, &fl_state);
                        }
                    });
                }
            }
            let theme_app = app.handle().clone();
            let theme_state = state.clone();
            crate::native::register_system_theme_observer(move || {
                let is_sys = theme_state
                    .inner
                    .read()
                    .unwrap()
                    .browser_settings
                    .theme
                    == "system";
                if is_sys {
                    apply_browser_settings_live(&theme_app, &theme_state);
                }
            });
            crate::native::register_app_hide_observers(move || {
                if hide_state
                    .inner
                    .read()
                    .unwrap()
                    .browser_settings
                    .pause_media_on_blur
                {
                    pause_all_webview_media(&hide_app, &hide_state);
                }
            });

            let esc_app = app.handle().clone();
            let esc_state = state.clone();
            crate::native::register_shift_escape_monitor(move || {
                close_active_pip_keep_playing(&esc_app, &esc_state)
            });

            let prewarm_app = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                let _ = prewarm_app.run_on_main_thread(move || {
                    crate::native::prewarm_webkit_networking_native();
                });
                tokio::time::sleep(std::time::Duration::from_secs(4)).await;
                let _ = prewarm_app.run_on_main_thread(move || {
                    crate::native::release_prewarm_webkit_webview_native();
                });
            });

            // Periodic background task to sleep inactive tabs when Memory Saver is configured.
            let sleep_app = app.handle().clone();
            let sleep_state = state.clone();
            tauri::async_runtime::spawn(async move {
                let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
                interval.tick().await;
                loop {
                    interval.tick().await;
                    sleep_inactive_tabs_tick(&sleep_app, &sleep_state);
                }
            });

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::chrome_get_state,
            commands::chrome_show_browser_home,
            commands::chrome_new_tab,
            commands::chrome_new_window,
            commands::chrome_new_private_window,
            commands::chrome_move_tab,
            commands::chrome_detach_tab_to_new_window,
            commands::chrome_find_tab_drop_target,
            commands::chrome_clear_tab_drop_highlight,
            commands::chrome_merge_tab_into_window,
            commands::chrome_switch_tab,
            commands::chrome_close_tab,
            commands::chrome_close_all_tabs,
            commands::chrome_reopen_closed_tab,
            commands::chrome_select_tab_index,
            commands::chrome_toggle_tab_mute,
            commands::chrome_toggle_tab_pip,
            commands::chrome_close_pip_keep_playing,
            commands::chrome_cycle_tab,
            commands::chrome_show_tab_popover,
            commands::chrome_hide_tab_popover,
            commands::chrome_tab_popover_hover,
            commands::chrome_resize_menu_popover,
            commands::chrome_toggle_menu_popover,
            commands::chrome_hide_menu_popover,
            commands::chrome_get_web_extensions_status,
            commands::chrome_get_extension_diagnostics,
            commands::chrome_clear_extension_diagnostics,
            commands::chrome_get_menu_extensions,
            commands::chrome_open_extension_popup,
            commands::chrome_open_extension_options,
            commands::chrome_install_web_extension,
            commands::chrome_install_web_extension_url,
            commands::chrome_toggle_web_extension,
            commands::chrome_reload_web_extension,
            commands::chrome_set_extension_private_access,
            commands::chrome_pin_web_extension,
            commands::chrome_set_web_extensions_enabled,
            commands::chrome_remove_web_extension,
            commands::chrome_open_internal_page,
            commands::chrome_open_url,
            commands::chrome_navigate,
            commands::chrome_navigate_search,
            commands::chrome_omnibox_local_suggestions,
            commands::chrome_omnibox_remote_suggestions,
            commands::chrome_omnibox_cancel_remote,
            commands::chrome_show_omnibox_popover,
            commands::chrome_hide_omnibox_popover,
            commands::chrome_omnibox_blur_hide,
            commands::chrome_omnibox_hover,
            commands::chrome_omnibox_highlight,
            commands::chrome_omnibox_pick,
            commands::chrome_go_back,
            commands::chrome_go_forward,
            commands::chrome_show_nav_history_menu,
            commands::chrome_show_closed_tabs_menu,
            commands::chrome_reload,
            commands::chrome_stop_loading,
            commands::chrome_open_find_bar,
            commands::chrome_close_find_bar,
            commands::chrome_find_in_page,
            commands::chrome_find_step,
            commands::chrome_get_history,
            commands::chrome_delete_history_entry,
            commands::chrome_delete_history_entries,
            commands::chrome_delete_history_domain,
            commands::chrome_restore_history_entries,
            commands::chrome_copy_text,
            commands::chrome_clear_history,
            commands::chrome_clear_browsing_data,
            commands::chrome_get_recently_closed,
            commands::chrome_reopen_closed_window,
            commands::chrome_export_history,
            commands::chrome_get_bookmarks,
            commands::chrome_add_bookmark,
            commands::chrome_update_bookmark,
            commands::chrome_remove_bookmark,
            commands::chrome_restore_bookmarks,
            commands::chrome_toggle_active_bookmark,
            commands::chrome_reveal_data_folder,
            commands::chrome_get_downloads,
            commands::chrome_get_download_thumbnail,
            commands::chrome_open_downloads_window,
            commands::chrome_cancel_download,
            commands::chrome_retry_download,
            commands::chrome_remove_download,
            commands::chrome_delete_downloaded_file,
            commands::chrome_clear_completed_downloads,
            commands::chrome_open_downloaded_file,
            commands::chrome_reveal_downloaded_file,
            commands::chrome_reveal_downloads_folder,
            commands::chrome_hide_download_toast,
            commands::chrome_download_toast_hover,
            commands::chrome_open_settings_window,
            commands::chrome_get_settings,
            commands::chrome_update_settings,
            commands::chrome_reset_settings,
            commands::chrome_get_home_background,
            commands::chrome_pick_home_background,
            commands::chrome_clear_home_background,
            commands::chrome_fetch_shortcut_icon,
            commands::chrome_reset_browser_data,
            commands::chrome_pick_download_folder,
            commands::chrome_get_site_data_domains,
            commands::chrome_clear_site_data,
            commands::chrome_get_default_browser_status,
            commands::chrome_set_default_browser,
            commands::chrome_get_site_permissions,
            commands::chrome_remove_site_permission,
            commands::chrome_zoom_step,
            commands::chrome_reset_tab_zoom,
            commands::chrome_open_devtools,
            commands::chrome_toggle_reader_mode,
            commands::chrome_pin_tab,
            commands::chrome_duplicate_tab,
            commands::chrome_close_other_tabs,
            commands::chrome_close_tabs_to_right,
            commands::chrome_show_tab_context_menu,
            commands::chrome_import_bookmarks_html,
            commands::chrome_export_bookmarks_html,
            commands::chrome_open_tab_search,
            commands::chrome_hide_tab_search,
            commands::chrome_get_tab_search_items,
            commands::chrome_tab_search_pick,
            commands::chrome_toggle_bookmarks_bar,
            commands::chrome_sleep_tab,
            commands::chrome_reload_tab,
            commands::chrome_open_performance_window,
            commands::chrome_get_performance_snapshot,
            commands::chrome_stop_performance_monitor,
            commands::chrome_end_performance_process,
            commands::chrome_sleep_idle_tabs_now,
            commands::chrome_toggle_site_info_popover,
            commands::chrome_hide_site_info_popover,
            commands::chrome_resize_site_info_popover,
            commands::chrome_report_tab_anchors,
            commands::chrome_get_pending_permission_prompt,
            commands::chrome_resolve_permission_prompt,
            commands::chrome_resize_permission_popover,
            commands::chrome_get_site_info,
            commands::chrome_show_site_certificate,
            commands::chrome_set_site_permission,
            commands::chrome_forget_site,
            commands::chrome_delete_saved_credential,
            commands::chrome_list_all_credentials,
            commands::chrome_reveal_credential,
            commands::chrome_save_credential,
            commands::chrome_update_credential,
            commands::chrome_print_active_tab,
            commands::chrome_save_active_page,
            commands::chrome_view_active_page_source,
            commands::chrome_get_page_source,
            commands::chrome_hard_reload,
            commands::chrome_toggle_site_content_blocker,
            commands::chrome_close_tabs,
            commands::chrome_pin_tabs,
            commands::chrome_mute_tabs,
            commands::chrome_reload_tabs,
            commands::chrome_duplicate_tabs,
            commands::chrome_pause_download,
            commands::chrome_start_download_drag,
            commands::chrome_resume_download,
            commands::chrome_detect_importable_browsers,
            commands::chrome_import_browser_data,
            commands::chrome_open_dropped_text_in_new_tab,
            commands::chrome_read_local_image,
            commands::chrome_reveal_local_file,
            commands::chrome_open_local_file_externally,
            commands::chrome_open_about_window,
            commands::chrome_get_updater_state,
            commands::chrome_check_for_updates,
            commands::chrome_install_update,
            commands::chrome_apply_update,
            commands::chrome_set_update_repo,
            commands::chrome_split_tabs,
            commands::chrome_split_with_new_tab,
            commands::chrome_unsplit_tab,
            commands::chrome_swap_split_panes,
            commands::chrome_focus_pane,
            commands::chrome_show_tab_hover_card,
            commands::chrome_hide_tab_hover_card,
            commands::chrome_tab_hover_card_hover,
            commands::chrome_toggle_tab_bookmark,
            commands::chrome_create_bookmark_folder,
            commands::chrome_rename_bookmark_folder,
            commands::chrome_delete_bookmark_folder,
            commands::chrome_move_bookmark,
            commands::chrome_set_bookmark_folders,
            commands::chrome_bulk_bookmarks_action,
            commands::chrome_show_bookmark_folder_menu,
            commands::chrome_show_bookmark_picker_menu,
            commands::chrome_open_bookmark_popover,
            commands::chrome_hide_bookmark_popover,
            commands::chrome_resize_bookmark_popover,
            commands::chrome_get_safe_browsing_status,
            commands::chrome_share_active_page,
            commands::chrome_toggle_pdf_tools_popover,
            commands::chrome_hide_pdf_tools_popover,
            commands::chrome_toggle_pdf_sidebar,
            commands::chrome_close_pdf_sidebar,
            commands::chrome_pdf_get_info,
            commands::chrome_pdf_get_thumbnails,
            commands::chrome_pdf_search,
            commands::chrome_pdf_go_to_page,
            commands::chrome_pdf_rotate,
            commands::chrome_pdf_highlight_text,
            commands::chrome_pdf_remove_highlight,
            commands::chrome_pdf_add_note,
            commands::chrome_pdf_undo,
            commands::chrome_pdf_redo,
            commands::chrome_pdf_get_current_page,
            commands::chrome_pdf_save_copy,
            commands::chrome_pdf_set_zoom,
            commands::chrome_pdf_show_zoom_menu,
            commands::chrome_pdf_set_editing,
            commands::chrome_pdf_set_draw_mode,
            commands::chrome_pdf_highlight_selection,
            commands::chrome_pdf_find,
            commands::chrome_pdf_find_step,
            commands::chrome_pdf_print,
            commands::chrome_get_confirm_dialog_state,
            commands::chrome_resolve_confirm_dialog,
            commands::chrome_get_crash_recovery_state,
            commands::chrome_resolve_crash_recovery,
            commands::chrome_get_filter_lists_status,
            commands::chrome_refresh_filter_lists,
            commands::chrome_copy_credential_password,
            commands::chrome_lock_passwords,
            commands::chrome_import_credentials_csv,
            commands::chrome_export_credentials_csv,
            commands::chrome_get_autofill_profiles,
            commands::chrome_save_autofill_profile,
            commands::chrome_delete_autofill_profile,
            commands::chrome_set_extension_host_access,
            commands::chrome_check_extension_updates,
            commands::chrome_update_web_extension,
            commands::chrome_get_extension_commands,
            commands::chrome_set_extension_command_shortcut,
            tab_bridge_request,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Navigator")
        .run(|app_handle, event| {
            if let tauri::RunEvent::ExitRequested { code, api, .. } = &event {
                #[cfg(target_os = "macos")]
                if code.is_none() && take_suppress_auto_exit_on_last_window_close() {
                    // Standard macOS behavior: closing the last window keeps Navigator
                    // running in the Dock / menu bar until the user explicitly quits (⌘Q).
                    api.prevent_exit();
                    return;
                }
                if code.is_none() && !should_bypass_quit_confirm() {
                    if let Some(state_arc) = app_handle.try_state::<Arc<AppState>>() {
                        let (total_web_tabs, web_windows) = count_open_web_tabs(&state_arc);
                        if total_web_tabs > 1 {
                            if show_close_tabs_confirm_dialog(
                                app_handle,
                                &state_arc,
                                None,
                                total_web_tabs,
                                web_windows,
                                true,
                            ) {
                                api.prevent_exit();
                                return;
                            }
                            if !crate::native::confirm_close_tabs_native(
                                total_web_tabs,
                                web_windows,
                                true,
                            ) {
                                api.prevent_exit();
                                return;
                            }
                            set_bypass_quit_confirm(true);
                        }
                    }
                }
            }
            if matches!(event, tauri::RunEvent::Exit) {
                if let Some(state_arc) = app_handle.try_state::<Arc<AppState>>() {
                    state_arc.history.flush_now();
                    crate::storage::flush_pending_session();
                    crate::storage::mark_session_clean_shutdown(&state_arc.data_dir);
                    state_arc.media_remux.shutdown_all();
                }
            }
            #[cfg(target_os = "macos")]
            match event {
                tauri::RunEvent::Reopen {
                    has_visible_windows,
                    ..
                } => {
                    if !has_visible_windows {
                        let state_arc = app_handle.state::<Arc<AppState>>().inner().clone();
                        let _ = create_browser_window(
                            app_handle, &state_arc, false, None, None, None, false,
                        );
                    }
                }
                tauri::RunEvent::Opened { urls } => {
                    let state_arc = app_handle.state::<Arc<AppState>>().inner().clone();
                    let target_wid = state_arc
                        .inner
                        .read()
                        .unwrap()
                        .first_normal_window_id();
                    let wid = match target_wid {
                        Some(w) => w,
                        None => match create_browser_window(
                            app_handle, &state_arc, false, None, None, None, false,
                        ) {
                            Ok(w) => w,
                            Err(_) => return,
                        },
                    };
                    let mut opened_any = false;
                    for url in urls {
                        if matches!(url.scheme(), "http" | "https") {
                            let _ = open_url_in_new_tab_in_window(
                                app_handle,
                                &state_arc,
                                &wid,
                                url.as_str(),
                                true,
                                None,
                            );
                            opened_any = true;
                        } else if url.scheme() == "file" {
                            if let Ok(fp) = url.to_file_path() {
                                if is_supported_image_path(&fp) || is_supported_pdf_path(&fp) {
                                    let _ = open_local_file_in_browser(
                                        app_handle,
                                        &state_arc,
                                        &wid,
                                        &fp,
                                        true,
                                    );
                                    opened_any = true;
                                }
                            }
                        }
                    }
                    if opened_any {
                        if let Some(win) = app_handle.get_window(&wid) {
                            let _ = win.unminimize();
                            let _ = win.show();
                            let _ = win.set_focus();
                        }
                    }
                }
                _ => {}
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smart_popup_interception_allows_oauth_and_intercepts_regular_links() {
        let google_auth =
            Url::parse("https://accounts.google.com/o/oauth2/v2/auth?client_id=abc").unwrap();
        assert!(should_allow_popup_window(&google_auth, true));
        assert!(!should_allow_popup_window(&google_auth, false));

        let apple_auth =
            Url::parse("https://appleid.apple.com/auth/authorize?client_id=xyz").unwrap();
        assert!(should_allow_popup_window(&apple_auth, true));
        assert!(!should_allow_popup_window(&apple_auth, false));

        let blank_popup = Url::parse("about:blank").unwrap();
        assert!(should_allow_popup_window(&blank_popup, true));
        assert!(!should_allow_popup_window(&blank_popup, false));

        let generic_oauth_popup =
            Url::parse("https://sso.example.com/oauth/authorize?redirect_uri=https://app.example.com")
                .unwrap();
        assert!(should_allow_popup_window(&generic_oauth_popup, true));

        let regular_post = Url::parse("https://example.com/posts/123").unwrap();
        assert!(!should_allow_popup_window(&regular_post, false));

        let article = Url::parse("https://www.theverge.com/2026/tech-news").unwrap();
        assert!(!should_allow_popup_window(&article, false));
        assert!(!should_allow_popup_window(&article, true));
    }

    #[test]
    fn url_vs_search_engine_routing() {
        assert_eq!(
            normalize_user_navigation_input("example.com/docs", "duckduckgo")
                .unwrap()
                .as_str(),
            "https://example.com/docs"
        );
        assert_eq!(
            normalize_user_navigation_input("https://docs.rs/tauri", "duckduckgo")
                .unwrap()
                .as_str(),
            "https://docs.rs/tauri"
        );
        assert_eq!(
            normalize_user_navigation_input("localhost:3000", "duckduckgo")
                .unwrap()
                .as_str(),
            "http://localhost:3000/"
        );
        assert_eq!(
            normalize_user_navigation_input("127.0.0.1:8080/test", "duckduckgo")
                .unwrap()
                .as_str(),
            "http://127.0.0.1:8080/test"
        );
        assert_eq!(
            normalize_user_navigation_input("rust async traits", "duckduckgo")
                .unwrap()
                .as_str(),
            "https://duckduckgo.com/?q=rust+async+traits"
        );
        assert_eq!(
            normalize_user_navigation_input("weather", "duckduckgo")
                .unwrap()
                .as_str(),
            "https://duckduckgo.com/?q=weather"
        );
        assert_eq!(
            normalize_user_navigation_input("hello world", "google")
                .unwrap()
                .as_str(),
            "https://www.google.com/search?q=hello+world"
        );
    }

    #[test]
    fn parses_private_window_cli_launch_options() {
        assert_eq!(
            parse_launch_options(["navigator"]),
            LaunchOptions {
                is_private: false,
                new_window: false,
                initial_url: None,
                window_x: None,
                window_y: None,
            }
        );
        assert_eq!(
            parse_launch_options(["navigator", "--private"]),
            LaunchOptions {
                is_private: true,
                new_window: false,
                initial_url: None,
                window_x: None,
                window_y: None,
            }
        );
        assert_eq!(
            parse_launch_options(["navigator", "--private", "--url", "https://example.com/path"]),
            LaunchOptions {
                is_private: true,
                new_window: false,
                initial_url: Some("https://example.com/path".to_string()),
                window_x: None,
                window_y: None,
            }
        );
        assert_eq!(
            parse_launch_options(["navigator", "--incognito", "--url=https://rust-lang.org"]),
            LaunchOptions {
                is_private: true,
                new_window: false,
                initial_url: Some("https://rust-lang.org".to_string()),
                window_x: None,
                window_y: None,
            }
        );
        assert_eq!(
            parse_launch_options([
                "navigator",
                "--new-window",
                "--url",
                "navigator://bookmarks",
                "--x",
                "240",
                "--y=120",
            ]),
            LaunchOptions {
                is_private: false,
                new_window: true,
                initial_url: Some("navigator://bookmarks".to_string()),
                window_x: Some(240.0),
                window_y: Some(120.0),
            }
        );
        // Non-http(s) / non-internal URLs are rejected
        assert_eq!(
            parse_launch_options(["navigator", "--private", "--url", "file:///etc/passwd"]),
            LaunchOptions {
                is_private: true,
                new_window: false,
                initial_url: None,
                window_x: None,
                window_y: None,
            }
        );
    }
}
