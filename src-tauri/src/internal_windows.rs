use crate::*;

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
            .inner_size(500.0, 274.0)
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
        crate::native::configure_macos_traffic_lights(ns_win, 16.0, 38.0);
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

