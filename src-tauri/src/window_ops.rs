use crate::*;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LaunchOptions {
    pub is_private: bool,
    pub new_window: bool,
    pub initial_url: Option<String>,
    pub window_x: Option<f64>,
    pub window_y: Option<f64>,
}

pub(crate) fn is_valid_launch_url(candidate: &str) -> bool {
    InternalPage::from_url(candidate).is_some()
        || Url::parse(candidate)
            .map(|u| matches!(u.scheme(), "http" | "https"))
            .unwrap_or(false)
}

pub(crate) fn parse_finite_coord(raw: &str) -> Option<f64> {
    let parsed = raw.trim().parse::<f64>().ok()?;
    if parsed.is_finite() && (-16000.0..=16000.0).contains(&parsed) {
        Some(parsed)
    } else {
        None
    }
}

pub fn parse_launch_options<I, S>(args: I) -> LaunchOptions
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut opts = LaunchOptions::default();
    let mut iter = args.into_iter().skip(1);
    while let Some(arg) = iter.next() {
        let s = arg.as_ref().trim();
        if s == "--private" || s == "--incognito" {
            opts.is_private = true;
        } else if s == "--new-window" {
            opts.new_window = true;
        } else if s == "--url" {
            if let Some(next) = iter.next() {
                let candidate = next.as_ref().trim();
                if is_valid_launch_url(candidate) {
                    opts.initial_url = Some(candidate.to_string());
                }
            }
        } else if let Some(rest) = s.strip_prefix("--url=") {
            let candidate = rest.trim();
            if is_valid_launch_url(candidate) {
                opts.initial_url = Some(candidate.to_string());
            }
        } else if s == "--x" {
            if let Some(next) = iter.next() {
                opts.window_x = parse_finite_coord(next.as_ref());
            }
        } else if let Some(rest) = s.strip_prefix("--x=") {
            opts.window_x = parse_finite_coord(rest);
        } else if s == "--y" {
            if let Some(next) = iter.next() {
                opts.window_y = parse_finite_coord(next.as_ref());
            }
        } else if let Some(rest) = s.strip_prefix("--y=") {
            opts.window_y = parse_finite_coord(rest);
        }
    }
    opts
}

static LAST_MERGE_HIGHLIGHT_WIN: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

#[derive(Default)]
pub(crate) struct WindowDragMergeTracker {
    source_win: Option<String>,
    target_win: Option<String>,
    insert_index: usize,
    gen: u64,
    watcher_running: bool,
}

static WINDOW_DRAG_MERGE: std::sync::Mutex<WindowDragMergeTracker> =
    std::sync::Mutex::new(WindowDragMergeTracker {
        source_win: None,
        target_win: None,
        insert_index: 0,
        gen: 0,
        watcher_running: false,
    });

pub(crate) fn clear_tab_drop_highlight(app: &AppHandle) {
    let prev = LAST_MERGE_HIGHLIGHT_WIN.lock().unwrap().take();
    if let Some(wid) = prev {
        let _ = app.emit_to(
            win_wv_label(&wid, "browser-bar"),
            "tab-merge-highlight",
            json!({ "active": false, "windowId": wid }),
        );
    }
}

pub(crate) fn find_tab_drop_target(
    app: &AppHandle,
    state: &AppState,
    source_win_id: &str,
    screen_x: f64,
    screen_y: f64,
    emit_highlight: bool,
) -> Option<(String, usize)> {
    if !screen_x.is_finite() || !screen_y.is_finite() {
        if emit_highlight {
            clear_tab_drop_highlight(app);
        }
        return None;
    }

    let candidates: Vec<(String, usize, bool, bool)> = {
        let guard = state.inner.read().unwrap();
        let src_priv = guard
            .window(source_win_id)
            .map(|w| w.is_private)
            .unwrap_or(false);
        guard
            .window_order
            .iter()
            .rev()
            .filter(|wid| wid.as_str() != source_win_id)
            .filter_map(|wid| {
                guard
                    .window(wid)
                    .filter(|w| w.is_private == src_priv)
                    .map(|w| {
                        let has_site_nav = w.active_tab().is_some_and(|t| t.is_web());
                        (wid.clone(), w.tabs.len(), has_site_nav, w.is_private)
                    })
            })
            .collect()
    };

    let mut matched: Option<(String, usize)> = None;
    for (wid, tab_count, has_site_nav, is_private) in candidates {
        let Some(win) = app.get_window(&wid) else {
            continue;
        };
        if win.is_minimized().unwrap_or(false) || !win.is_visible().unwrap_or(true) {
            continue;
        }
        let Ok(pos_phys) = win.outer_position() else {
            continue;
        };
        let Ok(size_phys) = win.outer_size() else {
            continue;
        };
        let scale = win.scale_factor().unwrap_or(1.0);
        let pos: LogicalPosition<f64> = pos_phys.to_logical(scale);
        let size: LogicalSize<f64> = size_phys.to_logical(scale);

        // Restrict merge hit-testing strictly to the target window's tab strip area.
        let left_inset = if has_site_nav { 204.0 } else { 114.0 };
        let right_inset = if is_private { 154.0 } else { 74.0 };
        let strip_left = pos.x + left_inset;
        let strip_right = (pos.x + size.width - right_inset).max(strip_left + 80.0);
        let strip_top = pos.y + 5.0;
        let strip_bottom = pos.y + TOP_BAR_H - 5.0;

        let in_x = screen_x >= strip_left && screen_x <= strip_right;
        let in_y = screen_y >= strip_top && screen_y <= strip_bottom;
        if in_x && in_y {
            let strip_w = (strip_right - strip_left).max(80.0);
            let ratio = ((screen_x - strip_left) / strip_w).clamp(0.0, 1.0);
            let insert_idx = ((ratio * (tab_count as f64)).round() as usize).min(tab_count);
            matched = Some((wid, insert_idx));
            break;
        }
    }

    if emit_highlight {
        let mut last = LAST_MERGE_HIGHLIGHT_WIN.lock().unwrap();
        let next_wid = matched.as_ref().map(|(w, _)| w.clone());
        if *last != next_wid {
            if let Some(prev) = last.take() {
                let _ = app.emit_to(
                    win_wv_label(&prev, "browser-bar"),
                    "tab-merge-highlight",
                    json!({ "active": false, "windowId": prev }),
                );
            }
            *last = next_wid;
        }
        if let Some((ref target_wid, insert_idx)) = matched {
            if target_wid.as_str() != source_win_id {
                let _ = app.emit_to(
                    win_wv_label(target_wid, "browser-bar"),
                    "tab-merge-highlight",
                    json!({
                        "active": true,
                        "windowId": target_wid,
                        "insertIndex": insert_idx
                    }),
                );
            }
        }
    }

    matched
}

pub(crate) fn merge_tab_into_window(
    app: &AppHandle,
    state: &Arc<AppState>,
    source_win_id: &str,
    tab_id: &str,
    target_win_id: &str,
    insert_index: Option<usize>,
) -> Result<ChromeStateSnapshot, String> {
    clear_tab_drop_highlight(app);
    if source_win_id == target_win_id {
        return Ok(state.snapshot_for_window(source_win_id));
    }

    let (moved_tab, source_now_empty, source_was_active, source_next_web, new_tab_id) = {
        let mut guard = state.inner.write().unwrap();
        let (src_priv, dst_priv) = match (guard.window(source_win_id), guard.window(target_win_id)) {
            (Some(s), Some(t)) => (s.is_private, t.is_private),
            _ => return Err("Window not found.".to_string()),
        };
        if src_priv != dst_priv {
            return Err("Cannot merge tabs between normal and private windows.".to_string());
        }
        let fresh_id = guard.allocate_tab_id();
        let (mut removed, was_active, src_empty, src_next_web) = {
            let src = guard.window_mut(source_win_id).unwrap();
            if !src.tabs.iter().any(|t| t.id == tab_id) {
                return Err("Tab not found.".to_string());
            }
            src.remove_tab_from_split(tab_id);
            let Some(pos) = src.tabs.iter().position(|t| t.id == tab_id) else {
                return Err("Tab not found.".to_string());
            };
            let was_act = src.active_tab_id.as_deref() == Some(tab_id);
            let rem = src.tabs.remove(pos);
            src.created_tab_webviews.remove(&rem.id);
            src.tab_lru.retain(|id| id != &rem.id);
            let empty = src.tabs.is_empty();
            let next_web = if !empty && was_act {
                let next_idx = pos.min(src.tabs.len() - 1);
                src.active_tab_id = Some(src.tabs[next_idx].id.clone());
                src.active_tab()
                    .filter(|t| t.is_web())
                    .map(|t| (t.id.clone(), t.url.clone()))
            } else {
                None
            };
            (rem, was_act, empty, next_web)
        };

        let old_id = removed.id.clone();
        removed.id = fresh_id.clone();
        removed.audible = false;
        if removed.is_web() {
            removed.loading = true;
            removed.progress = 0.08;
        }
        let target = guard.window_mut(target_win_id).unwrap();
        let idx = insert_index.unwrap_or(target.tabs.len()).min(target.tabs.len());
        target.tabs.insert(idx, removed.clone());
        target.active_tab_id = Some(fresh_id.clone());
        guard.focused_window_id = target_win_id.to_string();
        ((old_id, removed), src_empty, was_active, src_next_web, fresh_id)
    };

    let (old_tab_id, tab_data) = moved_tab;
    hide_menu_popover_now(app, source_win_id);
    hide_omnibox_popover_now(app, source_win_id);
    hide_tab_popover_now(app, source_win_id);
    if source_was_active {
        hide_find_bar_now(app, state, source_win_id);
    }
    clear_webview_frame_cache(&old_tab_id);
    crate::webext::notify_tab_closed_native(app, old_tab_id.clone());
    if let Some(wv) = app.get_webview(&old_tab_id) {
        pause_webview_media(&wv);
        crate::native::cleanup_webview_native(&wv);
        let _ = wv.close();
    }

    if let Some(page) = tab_data.internal_page() {
        let _ = ensure_internal_webview(app, state, target_win_id, page);
    } else if tab_data.is_web() {
        let _ = ensure_tab_webview(app, state, &new_tab_id, &tab_data.url, true);
        if tab_data.muted {
            if let Some(wv) = app.get_webview(&new_tab_id) {
                apply_tab_muted_to_webview(&wv, true);
            }
        }
    } else {
        crate::webext::notify_tab_opened_native(app, new_tab_id.clone(), None, true);
    }

    hide_menu_popover_now(app, target_win_id);
    hide_omnibox_popover_now(app, target_win_id);
    hide_find_bar_now(app, state, target_win_id);
    state.persist_session_for_window(target_win_id);
    let target_snap = state.snapshot_for_window(target_win_id);
    emit_chrome_state_snapshot_for_window(app, state, target_win_id, &target_snap);
    apply_layout_for_window(app, state, target_win_id);
    refresh_tab_popover_size_if_visible(app, state, target_win_id);
    if let Some(tw) = app.get_window(target_win_id) {
        let _ = tw.unminimize();
        let _ = tw.show();
        let _ = tw.set_focus();
    }

    if source_now_empty {
        if let Some(sw) = app.get_window(source_win_id) {
            let _ = sw.close();
        }
        return Ok(target_snap);
    }

    if let Some((next_id, url)) = source_next_web {
        let _ = ensure_tab_webview(app, state, &next_id, &url, true);
    }
    state.persist_session_for_window(source_win_id);
    let source_snap = state.snapshot_for_window(source_win_id);
    emit_chrome_state_snapshot_for_window(app, state, source_win_id, &source_snap);
    apply_layout_for_window(app, state, source_win_id);
    refresh_tab_popover_size_if_visible(app, state, source_win_id);
    Ok(source_snap)
}

pub(crate) fn merge_all_compatible_windows(app: &AppHandle, state: &Arc<AppState>, target_win_id: &str) {
    let source_tabs: Vec<(String, Vec<String>)> = {
        let guard = state.inner.read().unwrap();
        let Some(target) = guard.window(target_win_id) else {
            return;
        };
        let is_priv = target.is_private;
        guard
            .window_order
            .iter()
            .filter(|wid| wid.as_str() != target_win_id)
            .filter_map(|wid| {
                guard
                    .window(wid)
                    .filter(|w| w.is_private == is_priv)
                    .map(|w| (wid.clone(), w.tabs.iter().map(|t| t.id.clone()).collect()))
            })
            .collect()
    };
    for (src_wid, tab_ids) in source_tabs {
        for tid in tab_ids {
            let _ = merge_tab_into_window(app, state, &src_wid, &tid, target_win_id, None);
        }
    }
}

pub(crate) fn handle_single_tab_window_moved(app: &AppHandle, state: &Arc<AppState>, win_id: &str) {
    let eligible = {
        let guard = state.inner.read().unwrap();
        guard.window(win_id).is_some_and(|w| {
            w.tabs.len() == 1 && guard.compatible_window_count(w.is_private) > 1
        })
    };
    if !eligible {
        return;
    }
    let Some((mx, my, buttons)) = crate::native::current_mouse_screen_pos_and_buttons_on_main() else {
        return;
    };
    if (buttons & 1) == 0 {
        return;
    }

    let target_opt = find_tab_drop_target(app, state, win_id, mx, my, true);
    let should_spawn = {
        let mut tr = WINDOW_DRAG_MERGE.lock().unwrap();
        tr.gen = tr.gen.wrapping_add(1);
        match target_opt {
            Some((target_wid, insert_idx)) => {
                tr.source_win = Some(win_id.to_string());
                tr.target_win = Some(target_wid);
                tr.insert_index = insert_idx;
                if !tr.watcher_running {
                    tr.watcher_running = true;
                    true
                } else {
                    false
                }
            }
            None => {
                if tr.source_win.as_deref() == Some(win_id) {
                    tr.source_win = None;
                    tr.target_win = None;
                }
                false
            }
        }
    };

    if should_spawn {
        let app_c = app.clone();
        let state_c = state.clone();
        tauri::async_runtime::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(35)).await;
                let rx = crate::native::current_mouse_screen_pos_and_buttons_native(&app_c);
                let mouse_opt = tokio::time::timeout(std::time::Duration::from_millis(120), rx)
                    .await
                    .ok()
                    .and_then(|r| r.ok())
                    .flatten();
                let left_down = mouse_opt.map(|(_, _, b)| (b & 1) != 0).unwrap_or(false);
                if left_down {
                    let has_target = WINDOW_DRAG_MERGE.lock().unwrap().target_win.is_some();
                    if !has_target {
                        WINDOW_DRAG_MERGE.lock().unwrap().watcher_running = false;
                        break;
                    }
                    continue;
                }
                let pending = {
                    let mut tr = WINDOW_DRAG_MERGE.lock().unwrap();
                    tr.watcher_running = false;
                    let src = tr.source_win.take();
                    let dst = tr.target_win.take();
                    let idx = tr.insert_index;
                    src.zip(dst).map(|(s, d)| (s, d, idx))
                };
                if let Some((src_wid, dst_wid, idx)) = pending {
                    let release_pos = mouse_opt.map(|(x, y, _)| (x, y));
                    let app_main = app_c.clone();
                    let state_main = state_c.clone();
                    let _ = app_c.run_on_main_thread(move || {
                        clear_tab_drop_highlight(&app_main);
                        let (final_dst, final_idx) = match release_pos {
                            Some((rx, ry)) => {
                                match find_tab_drop_target(&app_main, &state_main, &src_wid, rx, ry, false) {
                                    Some((w, i)) => (w, i),
                                    None => return,
                                }
                            }
                            None => (dst_wid, idx),
                        };
                        let sole_tab = {
                            let guard = state_main.inner.read().unwrap();
                            guard
                                .window(&src_wid)
                                .filter(|w| w.tabs.len() == 1)
                                .map(|w| w.tabs[0].id.clone())
                        };
                        if let Some(tid) = sole_tab {
                            let _ = merge_tab_into_window(
                                &app_main,
                                &state_main,
                                &src_wid,
                                &tid,
                                &final_dst,
                                Some(final_idx),
                            );
                        }
                    });
                }
                break;
            }
        });
    }
}

pub(crate) fn handle_window_fullscreen_event(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    kind: crate::native::FullscreenEventKind,
) {
    use crate::native::FullscreenEventKind;

    let (focused, active_tab_id, active_is_home, active_internal, is_split, created) = {
        let guard = state.inner.read().unwrap();
        let Some(win) = guard.window(win_id) else {
            return;
        };
        let active = win.active_tab();
        (
            win.window_focused,
            active.map(|t| t.id.clone()),
            active.map(|t| t.is_home()).unwrap_or(true),
            active.and_then(|t| t.internal_page()),
            win.active_split_group().is_some(),
            win.created_tab_webviews.iter().cloned().collect::<Vec<_>>(),
        )
    };

    let active_content_label = if let Some(page) = active_internal {
        Some(win_wv_label(win_id, page.webview_label()))
    } else if active_is_home {
        Some(win_wv_label(win_id, "browser-home"))
    } else {
        active_tab_id
    };

    let (is_fs, transitioning) = match kind {
        FullscreenEventKind::WillEnter => (true, true),
        FullscreenEventKind::DidEnter => (true, false),
        FullscreenEventKind::WillExit => (false, true),
        FullscreenEventKind::DidExit => (false, false),
    };

    if transitioning {
        hide_tab_popover_now(app, win_id);
        hide_tab_hover_card_now(app, win_id);
        hide_menu_popover_now(app, win_id);
        hide_omnibox_popover_now(app, win_id);
        hide_site_info_popover_now(app, win_id);
        hide_bookmark_popover_now(app, win_id);
        hide_permission_popover_now(app, win_id);
    }

    let _ = app.emit_to(
        win_wv_label(win_id, "browser-bar"),
        "window-fullscreen",
        json!({
            "fullscreen": is_fs,
            "transitioning": transitioning,
            "windowId": win_id
        }),
    );

    match kind {
        FullscreenEventKind::WillEnter => {
            if !is_split {
                if let Some(ref lbl) = active_content_label {
                    if let Some(wv) = app.get_webview(lbl) {
                        crate::native::animate_webview_card_appearance(&wv, 0.0, 0.0, 0.30);
                    }
                }
                // Expand content edge-to-edge right as the fullscreen zoom begins so AppKit's
                // native NSAutoresizingMask scales it at 120Hz with zero jump at the end.
                if let Some(window) = app.get_window(win_id) {
                    if let Ok(phys_size) = window.inner_size() {
                        let scale = window.scale_factor().unwrap_or(1.0);
                        let logical: LogicalSize<f64> = phys_size.to_logical(scale);
                        let w = logical.width.max(480.0);
                        let h = logical.height.max(360.0);
                        if let Some(ref lbl) = active_content_label {
                            if let Some(wv) = app.get_webview(lbl) {
                                set_webview_frame(&wv, 0.0, TOP_BAR_H, w, (h - TOP_BAR_H).max(120.0));
                            }
                        }
                    }
                }
            }
        }
        FullscreenEventKind::DidEnter => {
            // Ensure all content webviews in this window have fullscreen-clean card appearance.
            if let Some(home) = app.get_webview(&win_wv_label(win_id, "browser-home")) {
                crate::native::style_webview_card(&home, 0.0, 0.0);
            }
            for page in InternalPage::ALL {
                if let Some(iv) = app.get_webview(&win_wv_label(win_id, page.webview_label())) {
                    crate::native::style_webview_card(&iv, 0.0, 0.0);
                }
            }
            for tid in &created {
                if let Some(sv) = app.get_webview(tid) {
                    crate::native::style_webview_card(&sv, 0.0, 0.0);
                }
            }
            clear_window_frame_cache(state, win_id);
            apply_layout_for_window(app, state, win_id);
            reposition_download_toast_if_visible(app, state, win_id);
            reposition_find_bar_if_visible(app, win_id);
            reposition_tab_search_if_visible(app, state, win_id);
        }
        FullscreenEventKind::WillExit => {
            let alpha = if focused { 0.10 } else { 0.05 };
            if let Some(ref lbl) = active_content_label {
                if let Some(wv) = app.get_webview(lbl) {
                    crate::native::animate_webview_card_appearance(&wv, CARD_RADIUS, alpha, 0.30);
                }
            }
        }
        FullscreenEventKind::DidExit => {
            let alpha = if focused { 0.10 } else { 0.05 };
            if let Some(home) = app.get_webview(&win_wv_label(win_id, "browser-home")) {
                crate::native::style_webview_card(&home, CARD_RADIUS, alpha);
            }
            for page in InternalPage::ALL {
                if let Some(iv) = app.get_webview(&win_wv_label(win_id, page.webview_label())) {
                    crate::native::style_webview_card(&iv, CARD_RADIUS, alpha);
                }
            }
            for tid in &created {
                if is_tab_in_element_fullscreen(tid) {
                    continue;
                }
                if let Some(sv) = app.get_webview(tid) {
                    crate::native::style_webview_card(&sv, CARD_RADIUS, alpha);
                }
            }
            clear_window_frame_cache(state, win_id);
            apply_layout_for_window(app, state, win_id);
            reposition_download_toast_if_visible(app, state, win_id);
            reposition_find_bar_if_visible(app, win_id);
            reposition_tab_search_if_visible(app, state, win_id);
        }
    }
}

pub(crate) fn attach_browser_window_chrome_and_events(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    is_private: bool,
    pos: Option<(f64, f64)>,
    auto_focus_url: bool,
) -> Result<tauri::Window, String> {
    let win_title = if is_private {
        "Private Browsing — Navigator"
    } else {
        "Navigator"
    };
    let theme_setting = state.inner.read().unwrap().browser_settings.theme.clone();
    let is_light = !is_private && resolve_effective_is_light(&theme_setting);
    let (win_bg, base_bg, _) = theme_colors(is_private, is_light);
    let win_theme = if is_private || !is_light {
        tauri::Theme::Dark
    } else {
        tauri::Theme::Light
    };
    let mut win_builder = WindowBuilder::new(app, win_id)
        .title(win_title)
        .inner_size(1280.0, 820.0)
        .min_inner_size(640.0, 480.0)
        .theme(Some(win_theme))
        .background_color(win_bg);
    if let Some((wx, wy)) = pos {
        if wx.is_finite() && wy.is_finite() {
            win_builder = win_builder.position(wx, wy);
        }
    }
    #[cfg(target_os = "macos")]
    {
        win_builder = win_builder
            .title_bar_style(tauri::TitleBarStyle::Overlay)
            .hidden_title(true);
    }
    let window = win_builder.build().map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    if let Ok(ns_win) = window.ns_window() {
        let app_fs = app.clone();
        let state_fs = state.clone();
        let wid_fs = win_id.to_string();
        crate::native::configure_macos_window_chrome_and_fullscreen(
            ns_win,
            TRAFFIC_LIGHT_X,
            TOP_BAR_H,
            move |kind| {
                handle_window_fullscreen_event(&app_fs, &state_fs, &wid_fs, kind);
            },
        );
        crate::native::set_window_appearance_native(
            ns_win,
            if is_private { "dark" } else { theme_setting.as_str() },
        );
    }

    let chrome_init = build_chrome_init_script(win_id, is_private, is_light);
    let bar_init = if auto_focus_url {
        format!("{chrome_init}\nwindow.__WB_AUTO_FOCUS_URL__ = true;")
    } else {
        chrome_init.clone()
    };

    let top_h = top_chrome_height(state);
    let home_wv = window
        .add_child(
            WebviewBuilder::new(
                win_wv_label(win_id, "browser-home"),
                WebviewUrl::App("browser-home.html".into()),
            )
            .accept_first_mouse(true)
            .disable_drag_drop_handler()
            .background_color(base_bg)
            .initialization_script(&chrome_init),
            LogicalPosition::new(FRAME_INSET, top_h),
            LogicalSize::new(1280.0 - 2.0 * FRAME_INSET, 820.0 - top_h - FRAME_INSET),
        )
        .map_err(|e| e.to_string())?;
    crate::native::configure_child_webview_autoresizing(
        &home_wv,
        crate::native::ChildWebviewResizeMode::ContentFill,
    );
    crate::native::install_webview_drag_drop_hook(&home_wv);
    crate::native::style_webview_card(&home_wv, CARD_RADIUS, 0.10);

    let bar_wv = window
        .add_child(
            WebviewBuilder::new(
                win_wv_label(win_id, "browser-bar"),
                WebviewUrl::App("browser-bar.html".into()),
            )
            .accept_first_mouse(true)
            .disable_drag_drop_handler()
            .background_color(win_bg)
            .initialization_script(&bar_init),
            LogicalPosition::new(0.0, 0.0),
            LogicalSize::new(1280.0, top_h),
        )
        .map_err(|e| e.to_string())?;
    crate::native::configure_child_webview_autoresizing(
        &bar_wv,
        crate::native::ChildWebviewResizeMode::TopBar,
    );
    crate::native::install_webview_drag_drop_hook(&bar_wv);

    // Popovers (`tab-popover`, `menu-popover`, `omnibox-popover`, `find-bar`,
    // `download-toast`, `tab-search`, `site-info-popover`) are created lazily on first use
    // in `popovers.rs` to keep idle RAM and window startup latency minimal.

    let app_handle = app.clone();
    let state_handle = state.clone();
    let wid_ev = win_id.to_string();
    window.on_window_event(move |event| match event {
        WindowEvent::CloseRequested { api, .. } => {
            let bypass_this_window = take_bypass_window_close_confirm(&wid_ev);
            if !bypass_this_window && !should_bypass_quit_confirm() {
                let web_tab_count = state_handle
                    .inner
                    .read()
                    .unwrap()
                    .window(&wid_ev)
                    .map(|w| w.web_tab_count())
                    .unwrap_or(0);
                if web_tab_count > 1 {
                    if show_close_tabs_confirm_dialog(
                        &app_handle,
                        &state_handle,
                        Some(&wid_ev),
                        web_tab_count,
                        1,
                        false,
                    ) {
                        api.prevent_close();
                        return;
                    }
                    if !crate::native::confirm_close_tabs_native(web_tab_count, 1, false) {
                        api.prevent_close();
                        return;
                    }
                }
            }
            hide_confirm_dialog_now(&app_handle, &wid_ev);
            cleanup_closing_browser_window(&app_handle, &state_handle, &wid_ev);
        }
        WindowEvent::Destroyed => {
            cleanup_closing_browser_window(&app_handle, &state_handle, &wid_ev);
        }
        WindowEvent::Moved(_) => {
            hide_tab_popover_now(&app_handle, &wid_ev);
            hide_tab_hover_card_now(&app_handle, &wid_ev);
            hide_menu_popover_now(&app_handle, &wid_ev);
            hide_omnibox_popover_now(&app_handle, &wid_ev);
            hide_tab_search_popover_now(&app_handle, &wid_ev);
            hide_site_info_popover_now(&app_handle, &wid_ev);
            hide_bookmark_popover_now(&app_handle, &wid_ev);
            hide_pdf_tools_popover_now(&app_handle, &wid_ev);
            handle_single_tab_window_moved(&app_handle, &state_handle, &wid_ev);
        }
        WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
            hide_tab_popover_now(&app_handle, &wid_ev);
            hide_tab_hover_card_now(&app_handle, &wid_ev);
            hide_menu_popover_now(&app_handle, &wid_ev);
            hide_omnibox_popover_now(&app_handle, &wid_ev);
            let transitioning_fs = app_handle
                .get_window(&wid_ev)
                .map(|w| is_window_fullscreen_transitioning(&w))
                .unwrap_or(false);
            if !transitioning_fs {
                apply_layout_for_window(&app_handle, &state_handle, &wid_ev);
                reposition_download_toast_if_visible(&app_handle, &state_handle, &wid_ev);
                reposition_find_bar_if_visible(&app_handle, &wid_ev);
                reposition_tab_search_if_visible(&app_handle, &state_handle, &wid_ev);
                reposition_site_info_popover_if_visible(&app_handle, &state_handle, &wid_ev);
                reposition_bookmark_popover_if_visible(&app_handle, &state_handle, &wid_ev);
                reposition_permission_popover_if_visible(&app_handle, &state_handle, &wid_ev);
                reposition_pdf_tools_popover_if_visible(&app_handle, &state_handle, &wid_ev);
                reposition_confirm_dialog_if_visible(&app_handle, &state_handle, &wid_ev);
            }
        }
        WindowEvent::Focused(focused) => {
            let is_focused = *focused;
            #[cfg(target_os = "macos")]
            if is_focused {
                // WebKit can resize its source view while moving fullscreen
                // content between Spaces. Reapply the window's current layout
                // when it becomes active, even if the cached bounds match.
                clear_window_frame_cache(&state_handle, &wid_ev);
                apply_layout_for_window(&app_handle, &state_handle, &wid_ev);
            }
            crate::webext::notify_window_focus_native(&app_handle, is_focused);
            if !is_focused {
                hide_tab_popover_now(&app_handle, &wid_ev);
                hide_tab_hover_card_now(&app_handle, &wid_ev);
                hide_menu_popover_now(&app_handle, &wid_ev);
                hide_omnibox_popover_now(&app_handle, &wid_ev);
                hide_tab_search_popover_now(&app_handle, &wid_ev);
                hide_site_info_popover_now(&app_handle, &wid_ev);
                hide_bookmark_popover_now(&app_handle, &wid_ev);
                hide_pdf_tools_popover_now(&app_handle, &wid_ev);
                hide_confirm_dialog_now(&app_handle, &wid_ev);
                state_handle.suggestions.cancel_current();
            }
            let (created, pause_on_blur) = {
                let mut guard = state_handle.inner.write().unwrap();
                if is_focused && guard.windows.contains_key(&wid_ev) {
                    guard.focused_window_id = wid_ev.clone();
                }
                let created = if let Some(win) = guard.window_mut(&wid_ev) {
                    win.window_focused = is_focused;
                    win.created_tab_webviews.iter().cloned().collect::<Vec<String>>()
                } else {
                    Vec::new()
                };
                (created, guard.browser_settings.pause_media_on_blur)
            };
            if !is_focused && pause_on_blur {
                let app_blur = app_handle.clone();
                let state_blur = state_handle.clone();
                let wid_blur = wid_ev.clone();
                let created_blur = created.clone();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(std::time::Duration::from_millis(240)).await;
                    let app_main = app_blur.clone();
                    let _ = app_blur.run_on_main_thread(move || {
                        let still_unfocused = state_blur
                            .inner
                            .read()
                            .unwrap()
                            .window(&wid_blur)
                            .map(|w| !w.window_focused)
                            .unwrap_or(false);
                        if !still_unfocused {
                            return;
                        }
                        for tid in &created_blur {
                            if is_tab_in_pip(tid) {
                                continue;
                            }
                            if let Some(sv) = app_main.get_webview(tid) {
                                pause_webview_media_if_not_pip(&sv);
                            }
                        }
                    });
                });
            }
            let _ = app_handle.emit_to(
                win_wv_label(&wid_ev, "browser-bar"),
                "window-focus",
                is_focused,
            );
            if is_focused {
                refresh_native_browser_tabs_menu(&app_handle, &state_handle);
            }

            let is_split = state_handle
                .inner
                .read()
                .unwrap()
                .window(&wid_ev)
                .and_then(|w| w.active_split_group())
                .is_some();
            if is_split {
                apply_layout_for_window(&app_handle, &state_handle, &wid_ev);
            } else {
                let is_fs = app_handle
                    .get_window(&wid_ev)
                    .map(|w| is_window_fullscreen(&w))
                    .unwrap_or(false);
                let browser_alpha = if is_fs {
                    0.0
                } else if is_focused {
                    0.10
                } else {
                    0.05
                };
                for slot in 0..=2 {
                    if let Some(home) =
                        app_handle.get_webview(&win_wv_label(&wid_ev, home_slot_base_label(slot)))
                    {
                        crate::native::set_webview_border_alpha(&home, browser_alpha);
                    }
                }
                for page in InternalPage::ALL {
                    if let Some(iv) =
                        app_handle.get_webview(&win_wv_label(&wid_ev, page.webview_label()))
                    {
                        crate::native::set_webview_border_alpha(&iv, browser_alpha);
                    }
                }
                for tab_id in created {
                    if is_tab_in_element_fullscreen(&tab_id) {
                        continue;
                    }
                    if let Some(sv) = app_handle.get_webview(&tab_id) {
                        crate::native::set_webview_border_alpha(&sv, browser_alpha);
                    }
                }
            }
        }
        _ => {}
    });

    Ok(window)
}

pub fn create_browser_window(
    app: &AppHandle,
    state: &Arc<AppState>,
    is_private: bool,
    initial_url: Option<&str>,
    initial_tab: Option<BrowserTab>,
    pos: Option<(f64, f64)>,
    is_primary: bool,
) -> Result<String, String> {
    #[cfg(target_os = "macos")]
    set_suppress_auto_exit_on_last_window_close(false);
    let (win_id, tab_id, initial_web, initial_internal, initial_muted) = {
        let mut guard = state.inner.write().unwrap();
        let wid = if is_primary && !guard.windows.contains_key("main") {
            "main".to_string()
        } else {
            guard.allocate_window_id()
        };
        let tid = guard.allocate_tab_id();
        let tab = if let Some(mut existing) = initial_tab {
            existing.id = tid.clone();
            existing.audible = false;
            if existing.is_web() {
                existing.loading = true;
                existing.progress = 0.08;
            }
            existing
        } else if let Some(url) = initial_url.map(str::trim).filter(|u| !u.is_empty()) {
            BrowserTab::for_url(tid.clone(), url)
        } else {
            BrowserTab::new_home(tid.clone())
        };
        let web = if tab.is_web() {
            Some(tab.url.clone())
        } else {
            None
        };
        let internal = tab.internal_page();
        let muted = tab.muted;
        let has_other_normal = guard.windows.values().any(|w| !w.is_private && w.persist_session);
        guard.insert_window(WindowTabState {
            id: wid.clone(),
            is_private,
            persist_session: !is_private && !has_other_normal,
            tabs: vec![tab],
            active_tab_id: Some(tid.clone()),
            split_groups: Vec::new(),
            created_tab_webviews: std::collections::HashSet::new(),
            tab_lru: Vec::new(),
            closed_tabs: Vec::new(),
            window_focused: true,
        });
        (wid, tid, web, internal, muted)
    };

    let auto_focus_url = initial_web.is_none() && initial_internal.is_none();
    let window = attach_browser_window_chrome_and_events(
        app,
        state,
        &win_id,
        is_private,
        pos,
        auto_focus_url,
    )?;
    crate::webext::notify_window_opened_native(app, win_id.clone());

    if let Some(page) = initial_internal {
        let _ = ensure_internal_webview(app, state, &win_id, page);
    } else if let Some(url) = initial_web {
        let _ = ensure_tab_webview(app, state, &tab_id, &url, true);
        if initial_muted {
            if let Some(wv) = app.get_webview(&tab_id) {
                apply_tab_muted_to_webview(&wv, true);
            }
        }
    } else {
        crate::webext::notify_tab_opened_native(app, tab_id, None, true);
    }

    apply_layout_for_window(app, state, &win_id);
    emit_chrome_state_for_window(app, state, &win_id);
    let _ = window.show();
    let _ = window.set_focus();
    if auto_focus_url {
        let bar_lbl = win_wv_label(&win_id, "browser-bar");
        if let Some(bar) = app.get_webview(&bar_lbl) {
            let _ = bar.set_focus();
        }
    }
    Ok(win_id)
}


pub(crate) fn cleanup_closing_browser_window(
    app_handle: &AppHandle,
    state_handle: &Arc<AppState>,
    wid_ev: &str,
) {
    let still_present = state_handle
        .inner
        .read()
        .unwrap()
        .windows
        .contains_key(wid_ev);
    if !still_present {
        return;
    }
    #[cfg(target_os = "macos")]
    if let Some(w) = app_handle.get_window(wid_ev) {
        if let Ok(ns_win) = w.ns_window() {
            crate::native::cleanup_ns_window_fullscreen_state(ns_win);
        }
    }
    state_handle.persist_session_for_window(wid_ev);
    crate::webext::notify_window_closed_native(app_handle, wid_ev.to_string());
    let (removed_tabs, recorded_closed_win, any_windows_left, any_private_left) = {
        let mut guard = state_handle.inner.write().unwrap();
        let rem = guard.remove_window(wid_ev);
        let mut recorded = false;
        let tabs = if let Some(w) = rem {
            if !w.is_private {
                let saved_tabs: Vec<crate::state::ClosedTab> = w
                    .tabs
                    .iter()
                    .enumerate()
                    .filter(|(_, t)| !t.is_home() && t.is_web())
                    .map(|(idx, t)| crate::state::ClosedTab {
                        url: t.url.clone(),
                        title: t.title.clone(),
                        favicon: t.favicon.clone(),
                        index: idx,
                    })
                    .collect();
                if !saved_tabs.is_empty() {
                    guard.closed_windows.push(crate::state::ClosedWindow {
                        id: uuid::Uuid::new_v4().to_string(),
                        tabs: saved_tabs,
                        closed_at: chrono::Utc::now().to_rfc3339(),
                    });
                    if guard.closed_windows.len() > 10 {
                        guard.closed_windows.remove(0);
                    }
                    recorded = true;
                }
            }
            w.created_tab_webviews.into_iter().collect::<Vec<_>>()
        } else {
            Vec::new()
        };
        (
            tabs,
            recorded,
            !guard.windows.is_empty(),
            guard.has_any_private_window(),
        )
    };
    if recorded_closed_win {
        emit_to_all_windows_chrome(app_handle, state_handle, "browser-history", "history-updated", ());
    }
    crate::native::cleanup_split_dividers_native(app_handle, wid_ev);
    crate::native::cleanup_native_pdf_view(app_handle, wid_ev);
    cleanup_window_overlay_states(wid_ev);
    refresh_native_browser_tabs_menu(app_handle, state_handle);
    for tid in removed_tabs {
        clear_webview_frame_cache(&tid);
        crate::webext::notify_tab_closed_native(app_handle, tid.clone());
        if let Some(wv) = app_handle.get_webview(&tid) {
            pause_webview_media(&wv);
            crate::native::cleanup_webview_native(&wv);
        }
    }
    if !any_private_left {
        state_handle.private_site_permissions.clear_all();
        state_handle.downloads.purge_private();
        crate::native::reset_shared_private_website_data_store_native(app_handle);
    }
    if !any_windows_left {
        #[cfg(target_os = "macos")]
        {
            // Keep visible auxiliary windows (like About or Downloads) open; destroy hidden
            // ones to release WebView RAM, and keep the app running in the macOS Dock/menu bar
            // when closing the last window (until explicit ⌘Q).
            let mut any_other_visible_window = false;
            for sec in ["downloads", "settings", "performance", "about"] {
                if let Some(sec_win) = app_handle.get_webview_window(sec) {
                    if sec_win.is_visible().unwrap_or(false) {
                        any_other_visible_window = true;
                    } else {
                        let _ = sec_win.destroy();
                    }
                }
            }
            if !any_other_visible_window {
                set_suppress_auto_exit_on_last_window_close(true);
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            for sec in ["downloads", "settings", "performance", "about"] {
                if let Some(sec_win) = app_handle.get_webview_window(sec) {
                    let _ = sec_win.destroy();
                }
            }
        }
    }
}
