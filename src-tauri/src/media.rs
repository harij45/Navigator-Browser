use crate::*;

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
        } else if !is_currently_visible && !crate::native::is_webview_playing_media_native_sync(&wv)
        {
            // Once a truly background tab stops playing media (including cross-origin iframes)
            // and exits PiP, it can safely hide.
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
        if !next_visible.iter().any(|v| v == &prev_id) {
            if let Some(sv) = app.get_webview(&prev_id) {
                if should_keep_background_tab_unhidden(state, &prev_id)
                    || crate::native::is_webview_playing_media_native_sync(&sv)
                {
                    crate::native::keep_webview_awake_for_media_native(&sv);
                }
            }
        }
    }
}

pub(crate) fn park_background_tab_webview(state: &AppState, sv: &tauri::Webview, tab_id: &str) {
    if should_keep_background_tab_unhidden(state, tab_id)
        || crate::native::is_webview_playing_media_native_sync(sv)
    {
        // Keep playing/PiP webviews unhidden at z-index 0 (completely covered by the opaque
        // active view) so macOS WebKit never suspends or pauses PiP / background media.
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
