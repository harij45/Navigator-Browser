use crate::*;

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
    let available_updates: Vec<crate::webext::ExtensionUpdateCandidate> = state
        .extension_updates
        .lock()
        .unwrap()
        .values()
        .cloned()
        .collect();
    json!({
        "enabled": enabled,
        "extensions": records,
        "runtime": runtime,
        "menuItems": menu_items,
        "diagnostics": diagnostics,
        "availableUpdates": available_updates,
    })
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
    crate::native::set_autoplay_policy_native(&settings.permissions.autoplay);
    crate::native::set_strip_tracking_params_native(settings.strip_tracking_params);
    crate::native::set_https_only_mode_native(settings.https_only_mode);
    crate::safebrowsing::set_enabled(settings.safe_browsing_enabled);
    crate::native::sync_content_blocker_lists_native(
        app,
        settings.content_blocker_enabled,
        settings.content_blocker_allowlist.clone(),
        settings.filter_lists.ads_and_trackers,
        settings.filter_lists.cookie_annoyances,
        settings.filter_lists.custom_rules.clone(),
        state.data_dir.clone(),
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
                        if is_tab_in_element_fullscreen(&tid) {
                            crate::native::style_webview_card(&twv, 0.0, 0.0);
                        } else {
                            crate::native::style_webview_card(&twv, radius, alpha);
                        }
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

