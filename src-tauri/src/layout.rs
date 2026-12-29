use crate::*;

pub(crate) fn webview_frames_map() -> &'static std::sync::Mutex<HashMap<String, (bool, i32, i32, i32, i32)>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<HashMap<String, (bool, i32, i32, i32, i32)>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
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

pub(crate) fn parked_back_webviews() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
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
                } else if is_tab_in_element_fullscreen(&p.tab_id) {
                    crate::native::style_webview_card(&wv, 0.0, 0.0);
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
            } else if is_tab_in_element_fullscreen(&pane.tab_id) {
                set_webview_frame(&wv, cursor_x, card_y, pane_w, card_h);
                crate::native::style_webview_card(&wv, 0.0, 0.0);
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
