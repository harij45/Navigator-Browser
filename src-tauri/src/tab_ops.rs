use crate::*;

pub(crate) fn is_supported_image_path(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "svg"
            | "bmp"
            | "ico"
            | "avif"
            | "tif"
            | "tiff"
            | "heic"
            | "heif"
            | "jfif"
    )
}

pub(crate) fn is_supported_pdf_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}

pub(crate) fn image_mime_for_path(path: &Path) -> &'static str {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" | "jfif" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        "tif" | "tiff" => "image/tiff",
        "heic" => "image/heic",
        "heif" => "image/heif",
        _ => "application/octet-stream",
    }
}

pub(crate) fn build_image_viewer_url(path: &Path) -> String {
    let encoded = percent_encoding::utf8_percent_encode(
        &path.to_string_lossy(),
        percent_encoding::NON_ALPHANUMERIC,
    )
    .to_string();
    format!("navigator://image?path={encoded}")
}

pub(crate) fn extract_image_viewer_path(raw_url: &str) -> Option<PathBuf> {
    let parsed = Url::parse(raw_url.trim()).ok()?;
    if parsed.scheme() != "navigator" || parsed.host_str() != Some("image") {
        return None;
    }
    parsed
        .query_pairs()
        .find(|(k, _)| k == "path")
        .map(|(_, v)| PathBuf::from(v.into_owned()))
        .filter(|p| !p.as_os_str().is_empty())
}

pub(crate) fn is_image_viewer_url(raw_url: &str) -> bool {
    extract_image_viewer_path(raw_url).is_some()
}

pub(crate) fn extract_view_source_id(raw_url: &str) -> Option<String> {
    let parsed = Url::parse(raw_url.trim()).ok()?;
    if parsed.scheme() != "navigator" || parsed.host_str() != Some("view-source") {
        return None;
    }
    parsed
        .query_pairs()
        .find(|(k, _)| k == "id")
        .map(|(_, v)| v.into_owned())
        .filter(|s| !s.is_empty())
}

pub(crate) fn is_view_source_url(raw_url: &str) -> bool {
    extract_view_source_id(raw_url).is_some()
}

fn is_app_view_source_webview_url(raw_url: &str) -> bool {
    raw_url.to_ascii_lowercase().contains("/view-source.html")
}

pub(crate) fn extract_local_pdf_path(raw_url: &str) -> Option<PathBuf> {
    let parsed = Url::parse(raw_url.trim()).ok()?;
    if parsed.scheme() != "file" {
        return None;
    }
    let fp = parsed.to_file_path().ok()?;
    if is_supported_pdf_path(&fp) {
        Some(fp)
    } else {
        None
    }
}

pub(crate) fn is_local_pdf_url(raw_url: &str) -> bool {
    extract_local_pdf_path(raw_url).is_some()
}

pub(crate) fn open_local_file_in_browser(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    path: &Path,
    switch_to: bool,
) -> Result<String, String> {
    if !path.is_file() {
        return Err("File does not exist.".to_string());
    }
    let target_url = if is_supported_image_path(path) {
        build_image_viewer_url(path)
    } else if is_supported_pdf_path(path) {
        Url::from_file_path(path)
            .map_err(|_| "Invalid file path.".to_string())?
            .to_string()
    } else {
        return Err("Unsupported local file type.".to_string());
    };
    let tab_id = open_url_in_new_tab_in_window(app, state, win_id, &target_url, switch_to, None)?;
    if switch_to {
        if let Some(win) = app.get_window(win_id) {
            let _ = win.unminimize();
            let _ = win.show();
            let _ = win.set_focus();
        }
    }
    Ok(tab_id)
}

pub(crate) fn extension_origin_key(raw_url: &str) -> Option<String> {
    let parsed = Url::parse(raw_url).ok()?;
    if matches!(parsed.scheme(), "webkit-extension" | "safari-web-extension") {
        Some(format!(
            "{}://{}",
            parsed.scheme(),
            parsed.host_str().unwrap_or("")
        ))
    } else {
        None
    }
}

fn is_app_image_viewer_webview_url(raw_url: &str) -> bool {
    raw_url.to_ascii_lowercase().contains("/image-viewer.html")
}

pub(crate) fn prepare_tab_url(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
    target_url: &str,
    visible_hint: bool,
) -> Result<(), String> {
    // WebKit locks an extension page WKWebView (`ctx.webViewConfiguration`) to its extension
    // base URL, and built-in image viewer tabs use `WebviewUrl::App(...)`. Recreate the
    // tab webview whenever switching between extension origins or between the local image
    // viewer and web/PDF content.
    if let Some(existing_wv) = app.get_webview(tab_id) {
        let cur_url_str = existing_wv.url().map(|u| u.to_string()).unwrap_or_default();
        let needs_recreate = extension_origin_key(&cur_url_str) != extension_origin_key(target_url)
            || is_app_image_viewer_webview_url(&cur_url_str) != is_image_viewer_url(target_url)
            || is_image_viewer_url(target_url)
            || is_app_view_source_webview_url(&cur_url_str) != is_view_source_url(target_url)
            || is_view_source_url(target_url);
        if needs_recreate {
            clear_webview_frame_cache(tab_id);
            pause_webview_media(&existing_wv);
            crate::native::cleanup_webview_native(&existing_wv);
            crate::webext::notify_tab_webview_detached_native(app, tab_id.to_string());
            let _ = existing_wv.close();
            {
                let mut guard = state.inner.write().unwrap();
                for win in guard.windows.values_mut() {
                    win.created_tab_webviews.remove(tab_id);
                    win.tab_lru.retain(|x| x != tab_id);
                }
            }
        }
    }

    let was_created = app.get_webview(tab_id).is_some();
    ensure_tab_webview(app, state, tab_id, target_url, visible_hint)?;
    if was_created {
        if let Some(pdf_path) = extract_local_pdf_path(target_url) {
            if let Some(sv) = app.get_webview(tab_id) {
                crate::native::load_file_url_native(&sv, &pdf_path);
            }
        } else if let Ok(parsed) = Url::parse(target_url) {
            if let Some(sv) = app.get_webview(tab_id) {
                sv.navigate(parsed).map_err(|e| e.to_string())?;
            }
        }
    }
    Ok(())
}

pub(crate) fn apply_tab_muted_to_webview(wv: &tauri::Webview, muted: bool) {
    let flag = if muted { "true" } else { "false" };
    let script = format!(
        "try{{const fn=globalThis[Symbol.for('__wb_set_tab_muted')];if(typeof fn==='function')fn({flag});}}catch(e){{}}"
    );
    let _ = wv.eval(&script);
}

pub(crate) fn apply_tab_url_metadata(guard: &mut crate::state::InnerState, tab_id: &str, url: &str) {
    if let Some(tab) = guard.tab_by_id_mut(tab_id) {
        let prev_origin = Url::parse(&tab.url)
            .ok()
            .map(|u| u.origin().ascii_serialization());
        let next_origin = Url::parse(url)
            .ok()
            .map(|u| u.origin().ascii_serialization());
        if prev_origin != next_origin {
            tab.favicon = None;
        }
        tab.url = url.to_string();
        tab.title = default_title_for_url(url);
        tab.audible = false;
        tab.loading = true;
        tab.sleeping = false;
        tab.last_active_at = Some(std::time::Instant::now());
    }
}

pub(crate) fn animate_tab_webview_switch_in_window(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    direction: i32,
) {
    let (label, bg_candidate_ids) = {
        let guard = state.inner.read().unwrap();
        let Some(win) = guard.window(win_id) else {
            return;
        };
        let active_id = win.active_tab().map(|t| t.id.as_str());
        let bg_ids: Vec<String> = win
            .tabs
            .iter()
            .filter(|t| {
                Some(t.id.as_str()) != active_id
                    && win.created_tab_webviews.contains(&t.id)
                    && t.is_web()
            })
            .map(|t| t.id.clone())
            .collect();
        let lbl = match win.active_tab() {
            Some(tab) if tab.is_internal() => tab
                .internal_page()
                .map(|p| win_wv_label(win_id, p.webview_label()))
                .unwrap_or_else(|| win_wv_label(win_id, "browser-home")),
            Some(tab) if tab.is_web() && win.created_tab_webviews.contains(&tab.id) => {
                tab.id.clone()
            }
            _ => win_wv_label(win_id, "browser-home"),
        };
        (lbl, bg_ids)
    };
    let has_parked_media_behind = bg_candidate_ids
        .iter()
        .any(|id| crate::should_keep_background_tab_unhidden(state, id));
    // When a background audio/PiP tab is kept unhidden behind the active view to prevent
    // WebKit from pausing media, dipping the foreground view's opacity below 1.0 or sliding
    // it sideways would let that parked tab visibly bleed through. Keep it 100% opaque.
    if has_parked_media_behind {
        return;
    }
    if let Some(wv) = app.get_webview(&label) {
        let dx = match direction.cmp(&0) {
            std::cmp::Ordering::Greater => 10.0,
            std::cmp::Ordering::Less => -10.0,
            std::cmp::Ordering::Equal => 0.0,
        };
        crate::native::animate_webview_layer(&wv, dx, 0.72, 0.15);
    }
}

pub fn open_url_in_new_tab(
    app: &AppHandle,
    state: &Arc<AppState>,
    raw_url: &str,
    switch_to: bool,
    after_tab_id: Option<&str>,
) -> Result<String, String> {
    let win_id = after_tab_id
        .and_then(|aid| state.inner.read().unwrap().window_id_for_tab(aid))
        .unwrap_or_else(|| state.focused_window_id());
    open_url_in_new_tab_in_window(app, state, &win_id, raw_url, switch_to, after_tab_id)
}

pub fn open_url_in_new_tab_in_window(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    raw_url: &str,
    switch_to: bool,
    after_tab_id: Option<&str>,
) -> Result<String, String> {
    if let Some(page) = InternalPage::from_url(raw_url) {
        if switch_to {
            let _ = open_or_focus_internal_page_in_window(app, state, win_id, page)?;
            let active = state
                .inner
                .read()
                .unwrap()
                .window(win_id)
                .and_then(|w| w.active_tab_id.clone())
                .unwrap_or_default();
            return Ok(active);
        }
    }
    let parsed = Url::parse(raw_url.trim()).map_err(|_| "Invalid URL.".to_string())?;
    let allowed_scheme = matches!(
        parsed.scheme(),
        "http" | "https" | "webkit-extension" | "safari-web-extension"
    ) || is_image_viewer_url(raw_url)
        || is_local_pdf_url(raw_url);
    if !allowed_scheme {
        return Err("Only HTTP and HTTPS URLs are supported.".to_string());
    }
    let clean_url = parsed.to_string();

    if switch_to {
        hide_menu_popover_now(app, win_id);
        hide_omnibox_popover_now(app, win_id);
        hide_find_bar_now(app, state, win_id);
    }

    let tab_id = {
        let mut guard = state.inner.write().unwrap();
        let tab_id = guard.allocate_tab_id();
        let new_tab = BrowserTab::for_url(tab_id.clone(), &clean_url);
        let Some(win) = guard.window_mut(win_id) else {
            return Err("Window not found.".to_string());
        };
        let insert_idx = after_tab_id
            .and_then(|aid| win.tabs.iter().position(|t| t.id == aid))
            .map(|i| i + 1)
            .unwrap_or(win.tabs.len());
        win.tabs.insert(insert_idx, new_tab);
        if switch_to {
            win.active_tab_id = Some(tab_id.clone());
        }
        apply_tab_url_metadata(&mut guard, &tab_id, &clean_url);
        if !switch_to {
            if let Some(t) = guard.tab_by_id_mut(&tab_id) {
                t.loading = false;
                t.progress = 0.0;
            }
        }
        tab_id
    };

    if switch_to {
        ensure_tab_webview(app, state, &tab_id, &clean_url, true)?;
    } else {
        crate::webext::notify_tab_opened_native(app, tab_id.clone(), None, false);
    }
    state.persist_session_for_window(win_id);
    emit_chrome_state_for_window(app, state, win_id);
    if switch_to {
        apply_layout_for_window(app, state, win_id);
        animate_tab_webview_switch_in_window(app, state, win_id, 1);
        if let Some(wv) = app.get_webview(&tab_id) {
            let _ = wv.set_focus();
        }
    }
    Ok(tab_id)
}

pub(crate) fn navigate_tab_by_id_from_ext(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
    raw_url: &str,
) -> Result<(), String> {
    let parsed = Url::parse(raw_url.trim()).map_err(|_| "Invalid URL.".to_string())?;
    if !matches!(
        parsed.scheme(),
        "http" | "https" | "webkit-extension" | "safari-web-extension"
    ) {
        return Err("Unsupported URL scheme.".to_string());
    }
    let clean_url = parsed.to_string();
    let (win_id, is_visible) = {
        let mut guard = state.inner.write().unwrap();
        let Some(wid) = guard.window_id_for_tab(tab_id) else {
            return Err("Tab not found.".to_string());
        };
        apply_tab_url_metadata(&mut guard, tab_id, &clean_url);
        let visible = guard
            .window(&wid)
            .map(|w| w.visible_tab_ids().iter().any(|id| id == tab_id))
            .unwrap_or(false);
        (wid, visible)
    };
    prepare_tab_url(app, state, tab_id, &clean_url, is_visible)?;
    state.persist_session_for_window(&win_id);
    emit_chrome_state_for_window(app, state, &win_id);
    apply_layout_for_window(app, state, &win_id);
    Ok(())
}

pub fn create_new_home_tab(app: &AppHandle, state: &Arc<AppState>) -> ChromeStateSnapshot {
    let wid = state.focused_window_id();
    create_new_home_tab_in_window(app, state, &wid)
}

pub fn create_new_home_tab_in_window(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
) -> ChromeStateSnapshot {
    hide_menu_popover_now(app, win_id);
    hide_omnibox_popover_now(app, win_id);
    hide_find_bar_now(app, state, win_id);
    let (new_id, was_on_home) = {
        let mut guard = state.inner.write().unwrap();
        let was_home = guard
            .window(win_id)
            .and_then(|w| w.active_tab())
            .map(|t| !t.is_web() && !t.is_internal())
            .unwrap_or(false);
        let id = guard.allocate_tab_id();
        if let Some(win) = guard.window_mut(win_id) {
            win.tabs.push(BrowserTab::new_home(id.clone()));
            win.active_tab_id = Some(id.clone());
        }
        (id, was_home)
    };
    crate::webext::notify_tab_opened_native(app, new_id, None, true);
    state.persist_session_for_window(win_id);
    let snap = state.snapshot_for_window(win_id);
    emit_chrome_state_snapshot_for_window(app, state, win_id, &snap);
    apply_layout_for_window(app, state, win_id);
    if !was_on_home {
        animate_tab_webview_switch_in_window(app, state, win_id, 1);
    }
    snap
}

pub fn switch_to_tab(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
) -> Result<ChromeStateSnapshot, String> {
    let (
        win_id,
        target_url,
        target_internal,
        direction,
        home_to_home,
        same_split_group,
        is_multi_pane_target,
        other_split_webs,
    ) = {
        let mut guard = state.inner.write().unwrap();
        let Some(wid) = guard.window_id_for_tab(tab_id) else {
            return Err("Tab not found.".to_string());
        };
        let win = guard.window_mut(&wid).unwrap();
        let prev_idx = win
            .active_tab_id
            .as_deref()
            .and_then(|aid| win.tabs.iter().position(|t| t.id == aid));
        let Some(next_idx) = win.tabs.iter().position(|t| t.id == tab_id) else {
            return Err("Tab not found.".to_string());
        };
        let prev_split_id = prev_idx
            .and_then(|p| win.tabs.get(p))
            .and_then(|t| win.split_group_for_tab(&t.id))
            .map(|g| g.id.clone());
        let prev_is_home = prev_idx
            .and_then(|p| win.tabs.get(p))
            .map(|t| !t.is_web() && !t.is_internal())
            .unwrap_or(false);
        let now = std::time::Instant::now();
        if let Some(p) = prev_idx {
            if p != next_idx {
                win.tabs[p].last_active_at = Some(now);
            }
        }
        win.tabs[next_idx].sleeping = false;
        win.tabs[next_idx].last_active_at = Some(now);
        let tab = win.tabs[next_idx].clone();
        let next_is_home = !tab.is_web() && !tab.is_internal();
        let dir = match prev_idx {
            Some(p) if next_idx > p => 1,
            Some(p) if next_idx < p => -1,
            _ => 0,
        };
        win.active_tab_id = Some(tab.id.clone());
        let next_split_ids: Vec<String> = win
            .split_group_for_tab(&tab.id)
            .map(|g| g.tab_ids.clone())
            .unwrap_or_default();
        let next_split_id = win.split_group_for_tab(&tab.id).map(|g| g.id.clone());
        let same_split = prev_split_id.is_some() && prev_split_id == next_split_id;
        let multi_pane = next_split_ids.len() >= 2;
        let mut other_webs = Vec::new();
        for sid in &next_split_ids {
            if sid == &tab.id {
                continue;
            }
            if let Some(t) = win.tab_by_id_mut(sid) {
                t.sleeping = false;
                if t.is_web() {
                    other_webs.push((t.id.clone(), t.url.clone()));
                }
            }
        }
        let internal = tab.internal_page();
        let target_url = if tab.is_web() { Some(tab.url) } else { None };
        (
            wid,
            target_url,
            internal,
            dir,
            prev_is_home && next_is_home,
            same_split,
            multi_pane,
            other_webs,
        )
    };
    hide_menu_popover_now(app, &win_id);
    hide_omnibox_popover_now(app, &win_id);
    hide_find_bar_now(app, state, &win_id);
    hide_tab_search_popover_now(app, &win_id);
    if let Some(page) = target_internal {
        let _ = ensure_internal_webview(app, state, &win_id, page)?;
    } else if let Some(ref url) = target_url {
        ensure_tab_webview(app, state, tab_id, url, true)?;
    }
    for (sid, surl) in other_split_webs {
        let _ = ensure_tab_webview(app, state, &sid, &surl, true);
    }
    crate::webext::notify_tab_activated_native(app, tab_id.to_string());
    state.persist_session_for_window(&win_id);
    let snap = state.snapshot_for_window(&win_id);
    emit_chrome_state_snapshot_for_window(app, state, &win_id, &snap);
    if same_split_group {
        // Switching focus between panes of the same Split View: update active border cleanly
        // with zero horizontal slide/bounce animation.
        apply_layout_for_window_animated(app, state, &win_id);
    } else {
        apply_layout_for_window(app, state, &win_id);
        if direction != 0 && !home_to_home && !is_multi_pane_target {
            animate_tab_webview_switch_in_window(app, state, &win_id, direction);
        }
    }
    if let Some(page) = target_internal {
        if let Some(wv) = app.get_webview(&win_wv_label(&win_id, page.webview_label())) {
            let _ = wv.set_focus();
        }
    } else if target_url.is_some() {
        if let Some(wv) = app.get_webview(tab_id) {
            let _ = wv.set_focus();
        }
    }
    Ok(snap)
}

pub fn close_tab_by_id(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
) -> Result<ChromeStateSnapshot, String> {
    close_tab_by_id_internal(app, state, tab_id, true)
}

pub(crate) fn close_tab_by_id_internal(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
    record_closed: bool,
) -> Result<ChromeStateSnapshot, String> {
    let (win_id, closed_id, was_active, was_in_split, same_home_view, next_active_url, did_record_closed) = {
        let mut guard = state.inner.write().unwrap();
        let Some(wid) = guard.window_id_for_tab(tab_id) else {
            return Ok(state.snapshot());
        };
        let needs_fresh_home = guard
            .window(&wid)
            .map(|w| w.tabs.len() <= 1)
            .unwrap_or(false);
        let fresh_id = if needs_fresh_home {
            Some(guard.allocate_tab_id())
        } else {
            None
        };
        let win = guard.window_mut(&wid).unwrap();
        if !win.tabs.iter().any(|t| t.id == tab_id) {
            return Ok(state.snapshot_for_window(&wid));
        }
        let was_active = win.active_tab_id.as_deref() == Some(tab_id);
        let split_sibling = win
            .split_group_for_tab(tab_id)
            .and_then(|g| g.tab_ids.iter().find(|id| id.as_str() != tab_id).cloned());
        let was_in_split = split_sibling.is_some();
        win.remove_tab_from_split(tab_id);
        let Some(pos) = win.tabs.iter().position(|t| t.id == tab_id) else {
            return Ok(state.snapshot_for_window(&wid));
        };
        let removed = win.tabs.remove(pos);
        let closed_was_home = removed.is_home();
        let did_record_closed = record_closed && !win.is_private && !closed_was_home;
        if did_record_closed {
            win.push_closed_tab(&removed, pos);
        }
        win.created_tab_webviews.remove(&removed.id);
        win.tab_lru.retain(|id| id != &removed.id);

        if win.tabs.is_empty() {
            let fid = fresh_id.unwrap_or_else(|| "tab-home".to_string());
            win.tabs.push(BrowserTab::new_home(fid.clone()));
            win.active_tab_id = Some(fid);
        } else if was_active {
            if let Some(sib) = split_sibling.filter(|s| win.tabs.iter().any(|t| &t.id == s)) {
                win.active_tab_id = Some(sib);
            } else {
                let next_idx = pos.min(win.tabs.len() - 1);
                win.active_tab_id = Some(win.tabs[next_idx].id.clone());
            }
        }
        let next_is_home = win.active_tab().map(|t| t.is_home()).unwrap_or(false);
        let next_url = win
            .active_tab()
            .filter(|t| t.is_web())
            .map(|t| (t.id.clone(), t.url.clone()));
        (
            wid,
            removed.id,
            was_active,
            was_in_split,
            closed_was_home && next_is_home,
            next_url,
            did_record_closed,
        )
    };

    hide_menu_popover_now(app, &win_id);
    hide_omnibox_popover_now(app, &win_id);
    if was_active {
        hide_find_bar_now(app, state, &win_id);
    }
    if did_record_closed {
        emit_to_all_windows_chrome(app, state, "browser-history", "history-updated", ());
    }
    clear_webview_frame_cache(&closed_id);
    state.remove_tab_bridge_token(&closed_id);
    state.media_remux.cleanup_tab(&closed_id);
    crate::webext::notify_tab_closed_native(app, closed_id.clone());

    // Bring the next active tab/home view into place BEFORE closing the old tab webview so
    // any parked background audio/PiP tab sitting underneath is never momentarily exposed.
    if let Some((next_id, url)) = next_active_url {
        ensure_tab_webview(app, state, &next_id, &url, true)?;
    }
    if was_in_split {
        apply_layout_for_window_animated(app, state, &win_id);
    } else {
        apply_layout_for_window(app, state, &win_id);
    }

    if let Some(wv) = app.get_webview(&closed_id) {
        pause_webview_media(&wv);
        crate::native::cleanup_webview_native(&wv);
        let _ = wv.close();
    }
    if let Some(active_id) = state
        .inner
        .read()
        .unwrap()
        .window(&win_id)
        .and_then(|w| w.active_tab_id.clone())
    {
        crate::webext::notify_tab_activated_native(app, active_id);
    }
    state.persist_session_for_window(&win_id);
    let snap = state.snapshot_for_window(&win_id);
    emit_chrome_state_snapshot_for_window(app, state, &win_id, &snap);
    refresh_tab_popover_size_if_visible(app, state, &win_id);
    if was_active && !same_home_view {
        animate_tab_webview_switch_in_window(app, state, &win_id, 0);
    }
    Ok(snap)
}

pub fn reopen_closed_tab_in_window(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
) -> Result<ChromeStateSnapshot, String> {
    hide_menu_popover_now(app, win_id);
    hide_omnibox_popover_now(app, win_id);
    hide_find_bar_now(app, state, win_id);
    let restored = {
        let mut guard = state.inner.write().unwrap();
        let closed_opt = guard
            .window_mut(win_id)
            .and_then(|w| if w.is_private { None } else { w.closed_tabs.pop() });
        let Some(closed) = closed_opt else {
            return Ok(state.snapshot_for_window(win_id));
        };
        let id = guard.allocate_tab_id();
        let mut tab = if let Some(page) = InternalPage::from_url(&closed.url) {
            BrowserTab::for_internal(id.clone(), page)
        } else {
            let mut t = BrowserTab::for_url(id.clone(), &closed.url);
            if !closed.title.trim().is_empty() {
                t.title = closed.title;
            }
            t.favicon = closed.favicon;
            t
        };
        let is_web = tab.is_web();
        let internal = tab.internal_page();
        let url = tab.url.clone();
        if !is_web {
            tab.loading = false;
            tab.progress = 0.0;
        }
        let win = guard.window_mut(win_id).unwrap();
        let insert_idx = closed.index.min(win.tabs.len());
        win.tabs.insert(insert_idx, tab);
        win.active_tab_id = Some(id.clone());
        (id, url, is_web, internal)
    };
    let (tab_id, url, is_web, internal) = restored;
    if let Some(page) = internal {
        let _ = ensure_internal_webview(app, state, win_id, page)?;
    } else if is_web {
        ensure_tab_webview(app, state, &tab_id, &url, true)?;
    }
    state.persist_session_for_window(win_id);
    let snap = state.snapshot_for_window(win_id);
    emit_chrome_state_snapshot_for_window(app, state, win_id, &snap);
    apply_layout_for_window(app, state, win_id);
    animate_tab_webview_switch_in_window(app, state, win_id, 1);
    Ok(snap)
}

pub fn select_tab_by_shortcut_index_in_window(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    one_based: usize,
) -> Result<ChromeStateSnapshot, String> {
    let target_id = {
        let guard = state.inner.read().unwrap();
        let Some(win) = guard.window(win_id) else {
            return Ok(state.snapshot_for_window(win_id));
        };
        if win.tabs.is_empty() {
            return Ok(state.snapshot_for_window(win_id));
        }
        let idx = if one_based >= 9 {
            win.tabs.len() - 1
        } else {
            let zero = one_based.saturating_sub(1);
            if zero >= win.tabs.len() {
                return Ok(state.snapshot_for_window(win_id));
            }
            zero
        };
        win.tabs[idx].id.clone()
    };
    switch_to_tab(app, state, &target_id)
}

pub fn reset_active_tab_to_home_in_window(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
) -> ChromeStateSnapshot {
    hide_menu_popover_now(app, win_id);
    hide_omnibox_popover_now(app, win_id);
    hide_find_bar_now(app, state, win_id);
    let old_wv_id = {
        let mut guard = state.inner.write().unwrap();
        let Some(active_id) = guard.ensure_at_least_one_tab_in(win_id) else {
            return state.snapshot_for_window(win_id);
        };
        let win = guard.window_mut(win_id).unwrap();
        let pos = win
            .tabs
            .iter()
            .position(|t| t.id == active_id)
            .unwrap_or(0);
        if let Some(existing) = win.tabs.get(pos).cloned() {
            if !win.is_private {
                win.push_closed_tab(&existing, pos);
            }
        }
        let had_wv = win.created_tab_webviews.remove(&active_id);
        win.tab_lru.retain(|id| id != &active_id);
        if let Some(tab) = win.tab_by_id_mut(&active_id) {
            *tab = BrowserTab::new_home(active_id.clone());
        }
        if had_wv {
            Some(active_id)
        } else {
            None
        }
    };
    if let Some(id) = old_wv_id {
        clear_webview_frame_cache(&id);
        if let Some(wv) = app.get_webview(&id) {
            pause_webview_media(&wv);
            crate::native::cleanup_webview_native(&wv);
            crate::webext::notify_tab_webview_detached_native(app, id.clone());
            let _ = wv.close();
        }
        crate::webext::notify_tab_properties_changed_native(
            app,
            id,
            crate::webext::tab_props::URL
                | crate::webext::tab_props::TITLE
                | crate::webext::tab_props::LOADING,
        );
    }
    state.persist_session_for_window(win_id);
    let snap = state.snapshot_for_window(win_id);
    emit_chrome_state_snapshot_for_window(app, state, win_id, &snap);
    apply_layout_for_window(app, state, win_id);
    snap
}

pub fn cycle_tab_in_window(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    delta: i64,
) -> ChromeStateSnapshot {
    let target_id = {
        let guard = state.inner.read().unwrap();
        let Some(win) = guard.window(win_id) else {
            return state.snapshot_for_window(win_id);
        };
        let len = win.tabs.len();
        if len <= 1 {
            return state.snapshot_for_window(win_id);
        }
        let cur = win
            .active_tab_id
            .as_deref()
            .and_then(|id| win.tabs.iter().position(|t| t.id == id))
            .unwrap_or(0);
        let step = delta.rem_euclid(len as i64) as usize;
        let next = (cur + step) % len;
        win.tabs[next].id.clone()
    };
    switch_to_tab(app, state, &target_id).unwrap_or_else(|_| state.snapshot_for_window(win_id))
}

pub fn cycle_tab(app: &AppHandle, state: &Arc<AppState>, delta: i64) -> ChromeStateSnapshot {
    let wid = state.focused_window_id();
    cycle_tab_in_window(app, state, &wid, delta)
}

pub(crate) fn is_likely_host_or_url(input: &str) -> Option<&'static str> {
    if input.chars().any(char::is_whitespace) {
        return None;
    }
    let authority_end = input.find(['/', '?', '#']).unwrap_or(input.len());
    let authority = &input[..authority_end];
    if authority.is_empty() || authority.contains('@') {
        return None;
    }

    if authority.starts_with('[') {
        if let Some(close) = authority.find(']') {
            let after = &authority[close + 1..];
            let valid_port = after.is_empty()
                || (after.starts_with(':')
                    && after.len() > 1
                    && after[1..].chars().all(|c| c.is_ascii_digit()));
            if valid_port {
                return Some("http");
            }
        }
        return None;
    }

    let (host, _port_opt) = match authority.rsplit_once(':') {
        Some((h, p)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => (h, Some(p)),
        Some(_) => return None,
        None => (authority, None),
    };
    if host.is_empty() {
        return None;
    }
    let host_lower = host.to_ascii_lowercase();

    if host_lower == "localhost" {
        return Some("http");
    }

    if host.parse::<std::net::Ipv4Addr>().is_ok() {
        return Some("http");
    }

    if !host_lower.contains('.') || host_lower.starts_with('.') || host_lower.ends_with('.') {
        return None;
    }

    let labels: Vec<&str> = host_lower.split('.').collect();
    if labels.len() < 2 {
        return None;
    }
    for label in &labels {
        if label.is_empty()
            || label.starts_with('-')
            || label.ends_with('-')
            || !label
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-')
        {
            return None;
        }
    }

    let tld = labels.last().copied().unwrap_or("");
    let valid_tld = (tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic()))
        || (tld.starts_with("xn--") && tld.len() > 4);
    if !valid_tld {
        return None;
    }

    Some("https")
}

pub(crate) fn normalize_user_navigation_input(raw: &str, search_engine: &str) -> Result<Url, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Enter a URL or search query.".to_string());
    }

    let lower = trimmed.to_ascii_lowercase();
    if matches!(lower.as_str(), "@passwords" | "@p") {
        return Url::parse("navigator://passwords").map_err(|_| "Invalid URL.".to_string());
    }
    if matches!(lower.as_str(), "@bookmarks" | "@b") {
        return Url::parse("navigator://bookmarks").map_err(|_| "Invalid URL.".to_string());
    }
    if matches!(lower.as_str(), "@history" | "@h") {
        return Url::parse("navigator://history").map_err(|_| "Invalid URL.".to_string());
    }
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let parsed = Url::parse(trimmed).map_err(|_| "Enter a valid URL.".to_string())?;
        return Ok(parsed);
    }

    if !trimmed.chars().any(char::is_whitespace) && trimmed.contains("://") {
        return Err("Only HTTP and HTTPS URLs are supported.".to_string());
    }

    if let Some((_kw, _label, _q, target_url)) = crate::suggestions::resolve_search_shortcut(trimmed)
    {
        if let Ok(parsed) = Url::parse(&target_url) {
            return Ok(parsed);
        }
    }

    if let Some(scheme) = is_likely_host_or_url(trimmed) {
        let candidate = format!("{scheme}://{trimmed}");
        if let Ok(parsed) = Url::parse(&candidate) {
            if parsed.host_str().is_some() {
                return Ok(parsed);
            }
        }
    }

    BrowserSettings::build_search_url(search_engine, trimmed)
}


// ── Cache Size Limit Enforcement ──────────────────────────────────────────────

pub(crate) fn dir_size_bytes(path: &Path) -> u64 {
    let mut total: u64 = 0;
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_file() {
            total = total.saturating_add(meta.len());
        } else if meta.is_dir() {
            total = total.saturating_add(dir_size_bytes(&entry.path()));
        }
    }
    total
}

pub(crate) fn enforce_cache_size_limit_async(app: AppHandle, limit_mb: u32) {
    if limit_mb == 0 {
        return;
    }
    let limit_bytes = (limit_mb as u64).saturating_mul(1024 * 1024);
    tauri::async_runtime::spawn(async move {
        let exceeds = tokio::task::spawn_blocking(move || {
            let Some(home) = std::env::var_os("HOME") else {
                return false;
            };
            let home_path = PathBuf::from(home);
            let candidates = [
                home_path.join("Library/Caches/com.navigator.desktop"),
                home_path.join("Library/WebKit/com.navigator.desktop/NetworkCache"),
            ];
            let mut total: u64 = 0;
            for dir in candidates {
                total = total.saturating_add(dir_size_bytes(&dir));
                if total > limit_bytes {
                    return true;
                }
            }
            false
        })
        .await
        .unwrap_or(false);

        if exceeds {
            let rx = crate::native::clear_website_data_native(&app, None, true);
            let _ = tokio::time::timeout(std::time::Duration::from_secs(10), rx).await;
        }
    });
}

// ── Per-Site Zoom, DevTools, Reader Mode, Pinned Tabs, Tab Menu & Bookmarks I/O ──

pub(crate) fn step_active_tab_zoom_in_window(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    delta: i32,
) -> Result<ChromeStateSnapshot, String> {
    let (tab_id, tab_url, current_zoom, default_zoom, is_private) = {
        let guard = state.inner.read().unwrap();
        let Some(win) = guard.window(win_id) else {
            return Err("Window not found.".to_string());
        };
        let Some(tab) = win.active_tab() else {
            return Ok(state.snapshot_for_window(win_id));
        };
        if !tab.is_web() {
            return Ok(state.snapshot_for_window(win_id));
        }
        (
            tab.id.clone(),
            tab.url.clone(),
            tab.zoom,
            guard.browser_settings.default_zoom,
            win.is_private,
        )
    };

    let is_pdf = is_tab_pdf_viewer_target(&tab_id, &tab_url);
    if is_pdf {
        crate::native::native_pdf_step_zoom(app, win_id, delta);
        return Ok(state.snapshot_for_window(win_id));
    }

    let next_zoom = crate::storage::step_zoom_level(current_zoom, delta);
    let is_pdf = is_tab_pdf_viewer_target(&tab_id, &tab_url);
    if is_pdf {
        crate::native::native_pdf_set_zoom(app, win_id, crate::native::PdfZoomMode::Actual, Some(1.0));
        return Ok(state.snapshot_for_window(win_id));
    }

    if !is_private {
        state.site_zoom.set_for_url(&tab_url, next_zoom, default_zoom);
    }
    {
        let mut guard = state.inner.write().unwrap();
        if let Some(tab) = guard.tab_by_id_mut(&tab_id) {
            tab.zoom = next_zoom;
        }
    }
    if let Some(wv) = app.get_webview(&tab_id) {
        crate::native::set_webview_page_zoom_native(&wv, next_zoom);
    }
    crate::webext::notify_tab_properties_changed_native(
        app,
        tab_id,
        crate::webext::tab_props::ZOOM_FACTOR,
    );
    let snap = state.snapshot_for_window(win_id);
    emit_chrome_state_snapshot_for_window(app, state, win_id, &snap);
    Ok(snap)
}

pub(crate) fn reset_active_tab_zoom_in_window(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
) -> Result<ChromeStateSnapshot, String> {
    let (tab_id, tab_url, default_zoom, is_private) = {
        let guard = state.inner.read().unwrap();
        let Some(win) = guard.window(win_id) else {
            return Err("Window not found.".to_string());
        };
        let Some(tab) = win.active_tab() else {
            return Ok(state.snapshot_for_window(win_id));
        };
        if !tab.is_web() {
            return Ok(state.snapshot_for_window(win_id));
        }
        (
            tab.id.clone(),
            tab.url.clone(),
            guard.browser_settings.default_zoom,
            win.is_private,
        )
    };

    let is_pdf = is_tab_pdf_viewer_target(&tab_id, &tab_url);
    if is_pdf {
        crate::native::native_pdf_set_zoom(app, win_id, crate::native::PdfZoomMode::Actual, Some(1.0));
        return Ok(state.snapshot_for_window(win_id));
    }

    if !is_private {
        state.site_zoom.reset_for_url(&tab_url);
    }
    {
        let mut guard = state.inner.write().unwrap();
        if let Some(tab) = guard.tab_by_id_mut(&tab_id) {
            tab.zoom = default_zoom;
        }
    }
    if let Some(wv) = app.get_webview(&tab_id) {
        crate::native::set_webview_page_zoom_native(&wv, default_zoom);
    }
    crate::webext::notify_tab_properties_changed_native(
        app,
        tab_id,
        crate::webext::tab_props::ZOOM_FACTOR,
    );
    let snap = state.snapshot_for_window(win_id);
    emit_chrome_state_snapshot_for_window(app, state, win_id, &snap);
    Ok(snap)
}

pub(crate) fn open_devtools_in_window(app: &AppHandle, state: &Arc<AppState>, win_id: &str) {
    let active_tab_id = {
        let guard = state.inner.read().unwrap();
        guard
            .window(win_id)
            .and_then(|w| w.active_tab())
            .filter(|t| t.is_web())
            .map(|t| t.id.clone())
    };
    if let Some(tid) = active_tab_id {
        if let Some(wv) = app.get_webview(&tid) {
            crate::native::open_web_inspector_native(&wv);
        }
    }
}

pub(crate) async fn toggle_reader_mode_in_window(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
) -> Result<Value, String> {
    let tab_id = {
        let guard = state.inner.read().unwrap();
        guard
            .window(win_id)
            .and_then(|w| w.active_tab())
            .filter(|t| t.is_web())
            .map(|t| t.id.clone())
    };
    let Some(tid) = tab_id else {
        return Ok(json!({ "ok": false, "active": false }));
    };
    if let Some(wv) = app.get_webview(&tid) {
        let _ = wv.eval(crate::scripts::reader_mode_script());
    }
    let res = eval_tab_dispatch(
        app,
        state,
        &tid,
        json!({ "type": "TOGGLE_READER_MODE" }),
        true,
    )
    .await?;
    let active = res.get("active").and_then(|v| v.as_bool()).unwrap_or(false);
    {
        let mut guard = state.inner.write().unwrap();
        if let Some(tab) = guard.tab_by_id_mut(&tid) {
            tab.reader_mode = active;
        }
    }
    crate::webext::notify_tab_properties_changed_native(
        app,
        tid,
        crate::webext::tab_props::READER_MODE,
    );
    emit_chrome_state_for_window(app, state, win_id);
    Ok(res)
}

pub(crate) fn pin_tab_by_id(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
    pinned: bool,
) -> Result<ChromeStateSnapshot, String> {
    let (win_id, changed) = {
        let mut guard = state.inner.write().unwrap();
        let Some(wid) = guard.window_id_for_tab(tab_id) else {
            return Err("Tab not found.".to_string());
        };
        let changed = guard
            .window_mut(&wid)
            .map(|w| w.set_tab_pinned(tab_id, pinned))
            .unwrap_or(false);
        (wid, changed)
    };
    if changed {
        state.persist_session_for_window(&win_id);
        crate::webext::notify_tab_properties_changed_native(
            app,
            tab_id.to_string(),
            crate::webext::tab_props::PINNED,
        );
        let snap = state.snapshot_for_window(&win_id);
        emit_chrome_state_snapshot_for_window(app, state, &win_id, &snap);
        refresh_tab_popover_size_if_visible(app, state, &win_id);
        return Ok(snap);
    }
    Ok(state.snapshot_for_window(&win_id))
}

pub(crate) fn duplicate_tab_by_id(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
) -> Result<ChromeStateSnapshot, String> {
    let (win_id, url_opt) = {
        let guard = state.inner.read().unwrap();
        let Some(wid) = guard.window_id_for_tab(tab_id) else {
            return Err("Tab not found.".to_string());
        };
        let url_opt = guard
            .tab_by_id(tab_id)
            .map(|t| t.url.clone())
            .filter(|u| !u.trim().is_empty());
        (wid, url_opt)
    };
    if let Some(url) = url_opt {
        let _ = open_url_in_new_tab_in_window(app, state, &win_id, &url, true, Some(tab_id))?;
        Ok(state.snapshot_for_window(&win_id))
    } else {
        Ok(create_new_home_tab_in_window(app, state, &win_id))
    }
}

pub(crate) fn close_other_tabs_by_id(
    app: &AppHandle,
    state: &Arc<AppState>,
    keep_tab_id: &str,
) -> Result<ChromeStateSnapshot, String> {
    let (win_id, to_close) = {
        let guard = state.inner.read().unwrap();
        let Some(wid) = guard.window_id_for_tab(keep_tab_id) else {
            return Err("Tab not found.".to_string());
        };
        let ids: Vec<String> = guard
            .window(&wid)
            .map(|w| {
                w.tabs
                    .iter()
                    .filter(|t| t.id != keep_tab_id && !t.pinned)
                    .map(|t| t.id.clone())
                    .collect()
            })
            .unwrap_or_default();
        (wid, ids)
    };
    for id in to_close {
        let _ = close_tab_by_id(app, state, &id);
    }
    Ok(state.snapshot_for_window(&win_id))
}

pub(crate) fn close_tabs_to_right_by_id(
    app: &AppHandle,
    state: &Arc<AppState>,
    anchor_tab_id: &str,
) -> Result<ChromeStateSnapshot, String> {
    let (win_id, to_close) = {
        let guard = state.inner.read().unwrap();
        let Some(wid) = guard.window_id_for_tab(anchor_tab_id) else {
            return Err("Tab not found.".to_string());
        };
        let ids: Vec<String> = guard
            .window(&wid)
            .and_then(|w| {
                let pos = w.tabs.iter().position(|t| t.id == anchor_tab_id)?;
                Some(
                    w.tabs
                        .iter()
                        .skip(pos + 1)
                        .filter(|t| !t.pinned)
                        .map(|t| t.id.clone())
                        .collect(),
                )
            })
            .unwrap_or_default();
        (wid, ids)
    };
    for id in to_close {
        let _ = close_tab_by_id(app, state, &id);
    }
    Ok(state.snapshot_for_window(&win_id))
}

pub(crate) fn can_sleep_tab(state: &AppState, tab_id: &str) -> bool {
    if is_tab_in_pip(tab_id) || is_tab_playing_video(tab_id) || is_tab_in_element_fullscreen(tab_id)
    {
        return false;
    }
    if state.media_remux.has_active_session_for_tab(tab_id) {
        return false;
    }
    if crate::performance::tab_activity_sleep_block_reason(tab_id).is_some() {
        return false;
    }
    let guard = state.inner.read().unwrap();
    let Some(wid) = guard.window_id_for_tab(tab_id) else {
        return false;
    };
    let Some(win) = guard.window(&wid) else {
        return false;
    };
    if win.active_tab_id.as_deref() == Some(tab_id)
        || win.visible_tab_ids().iter().any(|id| id == tab_id)
    {
        return false;
    }
    if !win.created_tab_webviews.contains(tab_id) {
        return false;
    }
    win.tab_by_id(tab_id)
        .is_some_and(|t| t.is_web() && !t.pinned && !t.audible && !t.sleeping)
}

pub(crate) fn sleep_tab_by_id(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
) -> Result<ChromeStateSnapshot, String> {
    if !can_sleep_tab(state, tab_id) {
        let wid = state
            .inner
            .read()
            .unwrap()
            .window_id_for_tab(tab_id)
            .unwrap_or_else(|| state.focused_window_id());
        return Ok(state.snapshot_for_window(&wid));
    }
    let win_id = {
        let mut guard = state.inner.write().unwrap();
        let Some(wid) = guard.window_id_for_tab(tab_id) else {
            return Err("Tab not found.".to_string());
        };
        if let Some(win) = guard.window_mut(&wid) {
            win.created_tab_webviews.remove(tab_id);
            win.tab_lru.retain(|x| x != tab_id);
            if let Some(tab) = win.tab_by_id_mut(tab_id) {
                tab.sleeping = true;
                tab.loading = false;
                tab.progress = 0.0;
                tab.audible = false;
            }
        }
        wid
    };

    clear_webview_frame_cache(tab_id);
    if let Some(wv) = app.get_webview(tab_id) {
        pause_webview_media(&wv);
        crate::native::cleanup_webview_native(&wv);
        crate::webext::notify_tab_webview_detached_native(app, tab_id.to_string());
        let _ = wv.close();
    }

    let snap = state.snapshot_for_window(&win_id);
    emit_chrome_state_snapshot_for_window(app, state, &win_id, &snap);
    Ok(snap)
}

pub(crate) fn sleep_inactive_tabs_tick(app: &AppHandle, state: &Arc<AppState>) {
    let mins = state.inner.read().unwrap().browser_settings.tab_sleep_minutes;
    if mins == 0 {
        return;
    }
    let threshold = std::time::Duration::from_secs((mins as u64).saturating_mul(60));
    let candidates: Vec<String> = {
        let guard = state.inner.read().unwrap();
        let mut out = Vec::new();
        for win in guard.windows.values() {
            let visible_ids = win.visible_tab_ids();
            for tab in &win.tabs {
                if win.active_tab_id.as_deref() == Some(tab.id.as_str())
                    || visible_ids.iter().any(|id| id == &tab.id)
                {
                    continue;
                }
                if !win.created_tab_webviews.contains(&tab.id) {
                    continue;
                }
                if !tab.is_web() || tab.pinned || tab.audible || tab.sleeping {
                    continue;
                }
                let idle_ok = tab
                    .last_active_at
                    .map(|t| t.elapsed() >= threshold)
                    .unwrap_or(false);
                if idle_ok {
                    out.push(tab.id.clone());
                }
            }
        }
        out
    };
    if candidates.is_empty() {
        return;
    }
    let app_main = app.clone();
    let state_main = state.clone();
    let _ = app.run_on_main_thread(move || {
        for tid in candidates {
            if can_sleep_tab(&state_main, &tid) {
                let _ = sleep_tab_by_id(&app_main, &state_main, &tid);
            }
        }
    });
}

pub(crate) fn reopen_closed_tab_at_index_in_window(
    app: &AppHandle,
    state: &Arc<AppState>,
    source_win_id: &str,
    target_win_id: &str,
    closed_index: usize,
) -> Result<ChromeStateSnapshot, String> {
    let closed_opt = {
        let mut guard = state.inner.write().unwrap();
        guard.window_mut(source_win_id).and_then(|w| {
            if w.is_private || closed_index >= w.closed_tabs.len() {
                None
            } else {
                Some(w.closed_tabs.remove(closed_index))
            }
        })
    };
    let Some(closed) = closed_opt else {
        return Ok(state.snapshot_for_window(target_win_id));
    };
    if let Some(page) = InternalPage::from_url(&closed.url) {
        return open_or_focus_internal_page_in_window(app, state, target_win_id, page);
    }
    let _ = open_url_in_new_tab_in_window(app, state, target_win_id, &closed.url, true, None)?;
    Ok(state.snapshot_for_window(target_win_id))
}

pub(crate) fn hard_reload_tab_by_id(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
) -> Result<(), String> {
    let url = {
        let mut guard = state.inner.write().unwrap();
        let tab = guard.tab_by_id_mut(tab_id).ok_or("Tab not found.")?;
        if tab.is_home() || tab.is_internal() {
            return Ok(());
        }
        tab.loading = true;
        tab.progress = 0.08;
        tab.sleeping = false;
        tab.url.clone()
    };
    if let Some(wv) = app.get_webview(tab_id) {
        crate::native::hard_reload_webview_native(&wv, Some(url));
    } else {
        let _ = ensure_tab_webview(app, state, tab_id, &url, true);
    }
    if let Some(wid) = state.inner.read().unwrap().window_id_for_tab(tab_id) {
        let snap = state.snapshot_for_window(&wid);
        emit_chrome_state_snapshot_for_window(app, state, &wid, &snap);
    }
    Ok(())
}

pub(crate) async fn open_view_source_for_tab(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    tab_id: &str,
) -> Result<(), String> {
    let res = eval_tab_dispatch(
        app,
        state,
        tab_id,
        json!({ "type": "GET_PAGE_SOURCE" }),
        true,
    )
    .await?;
    let page_url = res
        .get("url")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let html = res
        .get("html")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let entry_id = uuid::Uuid::new_v4().simple().to_string();
    {
        let mut map = state.view_source_entries.lock().unwrap();
        if map.len() >= 12 {
            if let Some(oldest) = map.keys().next().cloned() {
                map.remove(&oldest);
            }
        }
        map.insert(entry_id.clone(), (page_url, html));
    }
    let url = format!("navigator://view-source?id={entry_id}");
    let _ = open_url_in_new_tab_in_window(app, state, win_id, &url, true, Some(tab_id))?;
    Ok(())
}

pub(crate) async fn save_active_page_as(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
) -> Result<bool, String> {
    let res = eval_tab_dispatch(
        app,
        state,
        tab_id,
        json!({ "type": "GET_PAGE_SOURCE" }),
        true,
    )
    .await?;
    let html = res
        .get("html")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let raw_title = res
        .get("title")
        .and_then(|v| v.as_str())
        .unwrap_or("page")
        .trim();
    let base_name: String = raw_title
        .chars()
        .map(|c| {
            if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
                '_'
            } else {
                c
            }
        })
        .take(80)
        .collect();
    let clean = base_name.trim().trim_matches('.');
    let suggested = if clean.is_empty() {
        "page.html".to_string()
    } else if clean.to_ascii_lowercase().ends_with(".html")
        || clean.to_ascii_lowercase().ends_with(".htm")
    {
        clean.to_string()
    } else {
        format!("{clean}.html")
    };
    let rx = crate::native::pick_save_path_native(app, None, suggested);
    let chosen = tokio::time::timeout(std::time::Duration::from_secs(300), rx)
        .await
        .ok()
        .and_then(|r| r.ok())
        .flatten();
    let Some(path) = chosen else {
        return Ok(false);
    };
    tokio::fs::write(&path, html.as_bytes())
        .await
        .map_err(|e| format!("Could not save page: {e}"))?;
    Ok(true)
}

pub(crate) fn close_tabs_by_ids(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    tab_ids: &[String],
) -> Result<ChromeStateSnapshot, String> {
    for tid in tab_ids {
        let _ = close_tab_by_id(app, state, tid);
    }
    let snap = state.snapshot_for_window(win_id);
    emit_chrome_state_snapshot_for_window(app, state, win_id, &snap);
    Ok(snap)
}

pub(crate) fn pin_tabs_by_ids(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    tab_ids: &[String],
    pinned: bool,
) -> Result<ChromeStateSnapshot, String> {
    for tid in tab_ids {
        let _ = pin_tab_by_id(app, state, tid, pinned);
    }
    let snap = state.snapshot_for_window(win_id);
    emit_chrome_state_snapshot_for_window(app, state, win_id, &snap);
    Ok(snap)
}

pub(crate) fn reload_tabs_by_ids(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    tab_ids: &[String],
) -> Result<ChromeStateSnapshot, String> {
    for tid in tab_ids {
        let _ = reload_tab_by_id(app, state, tid);
    }
    let snap = state.snapshot_for_window(win_id);
    emit_chrome_state_snapshot_for_window(app, state, win_id, &snap);
    Ok(snap)
}

pub(crate) fn duplicate_tabs_by_ids(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    tab_ids: &[String],
) -> Result<ChromeStateSnapshot, String> {
    for tid in tab_ids {
        let _ = duplicate_tab_by_id(app, state, tid);
    }
    let snap = state.snapshot_for_window(win_id);
    emit_chrome_state_snapshot_for_window(app, state, win_id, &snap);
    Ok(snap)
}


// ── Split View Operations (up to 3 panes) ────────────────────────────────────

pub(crate) fn split_tab_with_active_in_window(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    target_tab_id: &str,
) -> Result<ChromeStateSnapshot, String> {
    let webs_to_ensure: Vec<(String, String)> = {
        let mut guard = state.inner.write().unwrap();
        let Some(win) = guard.window_mut(win_id) else {
            return Err("Window not found.".to_string());
        };
        let Some(anchor_id) = win.active_tab().map(|t| t.id.clone()) else {
            return Err("No active tab to split.".to_string());
        };
        win.add_tab_to_split(&anchor_id, target_tab_id)?;
        let visible = win.visible_tab_ids();
        let mut list = Vec::new();
        for vid in visible {
            if let Some(t) = win.tab_by_id_mut(&vid) {
                t.sleeping = false;
                if t.is_web() {
                    list.push((t.id.clone(), t.url.clone()));
                }
            }
        }
        list
    };
    for (tid, url) in webs_to_ensure {
        let _ = ensure_tab_webview(app, state, &tid, &url, true);
    }
    hide_tab_hover_card_now(app, win_id);
    hide_menu_popover_now(app, win_id);
    hide_omnibox_popover_now(app, win_id);
    state.persist_session_for_window(win_id);
    apply_layout_for_window_animated(app, state, win_id);
    let snap = state.snapshot_for_window(win_id);
    emit_chrome_state_snapshot_for_window(app, state, win_id, &snap);
    Ok(snap)
}

pub(crate) fn split_with_new_tab_in_window(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
) -> Result<ChromeStateSnapshot, String> {
    let new_tab_id = {
        let mut guard = state.inner.write().unwrap();
        let fresh_id = guard.allocate_tab_id();
        let Some(win) = guard.window_mut(win_id) else {
            return Err("Window not found.".to_string());
        };
        let Some(anchor_id) = win.active_tab().map(|t| t.id.clone()) else {
            return Err("No active tab to split.".to_string());
        };
        if win.tab_by_id(&anchor_id).is_some_and(|t| t.pinned) {
            return Err("Unpin the tab before opening Split View.".to_string());
        }
        if win
            .active_split_group()
            .is_some_and(|g| g.tab_ids.len() >= crate::state::MAX_SPLIT_PANES)
        {
            return Err("Split View supports up to 3 panes.".to_string());
        }
        let insert_idx = win
            .tabs
            .iter()
            .position(|t| t.id == anchor_id)
            .map(|i| i + 1)
            .unwrap_or(win.tabs.len());
        win.tabs
            .insert(insert_idx, BrowserTab::new_home(fresh_id.clone()));
        win.add_tab_to_split(&anchor_id, &fresh_id)?;
        win.active_tab_id = Some(fresh_id.clone());
        fresh_id
    };
    crate::webext::notify_tab_opened_native(app, new_tab_id.clone(), None, true);
    hide_tab_hover_card_now(app, win_id);
    hide_menu_popover_now(app, win_id);
    hide_omnibox_popover_now(app, win_id);
    hide_find_bar_now(app, state, win_id);
    state.persist_session_for_window(win_id);
    apply_layout_for_window_animated(app, state, win_id);
    let snap = state.snapshot_for_window(win_id);
    emit_chrome_state_snapshot_for_window(app, state, win_id, &snap);
    let bar_lbl = win_wv_label(win_id, "browser-bar");
    if let Some(bar) = app.get_webview(&bar_lbl) {
        let _ = bar.set_focus();
    }
    let _ = app.emit_to(&bar_lbl, "focus-url", ());
    Ok(snap)
}

pub(crate) fn split_selected_tabs_in_window(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    tab_ids: &[String],
) -> Result<ChromeStateSnapshot, String> {
    let webs_to_ensure: Vec<(String, String)> = {
        let mut guard = state.inner.write().unwrap();
        let Some(win) = guard.window_mut(win_id) else {
            return Err("Window not found.".to_string());
        };
        win.split_selected_tabs(tab_ids)?;
        if let Some(first) = tab_ids.first() {
            if win.tab_by_id(first).is_some() {
                win.active_tab_id = Some(first.clone());
            }
        }
        tab_ids
            .iter()
            .filter_map(|id| {
                win.tab_by_id(id)
                    .filter(|t| t.is_web())
                    .map(|t| (t.id.clone(), t.url.clone()))
            })
            .collect()
    };
    for (tid, url) in webs_to_ensure {
        let _ = ensure_tab_webview(app, state, &tid, &url, true);
    }
    hide_tab_hover_card_now(app, win_id);
    hide_menu_popover_now(app, win_id);
    hide_omnibox_popover_now(app, win_id);
    state.persist_session_for_window(win_id);
    apply_layout_for_window_animated(app, state, win_id);
    let snap = state.snapshot_for_window(win_id);
    emit_chrome_state_snapshot_for_window(app, state, win_id, &snap);
    Ok(snap)
}

pub(crate) fn unsplit_tab_in_window(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    tab_id: &str,
    dissolve_all: bool,
) -> Result<ChromeStateSnapshot, String> {
    let changed = {
        let mut guard = state.inner.write().unwrap();
        let Some(win) = guard.window_mut(win_id) else {
            return Err("Window not found.".to_string());
        };
        if dissolve_all {
            win.unsplit_group_for_tab(tab_id)
        } else {
            win.remove_tab_from_split(tab_id)
        }
    };
    if changed {
        hide_tab_hover_card_now(app, win_id);
        state.persist_session_for_window(win_id);
        apply_layout_for_window_animated(app, state, win_id);
    }
    let snap = state.snapshot_for_window(win_id);
    emit_chrome_state_snapshot_for_window(app, state, win_id, &snap);
    Ok(snap)
}

pub(crate) fn move_split_pane_in_window(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    tab_id: &str,
    delta: i32,
) -> Result<ChromeStateSnapshot, String> {
    let changed = {
        let mut guard = state.inner.write().unwrap();
        guard
            .window_mut(win_id)
            .map(|w| w.move_split_pane(tab_id, delta))
            .unwrap_or(false)
    };
    if changed {
        state.persist_session_for_window(win_id);
        apply_layout_for_window_animated(app, state, win_id);
    }
    let snap = state.snapshot_for_window(win_id);
    emit_chrome_state_snapshot_for_window(app, state, win_id, &snap);
    Ok(snap)
}

pub(crate) fn open_url_in_split_view_in_window(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    raw_url: &str,
) -> Result<String, String> {
    let can_split = {
        let guard = state.inner.read().unwrap();
        guard
            .window(win_id)
            .map(|w| {
                let active_pinned = w.active_tab().is_some_and(|t| t.pinned);
                let count = w
                    .active_split_group()
                    .map(|g| g.tab_ids.len())
                    .unwrap_or(1);
                !active_pinned && count < crate::state::MAX_SPLIT_PANES
            })
            .unwrap_or(false)
    };
    if !can_split {
        return open_url_in_new_tab_in_window(app, state, win_id, raw_url, true, None);
    }
    let anchor_id = {
        let guard = state.inner.read().unwrap();
        guard
            .window(win_id)
            .and_then(|w| w.active_tab().map(|t| t.id.clone()))
    };
    let new_tid = open_url_in_new_tab_in_window(
        app,
        state,
        win_id,
        raw_url,
        true,
        anchor_id.as_deref(),
    )?;
    if let Some(aid) = anchor_id {
        let mut guard = state.inner.write().unwrap();
        if let Some(win) = guard.window_mut(win_id) {
            let _ = win.add_tab_to_split(&aid, &new_tid);
            win.active_tab_id = Some(new_tid.clone());
        }
    }
    state.persist_session_for_window(win_id);
    apply_layout_for_window_animated(app, state, win_id);
    emit_chrome_state_for_window(app, state, win_id);
    Ok(new_tid)
}

pub(crate) fn focus_split_pane_by_tab_id(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    tab_id: &str,
) -> bool {
    let changed = {
        let mut guard = state.inner.write().unwrap();
        let Some(win) = guard.window_mut(win_id) else {
            return false;
        };
        let in_active_split = win
            .active_split_group()
            .is_some_and(|g| g.tab_ids.iter().any(|id| id == tab_id));
        if !in_active_split || win.active_tab_id.as_deref() == Some(tab_id) {
            return false;
        }
        win.active_tab_id = Some(tab_id.to_string());
        win.touch_tab_lru(tab_id);
        true
    };
    if changed {
        apply_layout_for_window_animated(app, state, win_id);
        let snap = state.snapshot_for_window(win_id);
        emit_chrome_state_snapshot_for_window(app, state, win_id, &snap);
        crate::webext::notify_tab_activated_native(app, tab_id.to_string());
    }
    changed
}
