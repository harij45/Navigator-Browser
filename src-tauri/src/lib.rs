pub mod native;
pub mod bridge;
pub mod downloader;
pub mod downloads;
pub mod importer;
pub mod media_remux;
pub mod performance;
pub mod safebrowsing;
pub mod scripts;
pub mod settings;
pub mod shortcut_icons;
pub mod state;
pub mod storage;
pub mod suggestions;
pub mod updater;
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
    Menu, MenuItem, MenuItemKind, PredefinedMenuItem, Submenu, WINDOW_SUBMENU_ID,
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

pub(crate) fn webview_frames_map() -> &'static std::sync::Mutex<HashMap<String, (bool, i32, i32, i32, i32)>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<HashMap<String, (bool, i32, i32, i32, i32)>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

pub(crate) fn element_fullscreen_tabs() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static SET: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    SET.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
}

pub(crate) fn playing_video_tabs() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static SET: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    SET.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
}

pub(crate) fn active_pip_tabs() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static SET: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    SET.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
}

pub(crate) fn close_active_pip_keep_playing(app: &AppHandle, state: &AppState) -> bool {
    let mut targets: Vec<String> = {
        let pip_set = active_pip_tabs().lock().unwrap();
        pip_set.iter().cloned().collect()
    };

    let all_created: Vec<String> = {
        let guard = state.inner.read().unwrap();
        guard
            .windows
            .values()
            .flat_map(|w| w.created_tab_webviews.iter().cloned())
            .collect()
    };
    for tid in all_created {
        if targets.contains(&tid) {
            continue;
        }
        if let Some(sv) = app.get_webview(&tid) {
            if crate::native::is_webview_in_pip_native_sync(&sv) {
                targets.push(tid);
            }
        }
    }

    if targets.is_empty() {
        return false;
    }

    for tid in &targets {
        active_pip_tabs().lock().unwrap().remove(tid);
        if let Some(sv) = app.get_webview(tid) {
            crate::native::keep_webview_awake_for_media_native(&sv);
            crate::native::exit_pip_for_tab_native(&sv, true);
        }
    }
    true
}

pub(crate) fn is_tab_in_element_fullscreen(label: &str) -> bool {
    element_fullscreen_tabs().lock().unwrap().contains(label)
}

pub(crate) fn is_tab_in_pip(label: &str) -> bool {
    active_pip_tabs().lock().unwrap().contains(label)
}

pub(crate) fn is_tab_playing_video(label: &str) -> bool {
    playing_video_tabs().lock().unwrap().contains(label)
}

pub(crate) fn should_keep_background_tab_unhidden(state: &AppState, tab_id: &str) -> bool {
    if is_tab_in_pip(tab_id) || is_tab_playing_video(tab_id) {
        return true;
    }
    let guard = state.inner.read().unwrap();
    guard
        .tab_by_id(tab_id)
        .map(|t| t.audible)
        .unwrap_or(false)
}

pub(crate) fn mark_tab_pip_intent(app: &AppHandle, tab_id: &str) {
    active_pip_tabs().lock().unwrap().insert(tab_id.to_string());
    if let Some(wv) = app.get_webview(tab_id) {
        crate::native::keep_webview_awake_for_media_native(&wv);
    }
}

pub(crate) fn update_tab_media_flags(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    tab_id: &str,
    audible: bool,
    playing_video: bool,
    pip_active: bool,
) -> bool {
    {
        let mut pv = playing_video_tabs().lock().unwrap();
        if playing_video {
            pv.insert(tab_id.to_string());
        } else {
            pv.remove(tab_id);
        }
    }
    {
        let mut pip = active_pip_tabs().lock().unwrap();
        if pip_active {
            pip.insert(tab_id.to_string());
        } else {
            pip.remove(tab_id);
        }
    }

    let mut changed = false;
    let mut is_muted = false;
    let mut is_currently_visible = false;
    {
        let mut guard = state.inner.write().unwrap();
        if let Some(win) = guard.window(win_id) {
            // Check ALL visible panes (including non-focused Split View panes) so a
            // visible split pane is NEVER hidden when its media heartbeat fires.
            is_currently_visible = win.visible_tab_ids().iter().any(|id| id == tab_id);
        }
        if let Some(entry) = guard.tab_by_id_mut(tab_id) {
            is_muted = entry.muted;
            if entry.audible != audible {
                entry.audible = audible;
                changed = true;
            }
        }
    }

    if let Some(wv) = app.get_webview(tab_id) {
        if pip_active || playing_video || audible {
            crate::native::keep_webview_awake_for_media_native(&wv);
        } else if !is_currently_visible {
            // Once a truly background tab stops playing media and exits PiP, it can safely hide.
            parked_back_webviews().lock().unwrap().remove(wv.label());
            hide_webview_cached(&wv);
        }
    }

    if changed {
        emit_chrome_state_for_window(app, state, win_id);
        crate::webext::notify_tab_properties_changed_native(
            app,
            tab_id.to_string(),
            crate::webext::tab_props::PLAYING_AUDIO,
        );
    }
    is_muted
}

pub(crate) fn is_window_fullscreen(window: &tauri::Window) -> bool {
    #[cfg(target_os = "macos")]
    {
        if let Ok(ns_win) = window.ns_window() {
            if crate::native::is_ns_window_fullscreen(ns_win) {
                return true;
            }
        }
    }
    window.is_fullscreen().unwrap_or(false)
}

pub(crate) fn is_window_fullscreen_transitioning(window: &tauri::Window) -> bool {
    #[cfg(target_os = "macos")]
    {
        if let Ok(ns_win) = window.ns_window() {
            return crate::native::is_ns_window_fullscreen_transitioning(ns_win);
        }
    }
    let _ = window;
    false
}

pub(crate) const SPLIT_GAP: f64 = 8.0;

pub(crate) fn home_slot_base_label(slot: usize) -> &'static str {
    match slot {
        0 => "browser-home",
        1 => "browser-home-2",
        _ => "browser-home-3",
    }
}

pub(crate) fn ensure_home_webview_slot(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    slot: usize,
) -> Option<tauri::Webview> {
    let base = home_slot_base_label(slot);
    let label = win_wv_label(win_id, base);
    if let Some(existing) = app.get_webview(&label) {
        return Some(existing);
    }
    let window = app.get_window(win_id)?;
    let (is_private, is_light) = {
        let guard = state.inner.read().unwrap();
        (
            guard.window(win_id).map(|w| w.is_private).unwrap_or(false),
            resolve_effective_is_light(&guard.browser_settings.theme),
        )
    };
    let (_, base_bg, _) = theme_colors(is_private, is_light);
    let chrome_init = build_chrome_init_script(win_id, is_private, is_light);
    let top_h = top_chrome_height(state);
    let wv = window
        .add_child(
            WebviewBuilder::new(&label, WebviewUrl::App("browser-home.html".into()))
                .accept_first_mouse(true)
                .disable_drag_drop_handler()
                .background_color(base_bg)
                .initialization_script(&chrome_init),
            LogicalPosition::new(FRAME_INSET, top_h),
            LogicalSize::new(400.0, 400.0),
        )
        .ok()?;
    crate::native::configure_child_webview_autoresizing(
        &wv,
        crate::native::ChildWebviewResizeMode::Manual,
    );
    crate::native::install_webview_drag_drop_hook(&wv);
    crate::native::style_webview_card(&wv, CARD_RADIUS, 0.10);
    Some(wv)
}

fn visible_pane_webview_map() -> &'static std::sync::Mutex<HashMap<String, Vec<(String, String)>>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<HashMap<String, Vec<(String, String)>>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

pub(crate) fn tab_id_for_pane_webview_label(win_id: &str, wv_label: &str) -> Option<String> {
    visible_pane_webview_map()
        .lock()
        .unwrap()
        .get(win_id)
        .and_then(|list| {
            list.iter()
                .find(|(_, lbl)| lbl == wv_label)
                .map(|(tid, _)| tid.clone())
        })
}

fn webview_resize_mode_cache() -> &'static std::sync::Mutex<HashMap<String, crate::native::ChildWebviewResizeMode>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<HashMap<String, crate::native::ChildWebviewResizeMode>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

fn set_webview_resize_mode_cached(
    wv: &tauri::Webview,
    mode: crate::native::ChildWebviewResizeMode,
) {
    let lbl = wv.label().to_string();
    let changed = {
        let mut map = webview_resize_mode_cache().lock().unwrap();
        if map.get(&lbl) == Some(&mode) {
            false
        } else {
            map.insert(lbl, mode);
            true
        }
    };
    if changed {
        crate::native::configure_child_webview_autoresizing(wv, mode);
    }
}

pub(crate) fn clear_webview_frame_cache(label: &str) {
    webview_frames_map().lock().unwrap().remove(label);
    webview_resize_mode_cache().lock().unwrap().remove(label);
    parked_back_webviews().lock().unwrap().remove(label);
    element_fullscreen_tabs().lock().unwrap().remove(label);
    playing_video_tabs().lock().unwrap().remove(label);
    active_pip_tabs().lock().unwrap().remove(label);
    crate::native::clear_tab_pdf_mime_native(label);
    commands::clear_pdf_working_copy_for_tab(label);
}

pub(crate) fn clear_window_frame_cache(state: &AppState, win_id: &str) {
    let labels: Vec<String> = {
        let mut out = vec![
            win_wv_label(win_id, "browser-bar"),
            win_wv_label(win_id, "browser-home"),
            win_wv_label(win_id, "browser-home-2"),
            win_wv_label(win_id, "browser-home-3"),
            win_wv_label(win_id, "pdf-viewer-bar"),
            win_wv_label(win_id, "pdf-viewer-sidebar"),
        ];
        for p in InternalPage::ALL {
            out.push(win_wv_label(win_id, p.webview_label()));
        }
        let guard = state.inner.read().unwrap();
        if let Some(win) = guard.window(win_id) {
            out.extend(win.created_tab_webviews.iter().cloned());
        }
        out
    };
    let mut map = webview_frames_map().lock().unwrap();
    for lbl in labels {
        map.remove(&lbl);
    }
}

static PARKED_BACK_WEBVIEWS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
    std::sync::OnceLock::new();

fn parked_back_webviews() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    PARKED_BACK_WEBVIEWS.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
}

fn set_webview_frame_inner(
    webview: &tauri::Webview,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) {
    let key = (
        true,
        x.round() as i32,
        y.round() as i32,
        width.round() as i32,
        height.round() as i32,
    );
    let was_parked_back = parked_back_webviews()
        .lock()
        .unwrap()
        .remove(webview.label());
    let prev = {
        let mut map = webview_frames_map().lock().unwrap();
        let old = map.get(webview.label()).copied();
        if old == Some(key) && !was_parked_back {
            return;
        }
        map.insert(webview.label().to_string(), key);
        old
    };
    let bounds = Rect {
        position: LogicalPosition::new(x, y).into(),
        size: LogicalSize::new(width, height).into(),
    };
    let _ = webview.set_bounds(bounds);
    if was_parked_back {
        crate::native::bring_webview_to_front(webview);
        let _ = webview.show();
    } else if !matches!(prev, Some((true, _, _, _, _))) {
        let _ = webview.show();
    }
}

pub(crate) fn set_webview_frame(webview: &tauri::Webview, x: f64, y: f64, width: f64, height: f64) {
    // WKWebView manages its own fullscreen presentation on macOS.
    // On other platforms, a tab in element fullscreen hosts the fullscreen video,
    // so give it the whole content area edge-to-edge instead of the inset rounded
    // card. `y` already accounts for the browser chrome height.
    #[cfg(not(target_os = "macos"))]
    if is_tab_in_element_fullscreen(webview.label()) {
        let window = webview.window();
        if let Ok(phys) = window.inner_size() {
            let scale = window.scale_factor().unwrap_or(1.0);
            let logical: LogicalSize<f64> = phys.to_logical(scale);
            let top = y.max(0.0);
            set_webview_frame_inner(
                webview,
                0.0,
                top,
                logical.width,
                (logical.height - top).max(120.0),
            );
        }
        return;
    }
    set_webview_frame_inner(webview, x, y, width, height);
}

pub(crate) fn handle_tab_element_fullscreen_change(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
    active: bool,
) {
    // Called from the async tab bridge (a tokio worker). All AppKit/webview work
    // must happen on the main thread or it throws an ObjC exception across Rust
    // and aborts the process.
    let app_c = app.clone();
    let state_c = state.clone();
    let tab = tab_id.to_string();
    let _ = app.run_on_main_thread(move || {
        handle_tab_element_fullscreen_change_on_main(&app_c, &state_c, &tab, active);
    });
}

fn handle_tab_element_fullscreen_change_on_main(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
    active: bool,
) {
    {
        let mut set = element_fullscreen_tabs().lock().unwrap();
        if active {
            set.insert(tab_id.to_string());
        } else {
            set.remove(tab_id);
        }
    }
    // WebKit owns the fullscreen window on macOS. Remove the card layer's
    // rounded border during presentation without moving the source webview.
    #[cfg(target_os = "macos")]
    {
        if let Some(wv) = app.get_webview(tab_id) {
            if active {
                crate::native::style_webview_card(&wv, 0.0, 0.0);
            } else {
                let win_id = state.inner.read().unwrap().window_id_for_tab(tab_id);
                let win_fs = win_id.as_deref().and_then(|id| app.get_window(id))
                    .map(|w| is_window_fullscreen(&w)).unwrap_or(false);
                let focused = win_id.as_deref().and_then(|id| {
                    state.inner.read().unwrap().window(id).map(|w| w.window_focused)
                }).unwrap_or(true);
                let (radius, alpha) = if win_fs { (0.0, 0.0) }
                    else { (CARD_RADIUS, if focused { 0.10 } else { 0.05 }) };
                crate::native::style_webview_card(&wv, radius, alpha);
            }
        }
        let win_id = state.inner.read().unwrap().window_id_for_tab(tab_id);
        if let Some(id) = win_id {
            apply_layout_for_window(app, state, &id);
        }
        return;
    }
    #[cfg(not(target_os = "macos"))]
    {
    let Some(wv) = app.get_webview(tab_id) else {
        return;
    };
    let win_id = state
        .inner
        .read()
        .unwrap()
        .window_id_for_tab(tab_id)
        .unwrap_or_else(|| state.focused_window_id());
    if active {
        crate::native::style_webview_card(&wv, 0.0, 0.0);
        // Floating chrome would otherwise hover above the fullscreen video.
        hide_menu_popover_now(app, &win_id);
        hide_tab_popover_now(app, &win_id);
        hide_omnibox_popover_now(app, &win_id);
        hide_find_bar_now(app, state, &win_id);
        hide_download_toast_now(app, &win_id);
        // Invalidate only the cached frame (not the fullscreen marker) so the
        // next layout gives this tab the full content area.
        webview_frames_map().lock().unwrap().remove(tab_id);
        apply_layout_for_window(app, state, &win_id);
    } else {
        let (focused, win_fs) = {
            let foc = state
                .inner
                .read()
                .unwrap()
                .window(&win_id)
                .map(|w| w.window_focused)
                .unwrap_or(true);
            let fs = app
                .get_window(&win_id)
                .map(|w| is_window_fullscreen(&w))
                .unwrap_or(false);
            (foc, fs)
        };
        if win_fs {
            crate::native::style_webview_card(&wv, 0.0, 0.0);
        } else {
            let alpha = if focused { 0.10 } else { 0.05 };
            crate::native::animate_webview_card_appearance(&wv, CARD_RADIUS, alpha, 0.24);
        }
        clear_webview_frame_cache(tab_id);
        apply_layout_for_window(app, state, &win_id);
    }
    }
}

pub(crate) fn hide_webview_cached(webview: &tauri::Webview) {
    {
        let mut map = webview_frames_map().lock().unwrap();
        if matches!(map.get(webview.label()), Some((false, _, _, _, _))) {
            return;
        }
        map.insert(webview.label().to_string(), (false, 0, 0, 0, 0));
    }
    let _ = webview.hide();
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

pub(crate) async fn sync_web_extensions_async(
    app: AppHandle,
    state: Arc<AppState>,
) -> crate::native::WebExtensionRuntimeStatus {
    let (enabled, records) = {
        let guard = state.inner.read().unwrap();
        (
            guard.browser_settings.extensions.experimental_web_extensions,
            guard.browser_settings.extensions.web_extensions.clone(),
        )
    };
    let rx = crate::webext::sync_web_extensions_native(
        &app,
        state.data_dir.clone(),
        enabled,
        records,
    );
    let status = tokio::time::timeout(std::time::Duration::from_secs(20), rx)
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or_else(crate::webext::get_web_extension_runtime_status_native);
    emit_extensions_updated(&app, &state);
    status
}

pub(crate) fn build_extensions_page_payload(state: &AppState) -> Value {
    let (enabled, records) = {
        let guard = state.inner.read().unwrap();
        (
            guard.browser_settings.extensions.experimental_web_extensions,
            guard.browser_settings.extensions.web_extensions.clone(),
        )
    };
    let runtime = crate::webext::get_web_extension_runtime_status_native();
    let menu_items = crate::webext::cached_menu_extensions();
    let diagnostics = crate::webext::get_extension_diagnostics_native(None);
    json!({
        "enabled": enabled,
        "extensions": records,
        "runtime": runtime,
        "menuItems": menu_items,
        "diagnostics": diagnostics,
    })
}

pub(crate) fn refresh_native_extensions_menu(app: &AppHandle, state: &AppState) {
    let (master_enabled, records) = {
        let guard = state.inner.read().unwrap();
        (
            guard.browser_settings.extensions.experimental_web_extensions,
            guard.browser_settings.extensions.web_extensions.clone(),
        )
    };
    let runtime = crate::webext::get_web_extension_runtime_status_native();
    let loaded_set: std::collections::HashSet<String> = runtime.loaded_ids.into_iter().collect();
    let app_c = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(menu) = app_c.menu() else {
            return;
        };
        let Some(MenuItemKind::Submenu(sub)) = menu.get(EXTENSIONS_SUBMENU_ID) else {
            return;
        };
        if let Ok(items) = sub.items() {
            for idx in (0..items.len()).rev() {
                let _ = sub.remove_at(idx);
            }
        }
        // 1. Installed extensions first
        if records.is_empty() {
            if let Ok(empty_item) = MenuItem::with_id(
                &app_c,
                "ext_menu_empty",
                "No Extensions Installed",
                false,
                None::<&str>,
            ) {
                let _ = sub.append(&empty_item);
            }
        } else {
            for rec in records {
                let is_active = master_enabled && rec.enabled && loaded_set.contains(&rec.id);
                let label = if is_active {
                    rec.name.clone()
                } else if !rec.enabled || !master_enabled {
                    format!("{} (Disabled)", rec.name)
                } else {
                    format!("{} (Inactive)", rec.name)
                };
                if let Ok(item) = MenuItem::with_id(
                    &app_c,
                    format!("ext_menu_item:{}", rec.id),
                    label,
                    is_active,
                    None::<&str>,
                ) {
                    let _ = sub.append(&item);
                }
            }
        }
        // 2. Separator + Manage Extensions
        if let Ok(sep) = PredefinedMenuItem::separator(&app_c) {
            let _ = sub.append(&sep);
        }
        if let Ok(manage_item) = MenuItem::with_id(
            &app_c,
            "menu_manage_extensions",
            "Manage Extensions…",
            true,
            Some("CmdOrCtrl+Alt+E"),
        ) {
            let _ = sub.append(&manage_item);
        }
    });
}

pub(crate) fn emit_extensions_updated(app: &AppHandle, state: &AppState) {
    let payload = build_extensions_page_payload(state);
    emit_to_all_windows_chrome(app, state, "browser-extensions", "extensions-updated", payload.clone());
    emit_to_all_windows_chrome(app, state, "browser-settings", "extensions-updated", payload);
    refresh_native_extensions_menu(app, state);
}


pub(crate) fn resolve_effective_is_light(theme: &str) -> bool {
    match theme {
        "light" => true,
        "system" => !crate::native::detect_system_dark_mode_native(),
        _ => false,
    }
}

pub(crate) fn theme_colors(
    is_private: bool,
    is_light: bool,
) -> (tauri::window::Color, tauri::window::Color, tauri::window::Color) {
    if is_private {
        (
            tauri::window::Color(22, 19, 33, 255),
            tauri::window::Color(16, 13, 24, 255),
            tauri::window::Color(22, 19, 33, 255),
        )
    } else if is_light {
        (
            tauri::window::Color(251, 235, 232, 255),
            tauri::window::Color(255, 253, 252, 255),
            tauri::window::Color(255, 249, 248, 255),
        )
    } else {
        (
            tauri::window::Color(16, 17, 23, 255),
            tauri::window::Color(9, 10, 15, 255),
            tauri::window::Color(18, 21, 31, 255),
        )
    }
}

pub(crate) fn build_chrome_init_script(win_id: &str, is_private: bool, is_light: bool) -> String {
    let wid_json = serde_json::to_string(win_id).unwrap_or_else(|_| "\"main\"".to_string());
    let effective_light = is_light && !is_private;
    let theme_str = if effective_light { "light" } else { "dark" };
    let apply_dom = if effective_light {
        "if (document.documentElement) { document.documentElement.dataset.theme = \"light\"; }"
    } else {
        "if (document.documentElement) { delete document.documentElement.dataset.theme; }"
    };
    format!(
        "window.__WB_PRIVATE__ = {}; window.__WB_WINDOW_ID__ = {}; window.__WB_THEME__ = \"{}\"; {}",
        if is_private { "true" } else { "false" },
        wid_json,
        theme_str,
        apply_dom
    )
}

pub(crate) fn ensure_downloads_window(
    app: &AppHandle,
    visible: bool,
) -> Result<tauri::WebviewWindow, String> {
    if let Some(win) = app.get_webview_window("downloads") {
        return Ok(win);
    }

    let is_light = app
        .try_state::<Arc<AppState>>()
        .map(|s| resolve_effective_is_light(&s.inner.read().unwrap().browser_settings.theme))
        .unwrap_or(false);
    let (dl_bg, _, _) = theme_colors(false, is_light);
    let win_theme = if is_light { tauri::Theme::Light } else { tauri::Theme::Dark };
    let theme_init = build_chrome_init_script("downloads", false, is_light);

    let mut builder =
        WebviewWindowBuilder::new(app, "downloads", WebviewUrl::App("downloads.html".into()))
            .title("Downloads")
            .inner_size(840.0, 560.0)
            .min_inner_size(640.0, 380.0)
            .theme(Some(win_theme))
            .background_color(dl_bg)
            .initialization_script(&theme_init)
            .resizable(true)
            .visible(visible);

    #[cfg(target_os = "macos")]
    {
        builder = builder
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .hidden_title(true);
    }

    let win = builder.build().map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    if let Ok(ns_win) = win.ns_window() {
        crate::native::configure_macos_traffic_lights(ns_win, TRAFFIC_LIGHT_X, TOP_BAR_H);
    }
    let win_c = win.clone();
    win.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            let _ = win_c.hide();
        }
    });
    Ok(win)
}

pub fn open_or_focus_downloads_window(
    app: &AppHandle,
    state: &Arc<AppState>,
) -> Result<(), String> {
    let win = ensure_downloads_window(app, true)?;
    let _ = win.unminimize();
    let _ = win.show();
    let _ = win.set_focus();
    emit_downloads_state(app, state);
    Ok(())
}

pub(crate) fn ensure_performance_window(
    app: &AppHandle,
    visible: bool,
) -> Result<tauri::WebviewWindow, String> {
    if let Some(win) = app.get_webview_window("performance") {
        return Ok(win);
    }

    let is_light = app
        .try_state::<Arc<AppState>>()
        .map(|s| resolve_effective_is_light(&s.inner.read().unwrap().browser_settings.theme))
        .unwrap_or(false);
    let (_, perf_bg, _) = theme_colors(false, is_light);
    let win_theme = if is_light { tauri::Theme::Light } else { tauri::Theme::Dark };
    let theme_init = build_chrome_init_script("performance", false, is_light);

    let mut builder = WebviewWindowBuilder::new(
        app,
        "performance",
        WebviewUrl::App("performance.html".into()),
    )
    .title("Performance Monitor")
    .inner_size(1040.0, 680.0)
    .min_inner_size(820.0, 520.0)
    .theme(Some(win_theme))
    .background_color(perf_bg)
    .initialization_script(&theme_init)
    .resizable(true)
    .visible(visible);

    #[cfg(target_os = "macos")]
    {
        builder = builder
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .hidden_title(true);
    }

    let win = builder.build().map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    if let Ok(ns_win) = win.ns_window() {
        crate::native::configure_macos_traffic_lights(ns_win, TRAFFIC_LIGHT_X, TOP_BAR_H);
    }
    let win_c = win.clone();
    let app_c = app.clone();
    win.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            crate::native::stop_process_network_monitor_native();
            let _ = app_c.emit_to("performance", "performance-window-hidden", ());
            let _ = win_c.hide();
        }
    });
    Ok(win)
}

pub fn open_or_focus_performance_window(app: &AppHandle) -> Result<(), String> {
    let win = ensure_performance_window(app, true)?;
    let _ = win.unminimize();
    let _ = win.show();
    let _ = win.set_focus();
    let _ = app.emit_to("performance", "performance-window-shown", ());
    Ok(())
}

pub(crate) fn ensure_about_window(
    app: &AppHandle,
    visible: bool,
) -> Result<tauri::WebviewWindow, String> {
    if let Some(win) = app.get_webview_window("about") {
        return Ok(win);
    }

    // Match the DMG installer studio background top color (#f6f8fc) so the compact
    // Firefox-style About dialog opens seamlessly with zero flash.
    let dmg_bg = tauri::window::Color(246, 248, 252, 255);
    let mut builder =
        WebviewWindowBuilder::new(app, "about", WebviewUrl::App("about.html".into()))
            .title("About Navigator")
            .inner_size(500.0, 266.0)
            .center()
            .theme(Some(tauri::Theme::Light))
            .background_color(dmg_bg)
            .resizable(false)
            .maximizable(false)
            .minimizable(false)
            .visible(visible);

    #[cfg(target_os = "macos")]
    {
        builder = builder
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .hidden_title(true);
    }

    let win = builder.build().map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    if let Ok(ns_win) = win.ns_window() {
        crate::native::configure_macos_traffic_lights(ns_win, 14.0, 30.0);
    }
    let win_c = win.clone();
    win.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            api.prevent_close();
            let _ = win_c.hide();
        }
    });
    Ok(win)
}

pub fn open_or_focus_about_window(
    app: &AppHandle,
    state: &Arc<AppState>,
    force_check: bool,
) -> Result<(), String> {
    let win = ensure_about_window(app, true)?;
    let _ = win.unminimize();
    let _ = win.show();
    let _ = win.set_focus();
    let snap = state.updater.snapshot();
    let _ = app.emit_to("about", "updater-state-changed", snap);
    if force_check || state.updater.should_auto_check_on_open() {
        let app_u = app.clone();
        let state_u = state.clone();
        tauri::async_runtime::spawn(async move {
            let _ = crate::updater::check_for_updates(app_u, state_u).await;
        });
    }
    Ok(())
}

pub(crate) fn ensure_internal_webview(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    page: InternalPage,
) -> Result<tauri::Webview, String> {
    let label = win_wv_label(win_id, page.webview_label());
    if let Some(wv) = app.get_webview(&label) {
        return Ok(wv);
    }
    let window = app
        .get_window(win_id)
        .ok_or_else(|| format!("Window '{win_id}' not found."))?;
    let focused = state
        .inner
        .read()
        .unwrap()
        .window(win_id)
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
    let (is_private, is_light) = {
        let guard = state.inner.read().unwrap();
        (
            guard.window(win_id).map(|w| w.is_private).unwrap_or(false),
            resolve_effective_is_light(&guard.browser_settings.theme),
        )
    };
    let (_, base_bg, _) = theme_colors(is_private, is_light);
    let chrome_init = build_chrome_init_script(win_id, is_private, is_light);
    let builder = WebviewBuilder::new(&label, WebviewUrl::App(page.html_path().into()))
        .accept_first_mouse(true)
        .disable_drag_drop_handler()
        .background_color(base_bg)
        .initialization_script(&chrome_init);
    let wv = window
        .add_child(
            builder,
            LogicalPosition::new(inset, top_h),
            LogicalSize::new(600.0, 500.0),
        )
        .map_err(|e| e.to_string())?;
    crate::native::configure_child_webview_autoresizing(
        &wv,
        crate::native::ChildWebviewResizeMode::ContentFill,
    );
    crate::native::install_webview_drag_drop_hook(&wv);
    crate::native::style_webview_card(&wv, radius, border_alpha);
    Ok(wv)
}

pub fn open_or_focus_internal_page(
    app: &AppHandle,
    state: &Arc<AppState>,
    page: InternalPage,
) -> Result<ChromeStateSnapshot, String> {
    let wid = state.focused_window_id();
    open_or_focus_internal_page_in_window(app, state, &wid, page)
}

pub fn open_or_focus_internal_page_in_window(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    page: InternalPage,
) -> Result<ChromeStateSnapshot, String> {
    // Like Chrome's Incognito, history is unavailable in private windows.
    if page == InternalPage::History && state.is_window_private(win_id) {
        return Err("History is not available in private windows.".to_string());
    }
    if page == InternalPage::About {
        hide_menu_popover_now(app, win_id);
        hide_tab_popover_now(app, win_id);
        hide_omnibox_popover_now(app, win_id);
        open_or_focus_about_window(app, state, false)?;
        return Ok(state.snapshot_for_window(win_id));
    }
    hide_menu_popover_now(app, win_id);
    hide_tab_popover_now(app, win_id);
    hide_omnibox_popover_now(app, win_id);
    hide_find_bar_now(app, state, win_id);
    let _ = ensure_internal_webview(app, state, win_id, page)?;

    let (direction, old_wv_to_close) = {
        let mut guard = state.inner.write().unwrap();
        let (existing_idx, prev_idx, active_is_home) = {
            let Some(win) = guard.window(win_id) else {
                return Err("Window not found.".to_string());
            };
            (
                win.tabs.iter().position(|t| t.internal_page() == Some(page)),
                win.active_tab_id
                    .as_deref()
                    .and_then(|aid| win.tabs.iter().position(|t| t.id == aid)),
                win.active_tab().map(|t| t.is_home()).unwrap_or(false),
            )
        };
        if let Some(existing_idx) = existing_idx {
            let win = guard.window_mut(win_id).unwrap();
            let target_id = win.tabs[existing_idx].id.clone();
            win.active_tab_id = Some(target_id);
            let dir = match prev_idx {
                Some(p) if existing_idx > p => 1,
                Some(p) if existing_idx < p => -1,
                _ => 0,
            };
            (dir, None)
        } else if active_is_home {
            let active_id = guard
                .ensure_at_least_one_tab_in(win_id)
                .ok_or_else(|| "Window not found.".to_string())?;
            let win = guard.window_mut(win_id).unwrap();
            let had_wv = win.created_tab_webviews.remove(&active_id);
            if let Some(tab) = win.tab_by_id_mut(&active_id) {
                *tab = BrowserTab::for_internal(active_id.clone(), page);
            }
            (0, if had_wv { Some(active_id) } else { None })
        } else {
            let new_id = guard.allocate_tab_id();
            let win = guard.window_mut(win_id).unwrap();
            win.tabs.push(BrowserTab::for_internal(new_id.clone(), page));
            win.active_tab_id = Some(new_id);
            (1, None)
        }
    };

    if let Some(old_id) = old_wv_to_close {
        clear_webview_frame_cache(&old_id);
        if let Some(wv) = app.get_webview(&old_id) {
            pause_webview_media(&wv);
            crate::native::cleanup_webview_native(&wv);
            let _ = wv.close();
        }
    }

    let target_wv = win_wv_label(win_id, page.webview_label());
    match page {
        InternalPage::Settings => {
            let payload = build_settings_payload(state);
            let _ = app.emit_to(&target_wv, "settings-updated", payload);
        }
        InternalPage::History => {
            let _ = app.emit_to(&target_wv, "history-updated", ());
        }
        InternalPage::Bookmarks => {
            let _ = app.emit_to(&target_wv, "bookmarks-updated", ());
        }
        InternalPage::Passwords => {
            let _ = app.emit_to(&target_wv, "passwords-updated", ());
        }
        InternalPage::Extensions => {
            let payload = build_extensions_page_payload(state);
            let _ = app.emit_to(&target_wv, "extensions-updated", payload);
        }
        InternalPage::About => {
            let snap = state.updater.snapshot();
            let _ = app.emit_to(&target_wv, "updater-state-changed", snap);
        }
    }

    state.persist_session_for_window(win_id);
    let snap = state.snapshot_for_window(win_id);
    emit_chrome_state_snapshot_for_window(app, state, win_id, &snap);
    apply_layout_for_window(app, state, win_id);
    if direction != 0 {
        animate_tab_webview_switch_in_window(app, state, win_id, direction);
    }
    if let Some(win) = app.get_window(win_id) {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
    Ok(snap)
}

pub fn open_or_focus_settings_window(
    app: &AppHandle,
    state: &Arc<AppState>,
) -> Result<(), String> {
    let _ = open_or_focus_internal_page(app, state, InternalPage::Settings)?;
    Ok(())
}

pub(crate) fn build_settings_payload(state: &AppState) -> Value {
    let settings = state.inner.read().unwrap().browser_settings.clone();
    let eff_dir = effective_download_dir(&settings.downloads.download_dir)
        .to_string_lossy()
        .to_string();
    json!({
        "settings": settings,
        "effectiveDownloadDir": eff_dir,
        "dataDir": state.data_dir.to_string_lossy().to_string(),
    })
}

pub(crate) fn handle_context_menu_download(
    app: AppHandle,
    state: Arc<AppState>,
    kind: ContextDownloadKind,
    webview_label: Option<String>,
    fallback_page_url: Option<String>,
) {
    let Some(target) = state.last_context_menu_target.lock().unwrap().clone() else {
        return;
    };
    if target.captured_at.elapsed() > std::time::Duration::from_secs(120) {
        return;
    }

    let chosen_url = match kind {
        ContextDownloadKind::Image => target.image_url.or(target.media_url).or(target.link_url),
        ContextDownloadKind::Link => target.link_url.or(target.image_url).or(target.media_url),
        ContextDownloadKind::Media => target.media_url.or(target.image_url).or(target.link_url),
    };
    let Some(raw) = chosen_url else {
        return;
    };
    let referer = target.page_url.or(fallback_page_url);
    let suggested_name = if kind == ContextDownloadKind::Link {
        target.download_attr.filter(|s| !s.is_empty())
    } else {
        None
    };

    let src_tab = webview_label
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(&target.webview_label);
    let is_private = state.is_tab_private(src_tab);

    if raw.starts_with("http://") || raw.starts_with("https://") {
        if let Ok(parsed) = Url::parse(&raw) {
            start_http_download(
                app,
                state,
                parsed,
                suggested_name.map(PathBuf::from),
                referer,
                is_private,
            );
        }
    } else if raw.starts_with("data:") {
        start_data_url_download(app, state, raw, suggested_name, is_private);
    } else if raw.starts_with("blob:") {
        let target_label = webview_label
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| target.webview_label.clone());
        crate::bridge::authorize_blob_download_for_tab(&target_label);
        let payload = json!({
            "type": "FETCH_BLOB_FOR_DOWNLOAD",
            "url": raw,
            "filenameHint": suggested_name.unwrap_or_default(),
        });
        tauri::async_runtime::spawn(async move {
            let _ = eval_tab_dispatch(&app, &state, &target_label, payload, false).await;
        });
    }
}

pub(crate) fn provide_context_menu_page_info(
    state: &Arc<AppState>,
    webview_label: Option<String>,
    fallback_page_url: Option<String>,
) -> crate::native::ContextMenuPageInfo {
    let target = state
        .last_context_menu_target
        .lock()
        .unwrap()
        .clone()
        .filter(|t| {
            t.captured_at.elapsed() <= std::time::Duration::from_secs(5)
                && webview_label
                    .as_deref()
                    .map(|l| l == t.webview_label)
                    .unwrap_or(true)
        });
    let page_url = fallback_page_url
        .filter(|s| !s.trim().is_empty())
        .or_else(|| target.as_ref().and_then(|t| t.page_url.clone()));
    let is_bookmarked = page_url
        .as_deref()
        .map(|u| state.bookmarks.is_bookmarked(u))
        .unwrap_or(false);
    let (
        is_reader_mode,
        search_engine,
        in_split,
        split_count,
        can_move_split_left,
        can_move_split_right,
        can_equalize_split,
        can_add_split_tab,
    ) = {
        let guard = state.inner.read().unwrap();
        let tab_id = webview_label
            .as_deref()
            .filter(|id| guard.tab_by_id(id).is_some())
            .map(|id| id.to_string())
            .or_else(|| {
                guard
                    .focused_window()
                    .and_then(|w| w.active_tab_id.clone())
            });
        let reader = tab_id
            .as_deref()
            .and_then(|id| guard.tab_by_id(id))
            .map(|t| t.reader_mode)
            .unwrap_or(false);
        let split_info = tab_id.as_deref().and_then(|tid| {
            let wid = guard.window_id_for_tab(tid)?;
            let win = guard.window(&wid)?;
            let g = win.split_group_for_tab(tid)?;
            let n = g.tab_ids.len();
            if n < 2 {
                return None;
            }
            let idx = g.tab_ids.iter().position(|id| id == tid).unwrap_or(0);
            let equal = 1.0 / (n as f64);
            let can_eq = g.ratios.len() == n && g.ratios.iter().any(|r| (*r - equal).abs() > 0.015);
            Some((
                true,
                n,
                idx > 0,
                idx + 1 < n,
                can_eq,
                n < crate::state::MAX_SPLIT_PANES,
            ))
        });
        let (in_sp, cnt, mv_l, mv_r, can_eq, can_add) =
            split_info.unwrap_or((false, 1, false, false, false, false));
        (
            reader,
            guard.browser_settings.search_engine.clone(),
            in_sp,
            cnt,
            mv_l,
            mv_r,
            can_eq,
            can_add,
        )
    };
    let search_engine_name = crate::suggestions::search_engine_label(&search_engine).to_string();

    crate::native::ContextMenuPageInfo {
        is_bookmarked,
        is_reader_mode,
        search_engine_name,
        link_url: target.as_ref().and_then(|t| t.link_url.clone()),
        image_url: target.as_ref().and_then(|t| t.image_url.clone()),
        selected_text: target.as_ref().and_then(|t| t.selected_text.clone()),
        is_editable: target.as_ref().map(|t| t.is_editable).unwrap_or(false),
        in_split,
        split_count,
        can_move_split_left,
        can_move_split_right,
        can_equalize_split,
        can_add_split_tab,
    }
}

pub(crate) fn handle_context_menu_action(
    app: AppHandle,
    state: Arc<AppState>,
    action: crate::native::ContextMenuAction,
    webview_label: Option<String>,
    fallback_page_url: Option<String>,
) {
    use crate::native::ContextMenuAction;

    let tab_id = webview_label
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            state
                .inner
                .read()
                .unwrap()
                .focused_window()
                .and_then(|w| w.active_tab_id.clone())
        });
    let win_id = tab_id
        .as_deref()
        .and_then(|tid| state.inner.read().unwrap().window_id_for_tab(tid))
        .unwrap_or_else(|| state.focused_window_id());
    let target = state
        .last_context_menu_target
        .lock()
        .unwrap()
        .clone()
        .filter(|t| t.captured_at.elapsed() <= std::time::Duration::from_secs(120));

    match action {
        ContextMenuAction::Back => {
            if let Some(tid) = tab_id {
                if let Some(sv) = app.get_webview(&tid) {
                    crate::native::go_back_webview_native(&sv);
                }
            }
        }
        ContextMenuAction::Forward => {
            if let Some(tid) = tab_id {
                if let Some(sv) = app.get_webview(&tid) {
                    crate::native::go_forward_webview_native(&sv);
                }
            }
        }
        ContextMenuAction::Reload => {
            if let Some(tid) = tab_id {
                let _ = reload_tab_by_id(&app, &state, &tid);
            }
        }
        ContextMenuAction::OpenLinkInNewTab => {
            if let Some(url) = target.and_then(|t| t.link_url) {
                let _ = open_url_in_new_tab_in_window(
                    &app,
                    &state,
                    &win_id,
                    &url,
                    false,
                    tab_id.as_deref(),
                );
            }
        }
        ContextMenuAction::OpenLinkInSplitView => {
            if let Some(url) = target.and_then(|t| t.link_url) {
                let _ = open_url_in_split_view_in_window(&app, &state, &win_id, &url);
            }
        }
        ContextMenuAction::OpenLinkInNewWindow => {
            if let Some(url) = target.and_then(|t| t.link_url) {
                let _ = create_browser_window(&app, &state, false, Some(&url), None, None, false);
            }
        }
        ContextMenuAction::OpenLinkInPrivateWindow => {
            if let Some(url) = target.and_then(|t| t.link_url) {
                let _ = create_browser_window(&app, &state, true, Some(&url), None, None, false);
            }
        }
        ContextMenuAction::CopyLinkAddress => {
            if let Some(url) = target.and_then(|t| t.link_url) {
                crate::native::copy_text_to_clipboard_native(&url);
            }
        }
        ContextMenuAction::ShareLink => {
            if let Some(url) = target.and_then(|t| t.link_url) {
                let target_wv = tab_id
                    .as_deref()
                    .and_then(|tid| app.get_webview(tid))
                    .or_else(|| app.get_webview(&win_wv_label(&win_id, "browser-bar")));
                if let Some(wv) = target_wv {
                    crate::native::show_share_sheet_native(&wv, url, None, None, None);
                }
            }
        }
        ContextMenuAction::SharePage => {
            let active_web = {
                let guard = state.inner.read().unwrap();
                guard
                    .window(&win_id)
                    .and_then(|w| w.active_tab())
                    .filter(|t| t.is_web())
                    .map(|t| (t.id.clone(), t.url.clone(), t.title.clone()))
            };
            if let Some((tid, url, title)) = active_web {
                let target_wv = app
                    .get_webview(&tid)
                    .or_else(|| app.get_webview(&win_wv_label(&win_id, "browser-bar")));
                if let Some(wv) = target_wv {
                    crate::native::show_share_sheet_native(&wv, url, Some(title), None, None);
                }
            }
        }
        ContextMenuAction::OpenImageInNewTab => {
            if let Some(url) = target.and_then(|t| t.image_url) {
                let _ = open_url_in_new_tab_in_window(
                    &app,
                    &state,
                    &win_id,
                    &url,
                    true,
                    tab_id.as_deref(),
                );
            }
        }
        ContextMenuAction::CopyImageAddress => {
            if let Some(url) = target.and_then(|t| t.image_url) {
                crate::native::copy_text_to_clipboard_native(&url);
            }
        }
        ContextMenuAction::SearchSelection => {
            if let Some(sel) = target.and_then(|t| t.selected_text) {
                let clean = sel.trim();
                if !clean.is_empty() {
                    let engine = state
                        .inner
                        .read()
                        .unwrap()
                        .browser_settings
                        .search_engine
                        .clone();
                    if let Ok(search_url) = BrowserSettings::build_search_url(&engine, clean) {
                        let _ = open_url_in_new_tab_in_window(
                            &app,
                            &state,
                            &win_id,
                            search_url.as_str(),
                            true,
                            tab_id.as_deref(),
                        );
                    }
                }
            }
        }
        ContextMenuAction::ToggleBookmark => {
            let active_tab = {
                let guard = state.inner.read().unwrap();
                tab_id
                    .as_deref()
                    .and_then(|id| guard.tab_by_id(id))
                    .or_else(|| guard.window(&win_id).and_then(|w| w.active_tab()))
                    .filter(|t| t.is_web())
                    .cloned()
            };
            if let Some(tab) = active_tab {
                let _ = state.bookmarks.toggle(&tab.url, Some(&tab.title), tab.favicon);
                emit_bookmarks_updated(&app, &state);
                emit_chrome_state_all_windows(&app, &state);
            }
        }
        ContextMenuAction::ToggleReaderMode => {
            let app_c = app.clone();
            let state_c = state.clone();
            let wid_c = win_id.clone();
            tauri::async_runtime::spawn(async move {
                let _ = toggle_reader_mode_in_window(&app_c, &state_c, &wid_c).await;
            });
        }
        ContextMenuAction::CopyPageUrl => {
            let url = fallback_page_url
                .filter(|s| !s.trim().is_empty())
                .or_else(|| target.and_then(|t| t.page_url));
            if let Some(u) = url {
                crate::native::copy_text_to_clipboard_native(&u);
            }
        }
        ContextMenuAction::TranslatePage => {
            let url = fallback_page_url
                .filter(|s| !s.trim().is_empty())
                .or_else(|| target.and_then(|t| t.page_url));
            if let Some(u) = url {
                if u.starts_with("http://") || u.starts_with("https://") {
                    if let Ok(translate_url) = Url::parse_with_params(
                        "https://translate.google.com/translate",
                        &[("sl", "auto"), ("tl", "en"), ("u", u.as_str())],
                    ) {
                        if let Some(tid) = tab_id {
                            if let Some(wv) = app.get_webview(&tid) {
                                let _ = wv.navigate(translate_url);
                            }
                        } else {
                            let _ = open_url_in_new_tab_in_window(
                                &app,
                                &state,
                                &win_id,
                                translate_url.as_str(),
                                true,
                                None,
                            );
                        }
                    }
                }
            }
        }
        ContextMenuAction::TranslateSelection => {
            if let Some(sel) = target.and_then(|t| t.selected_text) {
                let clean = sel.trim();
                if !clean.is_empty() {
                    if let Ok(translate_url) = Url::parse_with_params(
                        "https://translate.google.com/",
                        &[("sl", "auto"), ("tl", "en"), ("text", clean), ("op", "translate")],
                    ) {
                        let _ = open_url_in_new_tab_in_window(
                            &app,
                            &state,
                            &win_id,
                            translate_url.as_str(),
                            true,
                            tab_id.as_deref(),
                        );
                    }
                }
            }
        }
        ContextMenuAction::FindInPage => {
            open_find_bar(&app, &state, &win_id);
        }
        ContextMenuAction::PrintPage => {
            if let Some(tid) = tab_id {
                if let Some(sv) = app.get_webview(&tid) {
                    let _ = sv.eval("window.print();");
                }
            }
        }
        ContextMenuAction::ViewPageSource => {
            let target_tid = tab_id.or_else(|| {
                state
                    .inner
                    .read()
                    .unwrap()
                    .window(&win_id)
                    .and_then(|w| w.active_tab())
                    .map(|t| t.id.clone())
            });
            if let Some(tid) = target_tid {
                let app_c = app.clone();
                let state_c = state.clone();
                let wid_c = win_id.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = open_view_source_for_tab(&app_c, &state_c, &wid_c, &tid).await;
                });
            }
        }
        ContextMenuAction::TogglePictureInPicture => {
            let target_tid = tab_id.or_else(|| {
                state
                    .inner
                    .read()
                    .unwrap()
                    .window(&win_id)
                    .and_then(|w| w.active_tab())
                    .map(|t| t.id.clone())
            });
            if let Some(tid) = target_tid {
                if let Some(sv) = app.get_webview(&tid) {
                    crate::native::toggle_picture_in_picture_native(&sv);
                }
            }
        }
        ContextMenuAction::CaptureFullPage | ContextMenuAction::CaptureSelection => {
            let is_selection = matches!(action, ContextMenuAction::CaptureSelection);
            let target_tid = tab_id.or_else(|| {
                state
                    .inner
                    .read()
                    .unwrap()
                    .window(&win_id)
                    .and_then(|w| w.active_tab())
                    .filter(|t| t.is_web())
                    .map(|t| t.id.clone())
            });
            if let Some(tid) = target_tid {
                let app_c = app.clone();
                let state_c = state.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = capture_tab_screenshot_to_downloads(&app_c, &state_c, &tid, is_selection).await;
                });
            }
        }
        ContextMenuAction::SwapSplitLeft => {
            if let Some(tid) = tab_id {
                let _ = move_split_pane_in_window(&app, &state, &win_id, &tid, -1);
            }
        }
        ContextMenuAction::SwapSplitRight => {
            if let Some(tid) = tab_id {
                let _ = move_split_pane_in_window(&app, &state, &win_id, &tid, 1);
            }
        }
        ContextMenuAction::EqualizeSplitWidths => {
            let reset = {
                let mut guard = state.inner.write().unwrap();
                guard
                    .window_mut(&win_id)
                    .and_then(|win| {
                        let gid = tab_id
                            .as_deref()
                            .and_then(|tid| win.split_group_for_tab(tid))
                            .or_else(|| win.active_split_group())
                            .map(|g| g.id.clone())?;
                        Some(win.reset_split_ratios(&gid))
                    })
                    .unwrap_or(false)
            };
            if reset {
                apply_layout_for_window_animated(&app, &state, &win_id);
                state.persist_session_for_window(&win_id);
                emit_chrome_state_for_window(&app, &state, &win_id);
            }
        }
        ContextMenuAction::NewSplitTab => {
            let _ = split_with_new_tab_in_window(&app, &state, &win_id);
        }
        ContextMenuAction::RemoveFromSplit => {
            if let Some(tid) = tab_id {
                let _ = unsplit_tab_in_window(&app, &state, &win_id, &tid, false);
            }
        }
        ContextMenuAction::UnsplitAll => {
            if let Some(tid) = tab_id {
                let _ = unsplit_tab_in_window(&app, &state, &win_id, &tid, true);
            }
        }
    }
}

pub(crate) async fn capture_tab_screenshot_to_downloads(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
    is_selection: bool,
) -> Result<String, String> {
    let wv = app
        .get_webview(tab_id)
        .ok_or_else(|| "Tab webview is not open.".to_string())?;

    let png_bytes = if is_selection {
        let rect = match crate::bridge::eval_tab_dispatch_with_timeout(
            app,
            state,
            tab_id,
            json!({ "type": "GET_SELECTION_RECT" }),
            true,
            5,
        )
        .await
        {
            Ok(val) if val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) => {
                let w = val.get("width").and_then(|v| v.as_f64()).unwrap_or(0.0);
                let h = val.get("height").and_then(|v| v.as_f64()).unwrap_or(0.0);
                if w >= 4.0 && h >= 4.0 {
                    let x = val.get("x").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let y = val.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    Some((x, y, w, h))
                } else {
                    None
                }
            }
            _ => None,
        };
        let rx = crate::native::capture_webview_screenshot_native(&wv, rect);
        tokio::time::timeout(std::time::Duration::from_secs(15), rx)
            .await
            .map_err(|_| "Timed out capturing screenshot.".to_string())?
            .map_err(|_| "Screenshot capture channel closed.".to_string())??
    } else {
        // Scroll-and-stitch capture: WKWebView's takeSnapshotWithConfiguration only paints
        // tiles inside its live visible viewport, so capturing a full page requires scrolling
        // through the document viewport-by-viewport and stitching the resulting Retina PNGs.
        let prep = crate::bridge::eval_tab_dispatch_with_timeout(
            app,
            state,
            tab_id,
            json!({ "type": "PREPARE_FULL_PAGE_CAPTURE" }),
            true,
            5,
        )
        .await;

        let capture_res: Result<Vec<u8>, String> = match prep {
            Ok(val) if val.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) => {
                let mut viewport_h = val
                    .get("viewportHeight")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0)
                    .max(1.0);
                let mut total_h = val
                    .get("totalHeight")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(viewport_h)
                    .max(viewport_h);

                let mut tiles: Vec<Vec<u8>> = Vec::new();
                let mut target_y = 0.0f64;
                let max_tiles = 24usize;
                let mut prev_actual_y: Option<f64> = None;

                while target_y < total_h - 0.5 && tiles.len() < max_tiles {
                    let actual_y = if tiles.is_empty() {
                        val.get("actualY").and_then(|v| v.as_f64()).unwrap_or(0.0)
                    } else {
                        match crate::bridge::eval_tab_dispatch_with_timeout(
                            app,
                            state,
                            tab_id,
                            json!({
                                "type": "SCROLL_FULL_PAGE_CAPTURE",
                                "y": target_y,
                                "hideFixed": true
                            }),
                            true,
                            5,
                        )
                        .await
                        {
                            Ok(sv) if sv.get("ok").and_then(|v| v.as_bool()).unwrap_or(false) => {
                                if let Some(vh) = sv.get("viewportHeight").and_then(|v| v.as_f64()) {
                                    if vh >= 1.0 {
                                        viewport_h = vh;
                                    }
                                }
                                if let Some(th) = sv.get("totalHeight").and_then(|v| v.as_f64()) {
                                    if th >= viewport_h {
                                        total_h = total_h.min(th).max(target_y + 1.0);
                                    }
                                }
                                sv.get("actualY").and_then(|v| v.as_f64()).unwrap_or(target_y)
                            }
                            _ => break,
                        }
                    };

                    let crop_top = (target_y - actual_y).max(0.0);
                    let remaining_doc = (total_h - target_y).max(0.0);
                    let avail_view = (viewport_h - crop_top).max(0.0);
                    let slice_h = remaining_doc.min(avail_view);
                    if slice_h < 1.0 {
                        break;
                    }

                    let top_ratio = (crop_top / viewport_h).clamp(0.0, 1.0);
                    let height_ratio = (slice_h / viewport_h).clamp(0.0, 1.0);
                    let rx = crate::native::capture_webview_viewport_slice_native(
                        &wv,
                        top_ratio,
                        height_ratio,
                    );
                    let tile_bytes = tokio::time::timeout(std::time::Duration::from_secs(10), rx)
                        .await
                        .map_err(|_| "Timed out capturing screenshot tile.".to_string())?
                        .map_err(|_| "Screenshot capture channel closed.".to_string())??;
                    tiles.push(tile_bytes);

                    target_y += slice_h;
                    // If the document did not scroll at all on a subsequent tile and we already
                    // captured the full viewport, stop cleanly to avoid repeating content.
                    if let Some(prev_y) = prev_actual_y {
                        if (actual_y - prev_y).abs() < 0.5 && (crop_top + slice_h) >= viewport_h - 1.0 {
                            break;
                        }
                    }
                    prev_actual_y = Some(actual_y);
                }

                if tiles.is_empty() {
                    let rx = crate::native::capture_webview_screenshot_native(&wv, None);
                    tokio::time::timeout(std::time::Duration::from_secs(15), rx)
                        .await
                        .map_err(|_| "Timed out capturing screenshot.".to_string())?
                        .map_err(|_| "Screenshot capture channel closed.".to_string())?
                } else {
                    crate::native::stitch_vertical_png_tiles_native(tiles)
                }
            }
            _ => {
                let rx = crate::native::capture_webview_screenshot_native(&wv, None);
                tokio::time::timeout(std::time::Duration::from_secs(15), rx)
                    .await
                    .map_err(|_| "Timed out capturing screenshot.".to_string())?
                    .map_err(|_| "Screenshot capture channel closed.".to_string())?
            }
        };

        let _ = crate::bridge::eval_tab_dispatch_with_timeout(
            app,
            state,
            tab_id,
            json!({ "type": "FINISH_FULL_PAGE_CAPTURE" }),
            true,
            3,
        )
        .await;

        capture_res?
    };

    let (dl_dir, page_url, is_private) = {
        let guard = state.inner.read().unwrap();
        let dir = effective_download_dir(&guard.browser_settings.downloads.download_dir);
        let url = guard
            .tab_by_id(tab_id)
            .map(|t| t.url.clone())
            .unwrap_or_default();
        (dir, url, state.is_tab_private(tab_id))
    };
    let _ = std::fs::create_dir_all(&dl_dir);

    let host_slug = Url::parse(&page_url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
        .map(|h| {
            h.trim_start_matches("www.")
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' })
                .take(40)
                .collect::<String>()
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "page".to_string());
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let prefix = if is_selection { "selection" } else { "screenshot" };
    let base_name = format!("{prefix}-{host_slug}-{stamp}.png");
    let target_path = unique_destination_path(&dl_dir, &base_name);
    tokio::fs::write(&target_path, &png_bytes)
        .await
        .map_err(|e| format!("Failed to save screenshot: {e}"))?;

    let final_name = target_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(&base_name)
        .to_string();
    let final_path_str = target_path.to_string_lossy().to_string();
    let size = png_bytes.len() as u64;
    let now = chrono::Utc::now().to_rfc3339();
    state.downloads.insert_item(DownloadItem {
        id: uuid::Uuid::new_v4().to_string(),
        is_private,
        url: page_url,
        filename: final_name,
        path: final_path_str.clone(),
        host: host_slug,
        total_bytes: Some(size),
        downloaded_bytes: size,
        speed_bps: 0.0,
        eta_seconds: Some(0),
        state: DownloadState::Completed,
        error: None,
        started_at: now.clone(),
        finished_at: Some(now),
        accepts_ranges: false,
        part_path: None,
    });
    emit_downloads_state(app, state);
    show_download_toast_if_enabled(app, state);
    schedule_download_toast_auto_hide(app, state);
    Ok(final_path_str)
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

pub(crate) fn pause_webview_media(wv: &tauri::Webview) {
    crate::native::pause_webview_media_native(wv);
    let _ = wv.eval(
        "try{document.querySelectorAll('video,audio').forEach(function(m){if(!m.paused)m.pause();});}catch(e){}",
    );
}

pub(crate) fn pause_webview_media_if_not_pip(wv: &tauri::Webview) {
    crate::native::pause_webview_media_if_not_pip_native(wv);
}

pub(crate) fn pause_all_webview_media(app: &AppHandle, state: &AppState) {
    let created: Vec<String> = {
        let guard = state.inner.read().unwrap();
        guard
            .windows
            .values()
            .flat_map(|w| w.created_tab_webviews.iter().cloned())
            .collect()
    };
    for tab_id in created {
        if is_tab_in_pip(&tab_id) {
            continue;
        }
        if let Some(sv) = app.get_webview(&tab_id) {
            pause_webview_media_if_not_pip(&sv);
        }
    }
}

pub(crate) fn sync_hidden_tab_media(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    next_visible: &[String],
) {
    let prev = {
        let mut map = last_visible_tab_map().lock().unwrap();
        let entry = map.entry(win_id.to_string()).or_default();
        let prev = entry.clone();
        *entry = next_visible.to_vec();
        prev
    };
    // Keep playing background audio/video tabs awake without auto-entering PiP.
    for prev_id in prev {
        if !next_visible.iter().any(|v| v == &prev_id)
            && should_keep_background_tab_unhidden(state, &prev_id)
        {
            if let Some(sv) = app.get_webview(&prev_id) {
                crate::native::keep_webview_awake_for_media_native(&sv);
            }
        }
    }
}

pub(crate) fn park_background_tab_webview(state: &AppState, sv: &tauri::Webview, tab_id: &str) {
    if should_keep_background_tab_unhidden(state, tab_id) {
        // Keep playing/PiP webviews unhidden at z-index 0 (completely covered by the opaque
        // active view) so macOS WebKit never suspends or pauses PiP / background audio.
        parked_back_webviews()
            .lock()
            .unwrap()
            .insert(sv.label().to_string());
        webview_frames_map().lock().unwrap().remove(sv.label());
        crate::native::keep_webview_awake_for_media_native(sv);
        crate::native::send_webview_to_back(sv);
    } else {
        parked_back_webviews().lock().unwrap().remove(sv.label());
        hide_webview_cached(sv);
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn show_active_browser_at(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    active_tab_id: Option<&str>,
    active_is_home: bool,
    active_internal: Option<InternalPage>,
    created: &std::collections::HashSet<String>,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) {
    let mut visible_web = Vec::new();
    let mut created_now = created.clone();
    if !active_is_home && active_internal.is_none() {
        if let Some(id) = active_tab_id {
            if !created_now.contains(id) || app.get_webview(id).is_none() {
                if let Some(state_arc) = app.try_state::<Arc<AppState>>() {
                    let url_opt = state_arc
                        .inner
                        .read()
                        .unwrap()
                        .tab_by_id(id)
                        .filter(|t| t.is_web())
                        .map(|t| t.url.clone());
                    if let Some(url) = url_opt {
                        if let Some(t) = state_arc.inner.write().unwrap().tab_by_id_mut(id) {
                            t.sleeping = false;
                        }
                        if ensure_tab_webview(app, state_arc.inner(), id, &url, true).is_ok() {
                            created_now.insert(id.to_string());
                        }
                    }
                }
            }
            if app.get_webview(id).is_some() {
                visible_web.push(id.to_string());
            }
        }
    }
    sync_hidden_tab_media(app, state, win_id, &visible_web);

    for slot in 1..=2 {
        if let Some(h) = app.get_webview(&win_wv_label(win_id, home_slot_base_label(slot))) {
            hide_webview_cached(&h);
        }
    }

    let home_label = win_wv_label(win_id, "browser-home");
    if let Some(page) = active_internal {
        if let Some(home) = app.get_webview(&home_label) {
            hide_webview_cached(&home);
        }
        for p in InternalPage::ALL {
            if p == page {
                if let Ok(wv) = ensure_internal_webview(app, state, win_id, p) {
                    set_webview_resize_mode_cached(&wv, crate::native::ChildWebviewResizeMode::ContentFill);
                    set_webview_frame(&wv, x, y, width, height);
                }
            } else if let Some(wv) = app.get_webview(&win_wv_label(win_id, p.webview_label())) {
                hide_webview_cached(&wv);
            }
        }
        for tab_id in &created_now {
            if let Some(sv) = app.get_webview(tab_id) {
                park_background_tab_webview(state, &sv, tab_id);
            }
        }
        return;
    }

    for p in InternalPage::ALL {
        if let Some(wv) = app.get_webview(&win_wv_label(win_id, p.webview_label())) {
            hide_webview_cached(&wv);
        }
    }

    match visible_web.first().map(|s| s.as_str()) {
        None => {
            if let Some(home) = app.get_webview(&home_label) {
                set_webview_resize_mode_cached(&home, crate::native::ChildWebviewResizeMode::ContentFill);
                set_webview_frame(&home, x, y, width, height);
            }
            for tab_id in &created_now {
                if let Some(sv) = app.get_webview(tab_id) {
                    park_background_tab_webview(state, &sv, tab_id);
                }
            }
        }
        Some(active_id) => {
            if let Some(home) = app.get_webview(&home_label) {
                hide_webview_cached(&home);
            }
            for tab_id in &created_now {
                if let Some(sv) = app.get_webview(tab_id) {
                    if tab_id == active_id {
                        set_webview_resize_mode_cached(&sv, crate::native::ChildWebviewResizeMode::ContentFill);
                        set_webview_frame(&sv, x, y, width, height);
                    } else {
                        park_background_tab_webview(state, &sv, tab_id);
                    }
                }
            }
        }
    }
}

pub(crate) fn apply_layout_for_window(app: &AppHandle, state: &AppState, win_id: &str) {
    apply_layout_for_window_inner(app, state, win_id, false);
}

pub(crate) fn apply_layout_for_window_animated(app: &AppHandle, state: &AppState, win_id: &str) {
    apply_layout_for_window_inner(app, state, win_id, true);
}

fn apply_layout_for_window_inner(app: &AppHandle, state: &AppState, win_id: &str, animate: bool) {
    crate::popovers::hide_permission_popover_if_tab_hidden(app, state, win_id);
    let Some(window) = app.get_window(win_id) else {
        return;
    };
    let Ok(phys_size) = window.inner_size() else {
        return;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let logical: LogicalSize<f64> = phys_size.to_logical(scale);
    let width = logical.width.max(480.0);
    let height = logical.height.max(360.0);

    #[derive(Clone)]
    struct PaneSpec {
        tab_id: String,
        url: String,
        zoom: f64,
        is_home: bool,
        internal: Option<InternalPage>,
        ratio: f64,
    }

    let (active_tab_id, focused, is_light, created, panes) = {
        let guard = state.inner.read().unwrap();
        let Some(win) = guard.window(win_id) else {
            return;
        };
        let is_light = resolve_effective_is_light(&guard.browser_settings.theme) && !win.is_private;
        let active_id = win.active_tab().map(|t| t.id.clone());
        let panes: Vec<PaneSpec> = if let Some(group) = win.active_split_group() {
            group
                .tab_ids
                .iter()
                .enumerate()
                .filter_map(|(i, tid)| {
                    let t = win.tab_by_id(tid)?;
                    let ratio = group
                        .ratios
                        .get(i)
                        .copied()
                        .unwrap_or(1.0 / (group.tab_ids.len() as f64));
                    Some(PaneSpec {
                        tab_id: t.id.clone(),
                        url: t.url.clone(),
                        zoom: t.zoom,
                        is_home: t.is_home(),
                        internal: t.internal_page(),
                        ratio,
                    })
                })
                .collect()
        } else if let Some(active) = win.active_tab() {
            vec![PaneSpec {
                tab_id: active.id.clone(),
                url: active.url.clone(),
                zoom: active.zoom,
                is_home: active.is_home(),
                internal: active.internal_page(),
                ratio: 1.0,
            }]
        } else {
            Vec::new()
        };
        (
            active_id,
            win.window_focused,
            is_light,
            win.created_tab_webviews.clone(),
            panes,
        )
    };

    // A page video in fullscreen mode owns the whole window: hide the browser
    // chrome and give the tab every pixel. This is re-derived on every layout
    // pass, so a missed event can never leave the toolbar hidden permanently.
    #[cfg(not(target_os = "macos"))]
    let cover_fullscreen = active_tab_id
        .as_deref()
        .map(|id| is_tab_in_element_fullscreen(id) && app.get_webview(id).is_some())
        .unwrap_or(false);
    #[cfg(target_os = "macos")]
    let cover_fullscreen = false;

    let is_fs = is_window_fullscreen(&window);
    let inset = if is_fs || cover_fullscreen {
        0.0
    } else {
        FRAME_INSET
    };
    let radius = if is_fs || cover_fullscreen {
        0.0
    } else {
        CARD_RADIUS
    };
    let top_h = top_chrome_height(state);
    let card_y = if cover_fullscreen { 0.0 } else { top_h };
    let card_h = if cover_fullscreen {
        height
    } else {
        (height - top_h - inset).max(120.0)
    };
    let full_card_w = if cover_fullscreen {
        width
    } else {
        (width - 2.0 * inset).max(320.0)
    };

    if let Some(bar) = app.get_webview(&win_wv_label(win_id, "browser-bar")) {
        if cover_fullscreen {
            hide_webview_cached(&bar);
        } else {
            set_webview_frame(&bar, 0.0, 0.0, width, top_h);
        }
    }
    #[cfg(target_os = "macos")]
    {
        // AppKit may only be touched on the main thread, and this layout can run
        // from async Tauri commands (e.g. the tab bridge). Hop to main instead.
        let app_tl = app.clone();
        let wid_tl = win_id.to_string();
        let _ = app.run_on_main_thread(move || {
            if let Some(w) = app_tl.get_window(&wid_tl) {
                if let Ok(ns_win) = w.ns_window() {
                    crate::native::set_macos_traffic_lights_hidden(ns_win, cover_fullscreen);
                }
            }
        });
    }

    // Fast path for normal single-pane layout (keeps zero overhead & identical behavior)
    if panes.len() <= 1 {
        let single = panes.first();
        let single_lbl = single.and_then(|p| {
            if let Some(page) = p.internal {
                Some(win_wv_label(win_id, page.webview_label()))
            } else if p.is_home {
                Some(win_wv_label(win_id, "browser-home"))
            } else {
                Some(p.tab_id.clone())
            }
        });
        {
            let mut map = visible_pane_webview_map().lock().unwrap();
            if let (Some(p), Some(lbl)) = (single, single_lbl) {
                map.insert(win_id.to_string(), vec![(p.tab_id.clone(), lbl)]);
            } else {
                map.remove(win_id);
            }
        }
        let border_alpha = if is_fs || cover_fullscreen {
            0.0
        } else if focused {
            0.10
        } else {
            0.05
        };
        crate::native::sync_split_dividers_native(&window, win_id, Vec::new(), is_light, animate);
        let single_pdf = single.filter(|p| {
            !cover_fullscreen
                && !p.is_home
                && p.internal.is_none()
                && is_tab_pdf_viewer_target(&p.tab_id, &p.url)
        });
        let ((content_x, content_y, content_w, content_h), pdf_native_mounted) =
            if let Some(p) = single_pdf {
                layout_docked_pdf_viewer_for_pane(
                    app,
                    state,
                    win_id,
                    &p.tab_id,
                    &p.url,
                    p.zoom,
                    inset,
                    card_y,
                    full_card_w,
                    card_h,
                )
            } else {
                hide_docked_pdf_viewer_chrome(app, win_id);
                ((inset, card_y, full_card_w, card_h), false)
            };
        show_active_browser_at(
            app,
            state,
            win_id,
            active_tab_id.as_deref(),
            single.map(|p| p.is_home).unwrap_or(true),
            single.and_then(|p| p.internal),
            &created,
            content_x,
            content_y,
            content_w,
            content_h,
        );
        // Ensure border alpha returns to standard single-pane style after exiting Split View.
        if let Some(p) = single {
            let lbl = if let Some(page) = p.internal {
                win_wv_label(win_id, page.webview_label())
            } else if p.is_home {
                win_wv_label(win_id, "browser-home")
            } else {
                p.tab_id.clone()
            };
            if let Some(wv) = app.get_webview(&lbl) {
                if single_pdf.is_some() {
                    if pdf_native_mounted {
                        hide_webview_cached(&wv);
                    } else {
                        crate::native::style_webview_card(&wv, 0.0, 0.0);
                    }
                } else {
                    crate::native::style_webview_card(&wv, radius, border_alpha);
                    if animate {
                        crate::native::animate_webview_border_alpha_native(&wv, border_alpha, 0.16);
                    }
                }
            }
        }
        return;
    }

    let prev_frames: HashMap<String, (bool, i32, i32, i32, i32)> = if animate {
        webview_frames_map().lock().unwrap().clone()
    } else {
        HashMap::new()
    };

    // Multi-pane Split View layout (2 or 3 side-by-side rounded cards)
    let n = panes.len();
    let total_gap = SPLIT_GAP * ((n - 1) as f64);
    let usable_w = (full_card_w - total_gap).max(200.0);

    let mut visible_web_ids: Vec<String> = Vec::new();
    let mut used_home_slots: Vec<bool> = vec![false; 3];
    let mut used_internals: Vec<InternalPage> = Vec::new();
    let mut pane_map_entries: Vec<(String, String)> = Vec::with_capacity(n);
    let mut dividers: Vec<crate::native::SplitDividerSpec> = Vec::with_capacity(n - 1);
    let equal_ratio = 1.0 / (n as f64);
    let can_equalize = panes
        .iter()
        .any(|p| (p.ratio - equal_ratio).abs() > 0.015);
    let can_add_pane = n < crate::state::MAX_SPLIT_PANES;

    let mut next_home_slot = 0usize;
    let mut cursor_x = inset;
    let mut created_now = created.clone();
    let mut docked_pdf_active = false;

    for (i, pane) in panes.iter().enumerate() {
        let is_last = i + 1 == n;
        let pane_w = if is_last {
            (inset + full_card_w - cursor_x).max(120.0)
        } else {
            (usable_w * pane.ratio).round().max(120.0)
        };
        let is_active_pane = active_tab_id.as_deref() == Some(pane.tab_id.as_str());
        let border_alpha = if is_fs || cover_fullscreen {
            0.0
        } else if is_active_pane {
            if is_light { 0.30 } else { 0.28 }
        } else if is_light {
            0.06
        } else {
            0.05
        };

        let wv_opt = if let Some(page) = pane.internal {
            used_internals.push(page);
            ensure_internal_webview(app, state, win_id, page).ok()
        } else if pane.is_home {
            let slot = next_home_slot.min(2);
            next_home_slot = next_home_slot.saturating_add(1);
            used_home_slots[slot] = true;
            ensure_home_webview_slot(app, state, win_id, slot)
        } else {
            if !created_now.contains(&pane.tab_id) || app.get_webview(&pane.tab_id).is_none() {
                if let Some(state_arc) = app.try_state::<Arc<AppState>>() {
                    if let Some(t) = state_arc.inner.write().unwrap().tab_by_id_mut(&pane.tab_id) {
                        t.sleeping = false;
                    }
                    let _ = ensure_tab_webview(app, state_arc.inner(), &pane.tab_id, &pane.url, true);
                    created_now.insert(pane.tab_id.clone());
                }
            }
            visible_web_ids.push(pane.tab_id.clone());
            app.get_webview(&pane.tab_id)
        };

        if let Some(wv) = wv_opt {
            let wv_lbl = wv.label().to_string();
            let was_visible = matches!(prev_frames.get(&wv_lbl), Some((true, _, _, _, _)));
            pane_map_entries.push((pane.tab_id.clone(), wv_lbl));
            set_webview_resize_mode_cached(&wv, crate::native::ChildWebviewResizeMode::Manual);
            let pane_is_active_pdf = is_active_pane
                && !cover_fullscreen
                && !pane.is_home
                && pane.internal.is_none()
                && is_tab_pdf_viewer_target(&pane.tab_id, &pane.url);
            if pane_is_active_pdf {
                docked_pdf_active = true;
                let ((cx, cy, cw, ch), pdf_native_mounted) = layout_docked_pdf_viewer_for_pane(
                    app,
                    state,
                    win_id,
                    &pane.tab_id,
                    &pane.url,
                    pane.zoom,
                    cursor_x,
                    card_y,
                    pane_w,
                    card_h,
                );
                if pdf_native_mounted {
                    hide_webview_cached(&wv);
                } else {
                    set_webview_frame(&wv, cx, cy, cw, ch);
                    crate::native::style_webview_card(&wv, 0.0, 0.0);
                }
            } else {
                set_webview_frame(&wv, cursor_x, card_y, pane_w, card_h);
                crate::native::style_webview_card(&wv, radius, border_alpha);
                if animate && was_visible {
                    crate::native::animate_webview_border_alpha_native(&wv, border_alpha, 0.16);
                }
            }
        }

        if !is_last {
            let div_x = cursor_x + pane_w;
            dividers.push(crate::native::SplitDividerSpec {
                divider_index: i,
                x: div_x,
                y: card_y,
                w: SPLIT_GAP,
                h: card_h,
                pane_count: n,
                can_add_pane,
                can_equalize,
            });
            cursor_x = div_x + SPLIT_GAP;
        }
    }

    {
        visible_pane_webview_map()
            .lock()
            .unwrap()
            .insert(win_id.to_string(), pane_map_entries);
    }

    // Keep media alive across all visible panes without auto-entering PiP
    sync_hidden_tab_media(app, state, win_id, &visible_web_ids);

    // Hide unused home slots, unused internal pages, and park off-screen web tabs
    for (slot, used) in used_home_slots.iter().enumerate() {
        if !used {
            if let Some(home) = app.get_webview(&win_wv_label(win_id, home_slot_base_label(slot))) {
                hide_webview_cached(&home);
            }
        }
    }
    for p in InternalPage::ALL {
        if !used_internals.contains(&p) {
            if let Some(iv) = app.get_webview(&win_wv_label(win_id, p.webview_label())) {
                hide_webview_cached(&iv);
            }
        }
    }
    for tab_id in &created_now {
        if !visible_web_ids.iter().any(|v| v == tab_id) {
            if let Some(sv) = app.get_webview(tab_id) {
                park_background_tab_webview(state, &sv, tab_id);
            }
        }
    }

    if !docked_pdf_active {
        hide_docked_pdf_viewer_chrome(app, win_id);
    }

    if cover_fullscreen {
        crate::native::sync_split_dividers_native(&window, win_id, Vec::new(), is_light, animate);
    } else {
        crate::native::sync_split_dividers_native(&window, win_id, dividers, is_light, animate);
    }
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

pub fn enforce_max_alive_webviews(app: &AppHandle, state: &AppState) {
    let to_evict: Vec<String> = {
        let mut guard = state.inner.write().unwrap();
        let limit = guard.browser_settings.max_alive_webviews;
        if limit == 0 {
            return;
        }
        let limit = limit.clamp(1, 12);
        let mut evicted = Vec::new();
        for win in guard.windows.values_mut() {
            let visible_ids = win.visible_tab_ids();
            let created_snapshot = win.created_tab_webviews.clone();
            win.tab_lru.retain(|id| created_snapshot.contains(id));
            while win.created_tab_webviews.len() > limit {
                let candidate = win
                    .tab_lru
                    .iter()
                    .find(|id| !visible_ids.iter().any(|v| v == *id) && !is_tab_in_pip(id))
                    .cloned();
                let Some(id) = candidate else {
                    break;
                };
                win.tab_lru.retain(|x| x != &id);
                win.created_tab_webviews.remove(&id);
                if let Some(t) = win.tab_by_id_mut(&id) {
                    t.sleeping = true;
                    t.loading = false;
                    t.progress = 0.0;
                    t.audible = false;
                }
                evicted.push(id);
            }
        }
        evicted
    };
    for id in to_evict {
        clear_webview_frame_cache(&id);
        state.remove_tab_bridge_token(&id);
        if let Some(wv) = app.get_webview(&id) {
            pause_webview_media(&wv);
            crate::native::cleanup_webview_native(&wv);
            crate::webext::notify_tab_webview_detached_native(app, id.clone());
            let _ = wv.close();
        }
    }
}

pub fn apply_browser_settings_live(app: &AppHandle, state: &Arc<AppState>) {
    let (settings, created) = {
        let guard = state.inner.read().unwrap();
        (
            guard.browser_settings.clone(),
            guard
                .windows
                .values()
                .flat_map(|w| w.created_tab_webviews.iter().cloned())
                .collect::<Vec<String>>(),
        )
    };

    crate::native::set_site_permission_defaults(
        settings.permissions.camera == "ask",
        settings.permissions.microphone == "ask",
        settings.permissions.location == "ask",
        settings.permissions.notifications == "ask",
    );
    crate::native::set_https_only_mode_native(settings.https_only_mode);
    crate::safebrowsing::set_enabled(settings.safe_browsing_enabled);
    crate::native::sync_content_blocker_native(
        app,
        settings.content_blocker_enabled,
        settings.content_blocker_allowlist.clone(),
        created.clone(),
    );

    for tab_id in created {
        if let Some(wv) = app.get_webview(&tab_id) {
            let (win_id_opt, tab_url) = {
                let guard = state.inner.read().unwrap();
                let wid = guard.window_id_for_tab(&tab_id);
                let url = guard
                    .tab_by_id(&tab_id)
                    .map(|t| t.url.clone())
                    .unwrap_or_default();
                (wid, url)
            };
            let effective_zoom = if tab_url.starts_with("http://") || tab_url.starts_with("https://") {
                state.effective_zoom_for_url(&tab_url)
            } else {
                settings.default_zoom
            };
            {
                let mut guard = state.inner.write().unwrap();
                if let Some(t) = guard.tab_by_id_mut(&tab_id) {
                    t.zoom = effective_zoom;
                }
            }
            crate::native::apply_webview_browser_settings(
                &wv,
                effective_zoom,
                settings.allow_pip_and_fullscreen,
                settings.suspend_hidden_browser,
                true,
            );
            if let Some(wid) = win_id_opt {
                let origin = crate::storage::normalize_origin(&tab_url);
                if origin.starts_with("http://") || origin.starts_with("https://") {
                    for (store_p, js_p) in [
                        ("camera", "camera"),
                        ("microphone", "microphone"),
                        ("location", "geolocation"),
                        ("notifications", "notifications"),
                    ] {
                        let eff = state.effective_site_permission_state(&wid, &origin, store_p);
                        let js = format!(
                            "(function(){{ try {{ var fn = globalThis[Symbol.for('__wb_sync_site_perm')]; if (typeof fn === 'function') fn('{js_p}', '{eff}'); }} catch(e){{}} }})();"
                        );
                        let _ = wv.eval(&js);
                    }
                }
            }
        }
    }

    enforce_max_alive_webviews(app, state);
    let is_light = resolve_effective_is_light(&settings.theme);
    let (shell_bg, base_bg, popover_bg) = theme_colors(false, is_light);
    let win_theme = if is_light {
        tauri::Theme::Light
    } else {
        tauri::Theme::Dark
    };
    let theme_mode_for_ns = settings.theme.clone();
    const POPOVER_CARDS: &[(&str, f64, f64)] = &[
        ("tab-popover", 8.0, 0.16),
        ("tab-hover-card", 10.0, 0.16),
        ("menu-popover", 8.0, 0.16),
        ("omnibox-popover", 10.0, 0.0),
        ("find-bar", 8.0, 0.16),
        ("download-toast", 8.0, 0.16),
        ("tab-search", 10.0, 0.18),
        ("site-info-popover", 10.0, 0.18),
        ("permission-popover", 10.0, 0.18),
        ("bookmark-popover", 12.0, 0.18),
        ("confirm-dialog", 14.0, 0.16),
        ("pdf-tools-popover", 10.0, 0.18),
        ("pdf-viewer-bar", 0.0, 0.0),
        ("pdf-viewer-sidebar", 0.0, 0.0),
    ];
    for wid in state.all_window_ids() {
        let is_priv = state
            .inner
            .read()
            .unwrap()
            .window(&wid)
            .map(|w| w.is_private)
            .unwrap_or(false);
        if !is_priv {
            if let Some(win) = app.get_window(&wid) {
                let _ = win.set_theme(Some(win_theme));
                let _ = win.set_background_color(Some(shell_bg));
                #[cfg(target_os = "macos")]
                {
                    let win_tl = win.clone();
                    let mode_c = theme_mode_for_ns.clone();
                    let _ = app.run_on_main_thread(move || {
                        if let Ok(ns_win) = win_tl.ns_window() {
                            crate::native::set_window_appearance_native(ns_win, &mode_c);
                            crate::native::reposition_macos_traffic_lights(
                                ns_win,
                                TRAFFIC_LIGHT_X,
                                TOP_BAR_H,
                            );
                        }
                    });
                }
                let is_fs = is_window_fullscreen(&win);
                let focused = state
                    .inner
                    .read()
                    .unwrap()
                    .window(&wid)
                    .map(|w| w.window_focused)
                    .unwrap_or(true);
                let radius = if is_fs { 0.0 } else { CARD_RADIUS };
                let alpha = if is_fs { 0.0 } else if focused { 0.10 } else { 0.05 };
                if let Some(bar) = app.get_webview(&win_wv_label(&wid, "browser-bar")) {
                    let _ = bar.set_background_color(Some(shell_bg));
                }
                for slot in 0..=2 {
                    if let Some(home) =
                        app.get_webview(&win_wv_label(&wid, home_slot_base_label(slot)))
                    {
                        let _ = home.set_background_color(Some(base_bg));
                        crate::native::style_webview_card(&home, radius, alpha);
                    }
                }
                for page in InternalPage::ALL {
                    if let Some(iv) = app.get_webview(&win_wv_label(&wid, page.webview_label())) {
                        let _ = iv.set_background_color(Some(base_bg));
                        crate::native::style_webview_card(&iv, radius, alpha);
                    }
                }
                for &(pop_name, pop_radius, pop_alpha) in POPOVER_CARDS {
                    if let Some(pop) = app.get_webview(&win_wv_label(&wid, pop_name)) {
                        let _ = pop.set_background_color(Some(popover_bg));
                        crate::native::style_webview_card(&pop, pop_radius, pop_alpha);
                    }
                }
                let tab_ids: Vec<String> = state
                    .inner
                    .read()
                    .unwrap()
                    .window(&wid)
                    .map(|w| w.created_tab_webviews.iter().cloned().collect())
                    .unwrap_or_default();
                for tid in tab_ids {
                    if let Some(twv) = app.get_webview(&tid) {
                        crate::native::style_webview_card(&twv, radius, alpha);
                    }
                }
            }
        }
        apply_layout_for_window(app, state, &wid);
        reposition_download_toast_if_visible(app, state, &wid);
        reposition_find_bar_if_visible(app, &wid);
        reposition_tab_search_if_visible(app, state, &wid);
        reposition_confirm_dialog_if_visible(app, state, &wid);
    }
    if let Some(dl_win) = app.get_webview_window("downloads") {
        let _ = dl_win.set_theme(Some(win_theme));
        let _ = dl_win.set_background_color(Some(shell_bg));
        #[cfg(target_os = "macos")]
        {
            let dl_tl = dl_win.clone();
            let mode_dl = theme_mode_for_ns.clone();
            let _ = app.run_on_main_thread(move || {
                if let Ok(ns_win) = dl_tl.ns_window() {
                    crate::native::set_window_appearance_native(ns_win, &mode_dl);
                    crate::native::reposition_macos_traffic_lights(
                        ns_win,
                        TRAFFIC_LIGHT_X,
                        TOP_BAR_H,
                    );
                }
            });
        }
    }
    if let Some(perf_win) = app.get_webview_window("performance") {
        let _ = perf_win.set_theme(Some(win_theme));
        let _ = perf_win.set_background_color(Some(base_bg));
        #[cfg(target_os = "macos")]
        {
            let perf_tl = perf_win.clone();
            let mode_perf = theme_mode_for_ns.clone();
            let _ = app.run_on_main_thread(move || {
                if let Ok(ns_win) = perf_tl.ns_window() {
                    crate::native::set_window_appearance_native(ns_win, &mode_perf);
                    crate::native::reposition_macos_traffic_lights(
                        ns_win,
                        TRAFFIC_LIGHT_X,
                        TOP_BAR_H,
                    );
                }
            });
        }
    }
    emit_chrome_state_all_windows(app, state);
    emit_downloads_state(app, state);
    let effective_str = if is_light { "light" } else { "dark" };
    let _ = app.emit(
        "theme-updated",
        json!({ "theme": effective_str, "setting": settings.theme }),
    );
    let payload = build_settings_payload(state);
    emit_to_all_windows_chrome(app, state, "browser-settings", "settings-updated", payload.clone());
    for slot in 0..3 {
        emit_to_all_windows_chrome(
            app,
            state,
            home_slot_base_label(slot),
            "settings-updated",
            payload.clone(),
        );
    }
}

pub fn reset_all_browser_tabs_to_home_in_window(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
) {
    let (old_webviews, old_tab_ids, fresh_id): (Vec<String>, Vec<String>, String) = {
        let mut guard = state.inner.write().unwrap();
        let fresh_id = guard.allocate_tab_id();
        let Some(win) = guard.window_mut(win_id) else {
            return;
        };
        let old_tab_ids: Vec<String> = win.tabs.iter().map(|t| t.id.clone()).collect();
        let created: Vec<String> = win.created_tab_webviews.drain().collect();
        win.tab_lru.clear();
        win.split_groups.clear();
        win.tabs = vec![BrowserTab::new_home(fresh_id.clone())];
        win.active_tab_id = Some(fresh_id.clone());
        (created, old_tab_ids, fresh_id)
    };
    for id in old_webviews {
        clear_webview_frame_cache(&id);
        if let Some(wv) = app.get_webview(&id) {
            pause_webview_media(&wv);
            crate::native::cleanup_webview_native(&wv);
            let _ = wv.close();
        }
    }
    for old_tid in old_tab_ids {
        crate::webext::notify_tab_closed_native(app, old_tid);
    }
    crate::webext::notify_tab_opened_native(app, fresh_id, None, true);
    emit_chrome_state_for_window(app, state, win_id);
    apply_layout_for_window(app, state, win_id);
    state.persist_session_for_window(win_id);
}

pub fn reset_all_browser_tabs_to_home(app: &AppHandle, state: &Arc<AppState>) {
    for wid in state.all_window_ids() {
        reset_all_browser_tabs_to_home_in_window(app, state, &wid);
    }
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
                        if state_for_load.record_history_visit_for_window(
                            &owner_win_id,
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

            {
                let handle = app.handle();
                let about_item = MenuItem::with_id(
                    handle,
                    "menu_about",
                    "About Navigator",
                    true,
                    None::<&str>,
                )?;

                let check_updates_item = MenuItem::with_id(
                    handle,
                    "menu_check_for_updates",
                    "Check for Updates…",
                    true,
                    None::<&str>,
                )?;
                let settings_item = MenuItem::with_id(
                    handle,
                    "menu_settings",
                    "Settings…",
                    true,
                    Some("CmdOrCtrl+,"),
                )?;
                let new_tab_item =
                    MenuItem::with_id(handle, "menu_new_tab", "New Tab", true, Some("CmdOrCtrl+T"))?;
                let new_window_item = MenuItem::with_id(
                    handle,
                    "menu_new_window",
                    "New Window",
                    true,
                    Some("CmdOrCtrl+N"),
                )?;
                let new_private_window_item = MenuItem::with_id(
                    handle,
                    "menu_new_private_window",
                    "New Private Window",
                    true,
                    Some("CmdOrCtrl+Shift+N"),
                )?;
                let reopen_tab_item = MenuItem::with_id(
                    handle,
                    "menu_reopen_closed_tab",
                    "Reopen Closed Tab",
                    true,
                    Some("CmdOrCtrl+Shift+T"),
                )?;
                let close_tab_item = MenuItem::with_id(
                    handle,
                    "menu_close_tab",
                    "Close Tab",
                    true,
                    Some("CmdOrCtrl+W"),
                )?;
                let find_item = MenuItem::with_id(
                    handle,
                    "menu_find_in_page",
                    "Find…",
                    true,
                    Some("CmdOrCtrl+F"),
                )?;
                let find_next_item = MenuItem::with_id(
                    handle,
                    "menu_find_next",
                    "Find Next",
                    true,
                    Some("CmdOrCtrl+G"),
                )?;
                let find_prev_item = MenuItem::with_id(
                    handle,
                    "menu_find_prev",
                    "Find Previous",
                    true,
                    Some("CmdOrCtrl+Shift+G"),
                )?;
                let history_item = MenuItem::with_id(
                    handle,
                    "menu_history",
                    "Show History",
                    true,
                    Some("CmdOrCtrl+Y"),
                )?;
                let bookmarks_item = MenuItem::with_id(
                    handle,
                    "menu_bookmarks",
                    "Show Bookmarks",
                    true,
                    Some("CmdOrCtrl+Alt+B"),
                )?;
                let passwords_item = MenuItem::with_id(
                    handle,
                    "menu_passwords",
                    "Passwords",
                    true,
                    None::<&str>,
                )?;
                let save_page_item = MenuItem::with_id(
                    handle,
                    "menu_save_page",
                    "Save Page As…",
                    true,
                    Some("CmdOrCtrl+S"),
                )?;
                let share_page_item = MenuItem::with_id(
                    handle,
                    "menu_share_page",
                    "Share…",
                    true,
                    None::<&str>,
                )?;
                let print_item = MenuItem::with_id(
                    handle,
                    "menu_print",
                    "Print…",
                    true,
                    Some("CmdOrCtrl+P"),
                )?;
                let view_source_item = MenuItem::with_id(
                    handle,
                    "menu_view_source",
                    "View Page Source",
                    true,
                    Some("CmdOrCtrl+Alt+U"),
                )?;
                let hard_reload_item = MenuItem::with_id(
                    handle,
                    "menu_hard_reload",
                    "Hard Reload (Bypass Cache)",
                    true,
                    Some("CmdOrCtrl+Alt+R"),
                )?;
                let toggle_bookmark_item = MenuItem::with_id(
                    handle,
                    "menu_toggle_bookmark",
                    "Bookmark This Page",
                    true,
                    Some("CmdOrCtrl+D"),
                )?;
                let tab_1_item = MenuItem::with_id(handle, "menu_tab_1", "Select Tab 1", true, Some("CmdOrCtrl+1"))?;
                let tab_2_item = MenuItem::with_id(handle, "menu_tab_2", "Select Tab 2", true, Some("CmdOrCtrl+2"))?;
                let tab_3_item = MenuItem::with_id(handle, "menu_tab_3", "Select Tab 3", true, Some("CmdOrCtrl+3"))?;
                let tab_4_item = MenuItem::with_id(handle, "menu_tab_4", "Select Tab 4", true, Some("CmdOrCtrl+4"))?;
                let tab_5_item = MenuItem::with_id(handle, "menu_tab_5", "Select Tab 5", true, Some("CmdOrCtrl+5"))?;
                let tab_6_item = MenuItem::with_id(handle, "menu_tab_6", "Select Tab 6", true, Some("CmdOrCtrl+6"))?;
                let tab_7_item = MenuItem::with_id(handle, "menu_tab_7", "Select Tab 7", true, Some("CmdOrCtrl+7"))?;
                let tab_8_item = MenuItem::with_id(handle, "menu_tab_8", "Select Tab 8", true, Some("CmdOrCtrl+8"))?;
                let tab_9_item = MenuItem::with_id(handle, "menu_tab_9", "Select Last Tab", true, Some("CmdOrCtrl+9"))?;
                let merge_all_windows_item = MenuItem::with_id(
                    handle,
                    "menu_merge_all_windows",
                    "Merge All Windows",
                    true,
                    None::<&str>,
                )?;
                let close_window_item = MenuItem::with_id(
                    handle,
                    "menu_close_window",
                    "Close Window",
                    true,
                    Some("CmdOrCtrl+Shift+W"),
                )?;
                let reveal_finder_item = MenuItem::with_id(
                    handle,
                    "menu_reveal_finder",
                    "Reveal Data Folder in Finder",
                    true,
                    None::<&str>,
                )?;
                let focus_url_item = MenuItem::with_id(
                    handle,
                    "menu_focus_url",
                    "Focus URL Bar",
                    true,
                    Some("CmdOrCtrl+L"),
                )?;
                let browser_back_item = MenuItem::with_id(
                    handle,
                    "menu_browser_back",
                    "Back",
                    true,
                    Some("CmdOrCtrl+["),
                )?;
                let browser_forward_item = MenuItem::with_id(
                    handle,
                    "menu_browser_forward",
                    "Forward",
                    true,
                    Some("CmdOrCtrl+]"),
                )?;
                let browser_reload_item = MenuItem::with_id(
                    handle,
                    "menu_browser_reload",
                    "Reload Page",
                    true,
                    Some("CmdOrCtrl+R"),
                )?;
                let downloads_item = MenuItem::with_id(
                    handle,
                    "menu_downloads",
                    "Downloads",
                    true,
                    Some("CmdOrCtrl+J"),
                )?;
                let prev_tab_item = MenuItem::with_id(
                    handle,
                    "menu_prev_tab",
                    "Show Previous Tab",
                    true,
                    Some("CmdOrCtrl+Shift+["),
                )?;
                let next_tab_item = MenuItem::with_id(
                    handle,
                    "menu_next_tab",
                    "Show Next Tab",
                    true,
                    Some("CmdOrCtrl+Shift+]"),
                )?;
                let search_tabs_item = MenuItem::with_id(
                    handle,
                    "menu_search_tabs",
                    "Search Tabs…",
                    true,
                    Some("CmdOrCtrl+Shift+A"),
                )?;
                let toggle_bookmarks_bar_item = MenuItem::with_id(
                    handle,
                    "menu_toggle_bookmarks_bar",
                    "Toggle Bookmarks Bar",
                    true,
                    Some("CmdOrCtrl+Shift+B"),
                )?;
                let new_split_tab_item = MenuItem::with_id(
                    handle,
                    "menu_new_split_tab",
                    "New Split Tab",
                    true,
                    Some("Alt+CmdOrCtrl+S"),
                )?;
                let unsplit_tab_item = MenuItem::with_id(
                    handle,
                    "menu_unsplit_tab",
                    "Unsplit Current Tab",
                    true,
                    Some("Alt+Shift+CmdOrCtrl+S"),
                )?;

                #[cfg(target_os = "macos")]
                let quit_item = MenuItem::with_id(
                    handle,
                    "menu_quit",
                    "Quit Navigator",
                    true,
                    Some("CmdOrCtrl+Q"),
                )?;

                #[cfg(target_os = "macos")]
                let app_submenu = Submenu::with_items(
                    handle,
                    "Navigator",
                    true,
                    &[
                        &about_item,
                        &check_updates_item,
                        &PredefinedMenuItem::separator(handle)?,
                        &settings_item,
                        &PredefinedMenuItem::separator(handle)?,
                        &PredefinedMenuItem::services(handle, None)?,
                        &PredefinedMenuItem::separator(handle)?,
                        &PredefinedMenuItem::hide(handle, Some("Hide Navigator"))?,
                        &PredefinedMenuItem::hide_others(handle, None)?,
                        &PredefinedMenuItem::separator(handle)?,
                        &quit_item,
                    ],
                )?;

                let file_submenu = Submenu::with_items(
                    handle,
                    "File",
                    true,
                    &[
                        &new_tab_item,
                        &new_split_tab_item,
                        &unsplit_tab_item,
                        &new_window_item,
                        &new_private_window_item,
                        &reopen_tab_item,
                        &PredefinedMenuItem::separator(handle)?,
                        &save_page_item,
                        &share_page_item,
                        &print_item,
                        &PredefinedMenuItem::separator(handle)?,
                        &reveal_finder_item,
                        #[cfg(not(target_os = "macos"))]
                        &settings_item,
                        &PredefinedMenuItem::separator(handle)?,
                        &close_tab_item,
                        &close_window_item,
                        #[cfg(not(target_os = "macos"))]
                        &PredefinedMenuItem::quit(handle, None)?,
                    ],
                )?;

                let edit_submenu = Submenu::with_items(
                    handle,
                    "Edit",
                    true,
                    &[
                        &PredefinedMenuItem::undo(handle, None)?,
                        &PredefinedMenuItem::redo(handle, None)?,
                        &PredefinedMenuItem::separator(handle)?,
                        &PredefinedMenuItem::cut(handle, None)?,
                        &PredefinedMenuItem::copy(handle, None)?,
                        &PredefinedMenuItem::paste(handle, None)?,
                        &PredefinedMenuItem::select_all(handle, None)?,
                        &PredefinedMenuItem::separator(handle)?,
                        &find_item,
                        &find_next_item,
                        &find_prev_item,
                    ],
                )?;

                let zoom_in_item = MenuItem::with_id(
                    handle,
                    "menu_zoom_in",
                    "Zoom In",
                    true,
                    Some("CmdOrCtrl+="),
                )?;
                let zoom_out_item = MenuItem::with_id(
                    handle,
                    "menu_zoom_out",
                    "Zoom Out",
                    true,
                    Some("CmdOrCtrl+-"),
                )?;
                let zoom_reset_item = MenuItem::with_id(
                    handle,
                    "menu_zoom_reset",
                    "Actual Size",
                    true,
                    Some("CmdOrCtrl+0"),
                )?;
                let reader_mode_item = MenuItem::with_id(
                    handle,
                    "menu_toggle_reader",
                    "Toggle Reader Mode",
                    true,
                    Some("CmdOrCtrl+Shift+R"),
                )?;
                let pip_item = MenuItem::with_id(
                    handle,
                    "menu_toggle_pip",
                    "Picture in Picture",
                    true,
                    Some("CmdOrCtrl+Alt+P"),
                )?;
                let devtools_item = MenuItem::with_id(
                    handle,
                    "menu_open_devtools",
                    "Developer Tools",
                    true,
                    Some("CmdOrCtrl+Alt+I"),
                )?;
                let performance_item = MenuItem::with_id(
                    handle,
                    "menu_performance_monitor",
                    "Performance Monitor",
                    true,
                    Some("CmdOrCtrl+Shift+P"),
                )?;
                let view_submenu = Submenu::with_items(
                    handle,
                    "View",
                    true,
                    &[
                        &toggle_bookmarks_bar_item,
                        &PredefinedMenuItem::separator(handle)?,
                        &zoom_in_item,
                        &zoom_out_item,
                        &zoom_reset_item,
                        &PredefinedMenuItem::separator(handle)?,
                        &reader_mode_item,
                        &pip_item,
                        &view_source_item,
                        &PredefinedMenuItem::separator(handle)?,
                        &devtools_item,
                        &performance_item,
                        #[cfg(target_os = "macos")]
                        &PredefinedMenuItem::separator(handle)?,
                        #[cfg(target_os = "macos")]
                        &PredefinedMenuItem::fullscreen(handle, None)?,
                    ],
                )?;

                let browser_submenu = Submenu::with_items(
                    handle,
                    "Browser",
                    true,
                    &[
                        &focus_url_item,
                        &search_tabs_item,
                        &PredefinedMenuItem::separator(handle)?,
                        &browser_back_item,
                        &browser_forward_item,
                        &browser_reload_item,
                        &hard_reload_item,
                        &PredefinedMenuItem::separator(handle)?,
                        &history_item,
                        &bookmarks_item,
                        &passwords_item,
                        &toggle_bookmark_item,
                        &downloads_item,
                        &PredefinedMenuItem::separator(handle)?,
                        &prev_tab_item,
                        &next_tab_item,
                        &PredefinedMenuItem::separator(handle)?,
                        &tab_1_item,
                        &tab_2_item,
                        &tab_3_item,
                        &tab_4_item,
                        &tab_5_item,
                        &tab_6_item,
                        &tab_7_item,
                        &tab_8_item,
                        &tab_9_item,
                    ],
                )?;

                let ext_empty_placeholder = MenuItem::with_id(
                    handle,
                    "ext_menu_empty",
                    "No Extensions Installed",
                    false,
                    None::<&str>,
                )?;
                let manage_extensions_item = MenuItem::with_id(
                    handle,
                    "menu_manage_extensions",
                    "Manage Extensions…",
                    true,
                    Some("CmdOrCtrl+Alt+E"),
                )?;
                let extensions_submenu = Submenu::with_id_and_items(
                    handle,
                    EXTENSIONS_SUBMENU_ID,
                    "Extensions",
                    true,
                    &[
                        &ext_empty_placeholder,
                        &PredefinedMenuItem::separator(handle)?,
                        &manage_extensions_item,
                    ],
                )?;

                let window_submenu = Submenu::with_id_and_items(
                    handle,
                    WINDOW_SUBMENU_ID,
                    "Window",
                    true,
                    &[
                        &PredefinedMenuItem::minimize(handle, None)?,
                        &PredefinedMenuItem::maximize(handle, None)?,
                        &PredefinedMenuItem::separator(handle)?,
                        &merge_all_windows_item,
                        #[cfg(target_os = "macos")]
                        &PredefinedMenuItem::separator(handle)?,
                        &close_window_item,
                    ],
                )?;

                let menu = Menu::with_items(
                    handle,
                    &[
                        #[cfg(target_os = "macos")]
                        &app_submenu,
                        &file_submenu,
                        &edit_submenu,
                        &view_submenu,
                        &browser_submenu,
                        &extensions_submenu,
                        &window_submenu,
                    ],
                )?;
                app.set_menu(menu)?;
                refresh_native_extensions_menu(handle, &state);

                let menu_state = state.clone();
                app.on_menu_event(move |app_handle, event| {
                    let id = event.id().as_ref();
                    let wid = menu_state.focused_window_id();
                    let (active_tab_id, active_is_home, active_is_web, tab_count, has_window) = {
                        let guard = menu_state.inner.read().unwrap();
                        if let Some(win) = guard.window(&wid) {
                            let active = win.active_tab();
                            (
                                active.map(|t| t.id.clone()),
                                active.map(|t| t.is_home()).unwrap_or(true),
                                active.map(|t| t.is_web()).unwrap_or(false),
                                win.tabs.len(),
                                true,
                            )
                        } else {
                            (None, true, false, 0, false)
                        }
                    };
                    // Chrome shortcuts take over from a fullscreen video (like Safari),
                    // otherwise commands like Focus URL would target an invisible bar.
                    if let Some(tid) = active_tab_id
                        .as_deref()
                        .filter(|id| is_tab_in_element_fullscreen(id))
                        .map(str::to_string)
                    {
                        if let Some(wv) = app_handle.get_webview(&tid) {
                            let _ = wv.eval(
                                "try{document.exitFullscreen&&document.exitFullscreen();document.webkitExitFullscreen&&document.webkitExitFullscreen();}catch(e){}",
                            );
                        }
                        clear_webview_frame_cache(&tid);
                        apply_layout_for_window(app_handle, &menu_state, &wid);
                    }
                    match id {
                        "menu_new_tab" => {
                            if !has_window {
                                let _ = create_browser_window(app_handle, &menu_state, false, None, None, None, false);
                                return;
                            }
                            let _ = create_new_home_tab_in_window(app_handle, &menu_state, &wid);
                            let bar_lbl = win_wv_label(&wid, "browser-bar");
                            if let Some(bar) = app_handle.get_webview(&bar_lbl) {
                                let _ = bar.set_focus();
                            }
                            let _ = app_handle.emit_to(&bar_lbl, "focus-url", ());
                        }
                        "menu_new_window" => {
                            let _ = create_browser_window(app_handle, &menu_state, false, None, None, None, false);
                        }
                        "menu_new_private_window" => {
                            let _ = create_browser_window(app_handle, &menu_state, true, None, None, None, false);
                        }
                        "menu_merge_all_windows" => {
                            if has_window {
                                merge_all_compatible_windows(app_handle, &menu_state, &wid);
                            }
                        }
                        "menu_reopen_closed_tab" => {
                            if has_window {
                                let _ = reopen_closed_tab_in_window(app_handle, &menu_state, &wid);
                            }
                        }
                        "menu_toggle_pip" => {
                            if let Some(tid) = active_tab_id {
                                if active_is_web {
                                    if let Some(sv) = app_handle.get_webview(&tid) {
                                        crate::native::toggle_picture_in_picture_native(&sv);
                                    }
                                }
                            }
                        }
                        "menu_find_in_page" => {
                            if has_window {
                                open_find_bar(app_handle, &menu_state, &wid);
                            }
                        }
                        "menu_find_next" => {
                            let _ = app_handle.emit_to(win_wv_label(&wid, "find-bar"), "find-bar-step", 1);
                        }
                        "menu_find_prev" => {
                            let _ = app_handle.emit_to(win_wv_label(&wid, "find-bar"), "find-bar-step", -1);
                        }
                        "menu_history" => {
                            let target_wid = if has_window {
                                Some(wid.clone())
                            } else {
                                create_browser_window(app_handle, &menu_state, false, None, None, None, false).ok()
                            };
                            if let Some(tw) = target_wid {
                                let _ = open_or_focus_internal_page_in_window(
                                    app_handle,
                                    &menu_state,
                                    &tw,
                                    InternalPage::History,
                                );
                            }
                        }
                        "menu_bookmarks" => {
                            let target_wid = if has_window {
                                Some(wid.clone())
                            } else {
                                create_browser_window(app_handle, &menu_state, false, None, None, None, false).ok()
                            };
                            if let Some(tw) = target_wid {
                                let _ = open_or_focus_internal_page_in_window(
                                    app_handle,
                                    &menu_state,
                                    &tw,
                                    InternalPage::Bookmarks,
                                );
                            }
                        }
                        "menu_toggle_bookmark" => {
                            if has_window {
                                let _ = open_bookmark_popover_for_tab(
                                    app_handle,
                                    &menu_state,
                                    &wid,
                                    None,
                                    None,
                                );
                            }
                        }
                        "menu_search_tabs" => {
                            if has_window {
                                show_tab_search_popover(app_handle, &menu_state, &wid);
                            }
                        }
                        "menu_toggle_bookmarks_bar" => {
                            let _ = toggle_bookmarks_bar(app_handle, &menu_state);
                        }
                        "menu_new_split_tab" => {
                            if has_window {
                                let _ = split_with_new_tab_in_window(app_handle, &menu_state, &wid);
                            }
                        }
                        "menu_unsplit_tab" => {
                            if has_window {
                                if let Some(tid) = active_tab_id.as_deref() {
                                    let _ = unsplit_tab_in_window(app_handle, &menu_state, &wid, tid, false);
                                }
                            }
                        }
                        "menu_tab_1" => { let _ = select_tab_by_shortcut_index_in_window(app_handle, &menu_state, &wid, 1); }
                        "menu_tab_2" => { let _ = select_tab_by_shortcut_index_in_window(app_handle, &menu_state, &wid, 2); }
                        "menu_tab_3" => { let _ = select_tab_by_shortcut_index_in_window(app_handle, &menu_state, &wid, 3); }
                        "menu_tab_4" => { let _ = select_tab_by_shortcut_index_in_window(app_handle, &menu_state, &wid, 4); }
                        "menu_tab_5" => { let _ = select_tab_by_shortcut_index_in_window(app_handle, &menu_state, &wid, 5); }
                        "menu_tab_6" => { let _ = select_tab_by_shortcut_index_in_window(app_handle, &menu_state, &wid, 6); }
                        "menu_tab_7" => { let _ = select_tab_by_shortcut_index_in_window(app_handle, &menu_state, &wid, 7); }
                        "menu_tab_8" => { let _ = select_tab_by_shortcut_index_in_window(app_handle, &menu_state, &wid, 8); }
                        "menu_tab_9" => { let _ = select_tab_by_shortcut_index_in_window(app_handle, &menu_state, &wid, 9); }
                        "menu_close_tab" => {
                            for sec in ["downloads", "settings", "performance", "about"] {
                                if let Some(sec_win) = app_handle.get_webview_window(sec) {
                                    if sec_win.is_focused().unwrap_or(false) {
                                        let _ = sec_win.hide();
                                        return;
                                    }
                                }
                            }
                            if tab_count > 1 {
                                if let Some(tid) = active_tab_id {
                                    let _ = close_tab_by_id(app_handle, &menu_state, &tid);
                                }
                                return;
                            }
                            if !active_is_home {
                                let _ = reset_active_tab_to_home_in_window(app_handle, &menu_state, &wid);
                                return;
                            }
                            if let Some(win) = app_handle.get_window(&wid) {
                                let _ = win.close();
                            }
                        }
                        "menu_close_window" => {
                            for sec in ["downloads", "settings", "performance", "about"] {
                                if let Some(sec_win) = app_handle.get_webview_window(sec) {
                                    if sec_win.is_focused().unwrap_or(false) {
                                        let _ = sec_win.hide();
                                        return;
                                    }
                                }
                            }
                            if let Some(win) = app_handle.get_window(&wid) {
                                let _ = win.close();
                            }
                        }
                        "menu_prev_tab" => {
                            let _ = cycle_tab_in_window(app_handle, &menu_state, &wid, -1);
                        }
                        "menu_next_tab" => {
                            let _ = cycle_tab_in_window(app_handle, &menu_state, &wid, 1);
                        }
                        "menu_focus_url" => {
                            let bar_lbl = win_wv_label(&wid, "browser-bar");
                            if let Some(bar) = app_handle.get_webview(&bar_lbl) {
                                let _ = bar.set_focus();
                            }
                            let _ = app_handle.emit_to(&bar_lbl, "focus-url", ());
                        }
                        "menu_browser_back" => {
                            if active_is_web {
                                if let Some(tid) = active_tab_id {
                                    if let Some(sv) = app_handle.get_webview(&tid) {
                                        crate::native::go_back_webview_native(&sv);
                                    }
                                }
                            }
                        }
                        "menu_browser_forward" => {
                            if active_is_web {
                                if let Some(tid) = active_tab_id {
                                    if let Some(sv) = app_handle.get_webview(&tid) {
                                        crate::native::go_forward_webview_native(&sv);
                                    }
                                }
                            }
                        }
                        "menu_browser_reload" => {
                            if active_is_web {
                                if let Some(tid) = active_tab_id {
                                    let _ = reload_tab_by_id(app_handle, &menu_state, &tid);
                                }
                            }
                        }
                        "menu_downloads" => {
                            hide_download_toast_now(app_handle, &wid);
                            let _ = open_or_focus_downloads_window(app_handle, &menu_state);
                        }
                        "menu_settings" => {
                            let target_wid = if has_window {
                                Some(wid.clone())
                            } else {
                                create_browser_window(app_handle, &menu_state, false, None, None, None, false).ok()
                            };
                            if let Some(tw) = target_wid {
                                let _ = open_or_focus_internal_page_in_window(
                                    app_handle,
                                    &menu_state,
                                    &tw,
                                    InternalPage::Settings,
                                );
                            }
                        }
                        "menu_manage_extensions" => {
                            let target_wid = if has_window {
                                Some(wid.clone())
                            } else {
                                create_browser_window(app_handle, &menu_state, false, None, None, None, false).ok()
                            };
                            if let Some(tw) = target_wid {
                                let _ = open_or_focus_internal_page_in_window(
                                    app_handle,
                                    &menu_state,
                                    &tw,
                                    InternalPage::Extensions,
                                );
                            }
                        }
                        "menu_zoom_in" => {
                            let _ = step_active_tab_zoom_in_window(app_handle, &menu_state, &wid, 1);
                        }
                        "menu_zoom_out" => {
                            let _ = step_active_tab_zoom_in_window(app_handle, &menu_state, &wid, -1);
                        }
                        "menu_zoom_reset" => {
                            let _ = reset_active_tab_zoom_in_window(app_handle, &menu_state, &wid);
                        }
                        "menu_toggle_reader" => {
                            let app_c = app_handle.clone();
                            let state_c = menu_state.clone();
                            let wid_c = wid.clone();
                            tauri::async_runtime::spawn(async move {
                                let _ = toggle_reader_mode_in_window(&app_c, &state_c, &wid_c).await;
                            });
                        }
                        "menu_open_devtools" => {
                            open_devtools_in_window(app_handle, &menu_state, &wid);
                        }
                        "menu_passwords" => {
                            let target_wid = if has_window {
                                Some(wid.clone())
                            } else {
                                create_browser_window(app_handle, &menu_state, false, None, None, None, false).ok()
                            };
                            if let Some(tw) = target_wid {
                                let _ = open_or_focus_internal_page_in_window(
                                    app_handle,
                                    &menu_state,
                                    &tw,
                                    InternalPage::Passwords,
                                );
                            }
                        }
                        "menu_quit" => {
                            #[cfg(target_os = "macos")]
                            set_suppress_auto_exit_on_last_window_close(false);
                            if !should_bypass_quit_confirm() {
                                let (total_web_tabs, web_windows) = count_open_web_tabs(&menu_state);
                                if total_web_tabs > 1 {
                                    let pref = if has_window { Some(wid.as_str()) } else { None };
                                    if show_close_tabs_confirm_dialog(
                                        app_handle,
                                        &menu_state,
                                        pref,
                                        total_web_tabs,
                                        web_windows,
                                        true,
                                    ) {
                                        return;
                                    }
                                    if !crate::native::confirm_close_tabs_native(
                                        total_web_tabs,
                                        web_windows,
                                        true,
                                    ) {
                                        return;
                                    }
                                }
                            }
                            if has_window {
                                menu_state.persist_session_for_window(&wid);
                            }
                            set_bypass_quit_confirm(true);
                            app_handle.exit(0);
                        }
                        "menu_about" => {
                            let _ = open_or_focus_about_window(app_handle, &menu_state, false);
                        }
                        "menu_check_for_updates" => {
                            let _ = open_or_focus_about_window(app_handle, &menu_state, true);
                        }
                        "menu_print" => {
                            if let Some(tid) = active_tab_id.as_deref() {
                                let is_pdf = menu_state
                                    .inner
                                    .read()
                                    .unwrap()
                                    .tab_by_id(tid)
                                    .is_some_and(|t| is_tab_pdf_viewer_target(&t.id, &t.url));
                                if is_pdf {
                                    let _ = crate::native::native_pdf_print(app_handle, &wid);
                                } else if let Some(sv) = app_handle.get_webview(tid) {
                                    let _ = sv.eval("window.print();");
                                }
                            }
                        }
                        "menu_save_page" => {
                            if let Some(tid) = active_tab_id.clone() {
                                let is_pdf = menu_state
                                    .inner
                                    .read()
                                    .unwrap()
                                    .tab_by_id(&tid)
                                    .is_some_and(|t| is_tab_pdf_viewer_target(&t.id, &t.url));
                                let app_c = app_handle.clone();
                                let state_c = menu_state.clone();
                                let wid_c = wid.clone();
                                tauri::async_runtime::spawn(async move {
                                    if is_pdf {
                                        if let Ok(res) = crate::commands::save_active_pdf_copy_inner(
                                            &app_c, &state_c, &wid_c,
                                        )
                                        .await
                                        {
                                            if !res
                                                .get("canceled")
                                                .and_then(|v| v.as_bool())
                                                .unwrap_or(true)
                                            {
                                                let _ = app_c.emit_to(
                                                    win_wv_label(&wid_c, "pdf-viewer-bar"),
                                                    "pdf-viewer-toast",
                                                    json!({ "msg": "Saved copy" }),
                                                );
                                            }
                                        }
                                    } else {
                                        let _ = save_active_page_as(&app_c, &state_c, &tid).await;
                                    }
                                });
                            }
                        }
                        "menu_share_page" => {
                            let active_web = {
                                let guard = menu_state.inner.read().unwrap();
                                guard
                                    .window(&wid)
                                    .and_then(|w| w.active_tab())
                                    .filter(|t| t.is_web())
                                    .map(|t| (t.url.clone(), t.title.clone()))
                            };
                            if let Some((url, title)) = active_web {
                                if let Some(bar_wv) =
                                    app_handle.get_webview(&win_wv_label(&wid, "browser-bar"))
                                {
                                    crate::native::show_share_sheet_native(
                                        &bar_wv,
                                        url,
                                        Some(title),
                                        None,
                                        None,
                                    );
                                }
                            }
                        }
                        "menu_view_source" => {
                            if let Some(tid) = active_tab_id.clone() {
                                if active_is_web {
                                    let app_c = app_handle.clone();
                                    let state_c = menu_state.clone();
                                    let wid_c = wid.clone();
                                    tauri::async_runtime::spawn(async move {
                                        let _ = open_view_source_for_tab(
                                            &app_c, &state_c, &wid_c, &tid,
                                        )
                                        .await;
                                    });
                                }
                            }
                        }
                        "menu_hard_reload" => {
                            if let Some(tid) = active_tab_id.as_deref() {
                                let _ = hard_reload_tab_by_id(app_handle, &menu_state, tid);
                            }
                        }
                        "menu_performance_monitor" => {
                            let _ = open_or_focus_performance_window(app_handle);
                        }
                        "menu_reveal_finder" => {
                            let _ = reveal_path_in_file_manager(&menu_state.data_dir);
                        }
                        other if other.starts_with("ext_menu_item:") => {
                            let ext_id = other.trim_start_matches("ext_menu_item:").to_string();
                            if !ext_id.is_empty() {
                                let _ = crate::webext::open_extension_popup_native(
                                    app_handle, ext_id, None,
                                );
                            }
                        }
                        _ => {}
                    }
                });
            }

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
                let (perms, https_only, cb_on, cb_allow) = {
                    let g = state.inner.read().unwrap();
                    (
                        g.browser_settings.permissions.clone(),
                        g.browser_settings.https_only_mode,
                        g.browser_settings.content_blocker_enabled,
                        g.browser_settings.content_blocker_allowlist.clone(),
                    )
                };
                crate::native::set_site_permission_defaults(
                    perms.camera == "ask",
                    perms.microphone == "ask",
                    perms.location == "ask",
                    perms.notifications == "ask",
                );
                crate::native::set_https_only_mode_native(https_only);
                crate::native::sync_content_blocker_native(
                    app.handle(),
                    cb_on,
                    cb_allow,
                    Vec::new(),
                );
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
            commands::chrome_clear_history,
            commands::chrome_get_bookmarks,
            commands::chrome_add_bookmark,
            commands::chrome_update_bookmark,
            commands::chrome_remove_bookmark,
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
