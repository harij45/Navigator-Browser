use crate::*;

#[tauri::command]
pub(crate) fn chrome_get_state(
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> ChromeStateSnapshot {
    let win_id = window_id_for_webview(&webview, state.inner());
    state.snapshot_for_window(&win_id)
}

#[tauri::command]
pub(crate) fn chrome_show_browser_home(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> ChromeStateSnapshot {
    let win_id = window_id_for_webview(&webview, state.inner());
    reset_active_tab_to_home_in_window(&app, state.inner(), &win_id)
}

#[tauri::command]
pub(crate) fn chrome_new_tab(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> ChromeStateSnapshot {
    let win_id = window_id_for_webview(&webview, state.inner());
    let snap = create_new_home_tab_in_window(&app, state.inner(), &win_id);
    let bar_lbl = win_wv_label(&win_id, "browser-bar");
    if webview.label() != bar_lbl {
        if let Some(bar) = app.get_webview(&bar_lbl) {
            let _ = bar.set_focus();
        }
        let _ = app.emit_to(&bar_lbl, "focus-url", ());
    }
    snap
}

pub(crate) fn validate_launch_window_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("URL is empty.".to_string());
    }
    if InternalPage::from_url(trimmed).is_some() {
        return Ok(trimmed.to_string());
    }
    let parsed = Url::parse(trimmed).map_err(|_| "Invalid URL.".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(
            "Only http/https or browser internal URLs can be opened in a new window.".to_string(),
        );
    }
    Ok(parsed.to_string())
}

#[tauri::command]
pub(crate) fn chrome_new_window(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    url: Option<String>,
    x: Option<f64>,
    y: Option<f64>,
) -> Result<Value, String> {
    let validated = match url.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
        Some(u) => Some(validate_launch_window_url(u)?),
        None => None,
    };
    let pos = match (x, y) {
        (Some(px), Some(py)) if px.is_finite() && py.is_finite() => Some((px, py)),
        _ => None,
    };
    let win_id = create_browser_window(&app, state.inner(), false, validated.as_deref(), None, pos, false)?;
    Ok(json!({ "ok": true, "windowId": win_id }))
}

#[tauri::command]
pub(crate) fn chrome_new_private_window(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    url: Option<String>,
    x: Option<f64>,
    y: Option<f64>,
) -> Result<Value, String> {
    let validated = match url.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
        Some(u) => Some(validate_launch_window_url(u)?),
        None => None,
    };
    let pos = match (x, y) {
        (Some(px), Some(py)) if px.is_finite() && py.is_finite() => Some((px, py)),
        _ => None,
    };
    let win_id = create_browser_window(&app, state.inner(), true, validated.as_deref(), None, pos, false)?;
    Ok(json!({ "ok": true, "windowId": win_id }))
}

#[tauri::command]
pub(crate) fn chrome_move_tab(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
    to_index: usize,
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let moved = {
        let mut guard = state.inner.write().unwrap();
        guard
            .window_mut(&win_id)
            .map(|w| w.move_tab(tab_id.trim(), to_index))
            .unwrap_or(false)
    };
    if moved {
        state.persist_session_for_window(&win_id);
        let snap = state.snapshot_for_window(&win_id);
        emit_chrome_state_snapshot_for_window(&app, state.inner(), &win_id, &snap);
        refresh_tab_popover_size_if_visible(&app, state.inner(), &win_id);
        return Ok(snap);
    }
    Ok(state.snapshot_for_window(&win_id))
}

#[tauri::command]
pub(crate) fn chrome_detach_tab_to_new_window(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
    screen_x: Option<f64>,
    screen_y: Option<f64>,
) -> Result<ChromeStateSnapshot, String> {
    clear_tab_drop_highlight(&app);
    let source_win_id = window_id_for_webview(&webview, state.inner());
    let tid = tab_id.trim().to_string();
    let (is_private, tab_clone) = {
        let guard = state.inner.read().unwrap();
        let Some(win) = guard.window(&source_win_id) else {
            return Ok(state.snapshot_for_window(&source_win_id));
        };
        if win.tabs.len() <= 1 {
            return Ok(state.snapshot_for_window(&source_win_id));
        }
        let Some(tab) = win.tab_by_id(&tid) else {
            return Err("Tab not found.".to_string());
        };
        (win.is_private, tab.clone())
    };

    let pos = match (screen_x, screen_y) {
        (Some(sx), Some(sy)) if sx.is_finite() && sy.is_finite() => {
            Some(((sx - 200.0).max(20.0), (sy - 20.0).max(28.0)))
        }
        _ => None,
    };

    // Close tab in source window first (so the tab webview ID is freed if reused, or assign a fresh ID)
    let source_snap = close_tab_by_id_internal(&app, state.inner(), &tid, false)?;
    let _ = create_browser_window(&app, state.inner(), is_private, None, Some(tab_clone), pos, false)?;
    Ok(source_snap)
}

#[tauri::command]
pub(crate) fn chrome_find_tab_drop_target(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    screen_x: f64,
    screen_y: f64,
) -> Value {
    let source_win_id = window_id_for_webview(&webview, state.inner());
    match find_tab_drop_target(&app, state.inner(), &source_win_id, screen_x, screen_y, true) {
        Some((target_id, insert_index)) => json!({
            "targetWindowId": target_id,
            "insertIndex": insert_index,
        }),
        None => Value::Null,
    }
}

#[tauri::command]
pub(crate) fn chrome_clear_tab_drop_highlight(app: AppHandle) {
    clear_tab_drop_highlight(&app);
}

#[tauri::command]
pub(crate) fn chrome_merge_tab_into_window(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
    target_window_id: String,
    insert_index: Option<usize>,
) -> Result<ChromeStateSnapshot, String> {
    clear_tab_drop_highlight(&app);
    let source_win_id = window_id_for_webview(&webview, state.inner());
    merge_tab_into_window(
        &app,
        state.inner(),
        &source_win_id,
        tab_id.trim(),
        target_window_id.trim(),
        insert_index,
    )
}

#[tauri::command]
pub(crate) fn chrome_switch_tab(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
) -> Result<ChromeStateSnapshot, String> {
    let snap = switch_to_tab(&app, state.inner(), &tab_id)?;
    if webview.label() == "performance" {
        if let Some(win) = app.get_window(&snap.window_id) {
            let _ = win.unminimize();
            let _ = win.show();
            let _ = win.set_focus();
        }
    }
    Ok(snap)
}

#[tauri::command]
pub(crate) fn chrome_close_tab(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    tab_id: Option<String>,
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let target = match tab_id {
        Some(id) if !id.trim().is_empty() => id,
        _ => {
            let guard = state.inner.read().unwrap();
            match guard.window(&win_id).and_then(|w| w.active_tab()) {
                Some(t) => t.id.clone(),
                None => return Ok(state.snapshot_for_window(&win_id)),
            }
        }
    };
    close_tab_by_id(&app, state.inner(), &target)
}

#[tauri::command]
pub(crate) fn chrome_close_all_tabs(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> ChromeStateSnapshot {
    let win_id = window_id_for_webview(&webview, state.inner());
    hide_tab_popover_now(&app, &win_id);
    hide_menu_popover_now(&app, &win_id);
    hide_omnibox_popover_now(&app, &win_id);
    hide_find_bar_now(&app, state.inner(), &win_id);
    reset_all_browser_tabs_to_home_in_window(&app, state.inner(), &win_id);
    state.snapshot_for_window(&win_id)
}

#[tauri::command]
pub(crate) fn chrome_reopen_closed_tab(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    closed_index: Option<usize>,
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let snap = if let Some(idx) = closed_index {
        reopen_closed_tab_at_index_in_window(&app, state.inner(), &win_id, &win_id, idx)?
    } else {
        reopen_closed_tab_in_window(&app, state.inner(), &win_id)?
    };
    emit_to_all_windows_chrome(&app, state.inner(), "browser-history", "history-updated", ());
    Ok(snap)
}

#[tauri::command]
pub(crate) async fn chrome_show_closed_tabs_menu(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let entries: Vec<crate::native::ClosedTabMenuEntry> = {
        let guard = state.inner.read().unwrap();
        guard
            .window(&win_id)
            .filter(|w| !w.is_private)
            .map(|w| {
                w.closed_tabs
                    .iter()
                    .enumerate()
                    .rev()
                    .take(10)
                    .map(|(idx, ct)| crate::native::ClosedTabMenuEntry {
                        title: ct.title.clone(),
                        url: ct.url.clone(),
                        closed_index: idx,
                    })
                    .collect()
            })
            .unwrap_or_default()
    };

    let rx = crate::native::show_closed_tabs_menu_native(&webview, entries);
    let action = rx.await.ok().flatten();
    match action {
        Some(crate::native::ClosedTabMenuAction::ReopenLast) => {
            reopen_closed_tab_in_window(&app, state.inner(), &win_id)
        }
        Some(crate::native::ClosedTabMenuAction::Reopen(closed_idx)) => {
            reopen_closed_tab_at_index_in_window(&app, state.inner(), &win_id, &win_id, closed_idx)
        }
        Some(crate::native::ClosedTabMenuAction::ClearAll) => {
            {
                let mut guard = state.inner.write().unwrap();
                if let Some(w) = guard.window_mut(&win_id) {
                    w.closed_tabs.clear();
                }
            }
            let snap = state.snapshot_for_window(&win_id);
            emit_chrome_state_snapshot_for_window(&app, state.inner(), &win_id, &snap);
            Ok(snap)
        }
        None => Ok(state.snapshot_for_window(&win_id)),
    }
}

#[tauri::command]
pub(crate) fn chrome_select_tab_index(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    index: usize,
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    select_tab_by_shortcut_index_in_window(&app, state.inner(), &win_id, index)
}

#[tauri::command]
pub(crate) fn chrome_resize_menu_popover(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    height: f64,
) -> Result<(), String> {
    if !webview.label().ends_with("menu-popover") {
        return Err("Only the menu popover can resize itself.".to_string());
    }
    let win_id = window_id_for_webview(&webview, state.inner());
    if height.is_finite() {
        crate::resize_menu_popover_to_height(&app, &win_id, height);
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn chrome_toggle_menu_popover(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    toggle_menu_popover(&app, state.inner(), &win_id);
}

#[tauri::command]
pub(crate) fn chrome_hide_menu_popover(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    hide_menu_popover_now(&app, &win_id);
}

#[tauri::command]
pub(crate) fn chrome_get_web_extensions_status(state: State<'_, Arc<AppState>>) -> Value {
    build_extensions_page_payload(state.inner())
}

#[tauri::command]
pub(crate) fn chrome_get_extension_diagnostics(id: Option<String>) -> Value {
    let entries = crate::webext::get_extension_diagnostics_native(id.as_deref());
    json!({ "diagnostics": entries })
}

#[tauri::command]
pub(crate) fn chrome_clear_extension_diagnostics(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Value {
    crate::webext::clear_extension_diagnostics_native(&id);
    emit_extensions_updated(&app, state.inner());
    json!({ "ok": true, "diagnostics": crate::webext::get_extension_diagnostics_native(None) })
}

#[tauri::command]
pub(crate) async fn chrome_get_menu_extensions(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let rx = crate::webext::list_menu_extensions_native(&app);
    let extensions = tokio::time::timeout(std::time::Duration::from_secs(3), rx)
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or_else(crate::webext::cached_menu_extensions);
    let app_main = app.clone();
    let count = extensions.len();
    let _ = app.run_on_main_thread(move || {
        resize_menu_popover_if_visible(&app_main, &win_id, count);
    });
    Ok(json!({ "extensions": extensions }))
}

#[tauri::command]
pub(crate) fn chrome_open_extension_popup(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    id: String,
    anchor_x: Option<f64>,
) -> Result<(), String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    hide_menu_popover_now(&app, &win_id);
    crate::webext::open_extension_popup_native(&app, id, anchor_x)
}

#[tauri::command]
pub(crate) fn chrome_open_extension_options(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<(), String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    hide_menu_popover_now(&app, &win_id);
    crate::webext::open_extension_options_native(&app, id)
}

pub(crate) async fn persist_and_sync_installed_extension(
    app: &AppHandle,
    state: &Arc<AppState>,
    mut record: crate::settings::WebExtensionRecord,
) -> Result<(crate::settings::WebExtensionRecord, crate::native::WebExtensionRuntimeStatus), String> {
    let (replaced_paths, updated) = {
        let mut guard = state.inner.write().unwrap();
        let mut old_paths: Vec<String> = Vec::new();
        let mut preserved_pinned = false;
        if !record.store_id.trim().is_empty() && !record.store_source.trim().is_empty() {
            guard.browser_settings.extensions.web_extensions.retain(|existing| {
                let same_store = existing.store_source.eq_ignore_ascii_case(&record.store_source)
                    && existing.store_id.eq_ignore_ascii_case(&record.store_id);
                if same_store {
                    old_paths.push(existing.path.clone());
                    preserved_pinned = preserved_pinned || existing.pinned;
                    false
                } else {
                    true
                }
            });
        }
        record.pinned = preserved_pinned;
        guard.browser_settings.extensions.experimental_web_extensions = true;
        guard
            .browser_settings
            .extensions
            .web_extensions
            .push(record.clone());
        guard.browser_settings.sanitize();
        (old_paths, guard.browser_settings.clone())
    };
    save_browser_settings(&state.data_dir, &updated)?;
    let runtime = sync_web_extensions_async(app.clone(), state.clone()).await;
    for old_rel in replaced_paths {
        crate::webext::remove_web_extension_package(&state.data_dir, &old_rel);
    }
    emit_to_all_windows_chrome(
        app,
        state,
        "browser-settings",
        "settings-updated",
        build_settings_payload(state),
    );
    Ok((record, runtime))
}

pub(crate) async fn install_store_extension_from_url(
    app: &AppHandle,
    state: &Arc<AppState>,
    raw_input: &str,
) -> Result<(crate::settings::WebExtensionRecord, crate::native::WebExtensionRuntimeStatus), String> {
    let record = crate::webext::download_and_install_store_extension(
        state.data_dir.clone(),
        raw_input.to_string(),
    )
    .await?;
    persist_and_sync_installed_extension(app, state, record).await
}

#[tauri::command]
pub(crate) async fn chrome_install_web_extension_url(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    url: String,
) -> Result<Value, String> {
    let (record, runtime) =
        install_store_extension_from_url(&app, state.inner(), &url).await?;
    Ok(json!({
        "ok": true,
        "extension": record,
        "runtime": runtime,
    }))
}

#[tauri::command]
pub(crate) async fn chrome_install_web_extension(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    let rx = crate::webext::pick_web_extension_source_native(&app);
    let picked = tokio::time::timeout(std::time::Duration::from_secs(120), rx)
        .await
        .ok()
        .and_then(|r| r.ok())
        .flatten();
    let Some(source_path) = picked else {
        return Ok(json!({ "ok": true, "picked": false }));
    };

    let data_dir = state.data_dir.clone();
    let record = tokio::task::spawn_blocking(move || {
        crate::webext::install_web_extension_package(&data_dir, &source_path)
    })
    .await
    .map_err(|e| e.to_string())??;

    let (record, runtime) =
        persist_and_sync_installed_extension(&app, state.inner(), record).await?;
    Ok(json!({
        "ok": true,
        "picked": true,
        "extension": record,
        "runtime": runtime,
    }))
}

#[tauri::command]
pub(crate) async fn chrome_toggle_web_extension(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
    enabled: bool,
) -> Result<Value, String> {
    let updated = {
        let mut guard = state.inner.write().unwrap();
        let Some(ext) = guard
            .browser_settings
            .extensions
            .web_extensions
            .iter_mut()
            .find(|e| e.id == id)
        else {
            return Err("Extension not found.".to_string());
        };
        ext.enabled = enabled;
        if enabled {
            guard.browser_settings.extensions.experimental_web_extensions = true;
        }
        guard.browser_settings.sanitize();
        guard.browser_settings.clone()
    };
    save_browser_settings(&state.data_dir, &updated)?;
    let runtime = sync_web_extensions_async(app.clone(), state.inner().clone()).await;
    emit_to_all_windows_chrome(
        &app,
        state.inner(),
        "browser-settings",
        "settings-updated",
        build_settings_payload(state.inner()),
    );
    Ok(json!({
        "ok": true,
        "runtime": runtime,
    }))
}

#[tauri::command]
pub(crate) async fn chrome_reload_web_extension(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<Value, String> {
    let (enabled, experimental) = {
        let guard = state.inner.read().unwrap();
        (
            guard
                .browser_settings
                .extensions
                .web_extensions
                .iter()
                .any(|e| e.id == id && e.enabled),
            guard.browser_settings.extensions.experimental_web_extensions,
        )
    };
    if !experimental || !enabled {
        return Err("Extension is not enabled.".to_string());
    }
    crate::webext::unload_extension_context_native(&app, id.clone())?;
    let runtime = sync_web_extensions_async(app.clone(), state.inner().clone()).await;
    emit_to_all_windows_chrome(
        &app,
        state.inner(),
        "browser-settings",
        "settings-updated",
        build_settings_payload(state.inner()),
    );
    Ok(json!({
        "ok": true,
        "runtime": runtime,
    }))
}

#[tauri::command]
pub(crate) async fn chrome_set_extension_private_access(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
    allowed: bool,
) -> Result<Value, String> {
    let updated = {
        let mut guard = state.inner.write().unwrap();
        let Some(ext) = guard
            .browser_settings
            .extensions
            .web_extensions
            .iter_mut()
            .find(|e| e.id == id)
        else {
            return Err("Extension not found.".to_string());
        };
        if ext.allowed_in_private == allowed {
            return Ok(json!({ "ok": true, "changed": false }));
        }
        ext.allowed_in_private = allowed;
        guard.browser_settings.sanitize();
        guard.browser_settings.clone()
    };
    save_browser_settings(&state.data_dir, &updated)?;
    // Reload the context so WebKit applies the new private-data access to
    // content-script injection and extension APIs.
    crate::webext::unload_extension_context_native(&app, id.clone())?;
    let runtime = sync_web_extensions_async(app.clone(), state.inner().clone()).await;
    emit_to_all_windows_chrome(
        &app,
        state.inner(),
        "browser-settings",
        "settings-updated",
        build_settings_payload(state.inner()),
    );
    Ok(json!({ "ok": true, "changed": true, "runtime": runtime }))
}

#[tauri::command]
pub(crate) async fn chrome_remove_web_extension(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<Value, String> {
    let (removed_path, updated) = {
        let mut guard = state.inner.write().unwrap();
        let path_opt = guard
            .browser_settings
            .extensions
            .web_extensions
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.path.clone());
        guard
            .browser_settings
            .extensions
            .web_extensions
            .retain(|e| e.id != id);
        guard.browser_settings.sanitize();
        (path_opt, guard.browser_settings.clone())
    };
    save_browser_settings(&state.data_dir, &updated)?;
    let runtime = sync_web_extensions_async(app.clone(), state.inner().clone()).await;
    if let Some(rel) = removed_path {
        crate::webext::remove_web_extension_package(&state.data_dir, &rel);
    }
    emit_to_all_windows_chrome(
        &app,
        state.inner(),
        "browser-settings",
        "settings-updated",
        build_settings_payload(state.inner()),
    );
    Ok(json!({
        "ok": true,
        "runtime": runtime,
        "extensionsState": build_extensions_page_payload(state.inner()),
    }))
}

#[tauri::command]
pub(crate) async fn chrome_pin_web_extension(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
    pinned: bool,
) -> Result<Value, String> {
    let updated = {
        let mut guard = state.inner.write().unwrap();
        let Some(ext) = guard
            .browser_settings
            .extensions
            .web_extensions
            .iter_mut()
            .find(|e| e.id == id)
        else {
            return Err("Extension not found.".to_string());
        };
        ext.pinned = pinned;
        guard.browser_settings.sanitize();
        guard.browser_settings.clone()
    };
    save_browser_settings(&state.data_dir, &updated)?;
    crate::webext::refresh_menu_extensions_native(&app);
    emit_extensions_updated(&app, state.inner());
    emit_to_all_windows_chrome(
        &app,
        state.inner(),
        "browser-settings",
        "settings-updated",
        build_settings_payload(state.inner()),
    );
    Ok(json!({
        "ok": true,
        "extensionsState": build_extensions_page_payload(state.inner()),
    }))
}

#[tauri::command]
pub(crate) async fn chrome_set_web_extensions_enabled(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    enabled: bool,
) -> Result<Value, String> {
    let updated = {
        let mut guard = state.inner.write().unwrap();
        guard.browser_settings.extensions.experimental_web_extensions = enabled;
        guard.browser_settings.sanitize();
        guard.browser_settings.clone()
    };
    save_browser_settings(&state.data_dir, &updated)?;
    let runtime = sync_web_extensions_async(app.clone(), state.inner().clone()).await;
    emit_to_all_windows_chrome(
        &app,
        state.inner(),
        "browser-settings",
        "settings-updated",
        build_settings_payload(state.inner()),
    );
    Ok(json!({
        "ok": true,
        "runtime": runtime,
        "extensionsState": build_extensions_page_payload(state.inner()),
    }))
}

#[tauri::command]
pub(crate) fn chrome_open_internal_page(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    page: String,
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let raw = page.trim().to_ascii_lowercase();
    let (base, section) = match raw.split_once('#') {
        Some((b, s)) => (b, Some(s.to_string())),
        None => (raw.as_str(), None),
    };
    let target = match base {
        "history" | "navigator://history" => InternalPage::History,
        "bookmarks" | "navigator://bookmarks" => InternalPage::Bookmarks,
        "passwords" | "navigator://passwords" => InternalPage::Passwords,
        "about" | "navigator://about" => {
            open_or_focus_about_window(&app, state.inner(), false)?;
            return Ok(state.snapshot_for_window(&win_id));
        }
        "extensions" | "navigator://extensions" => InternalPage::Extensions,
        "settings" | "navigator://settings" => InternalPage::Settings,
        _ => return Err("Unknown internal page.".to_string()),
    };
    let snap = open_or_focus_internal_page_in_window(&app, state.inner(), &win_id, target)?;
    if target == InternalPage::Settings {
        if let Some(sec) = section {
            let _ = app.emit_to(
                win_wv_label(&win_id, target.webview_label()),
                "settings-scroll-section",
                sec,
            );
        }
    }
    Ok(snap)
}

#[tauri::command]
pub(crate) fn chrome_open_url(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    url: String,
    new_tab: Option<bool>,
    background: Option<bool>,
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    if new_tab.unwrap_or(false) {
        let after = state
            .inner
            .read()
            .unwrap()
            .window(&win_id)
            .and_then(|w| w.active_tab_id.clone());
        let _ = open_url_in_new_tab_in_window(
            &app,
            state.inner(),
            &win_id,
            &url,
            !background.unwrap_or(false),
            after.as_deref(),
        )?;
        Ok(state.snapshot_for_window(&win_id))
    } else {
        navigate_input_in_window(&app, state.inner(), &win_id, url)
    }
}

#[tauri::command]
pub(crate) fn chrome_toggle_tab_mute(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    tab_id: Option<String>,
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let target_and_muted = {
        let mut guard = state.inner.write().unwrap();
        let target_id = match tab_id {
            Some(id) if !id.trim().is_empty() => id,
            _ => match guard.window(&win_id).and_then(|w| w.active_tab()) {
                Some(t) => t.id.clone(),
                None => return Ok(state.snapshot_for_window(&win_id)),
            },
        };
        if let Some(tab) = guard.tab_by_id_mut(&target_id) {
            if tab.is_home() {
                tab.muted = false;
                tab.audible = false;
                None
            } else {
                tab.muted = !tab.muted;
                Some((target_id, tab.muted))
            }
        } else {
            None
        }
    };
    if let Some((id, next_muted)) = target_and_muted {
        if let Some(wv) = app.get_webview(&id) {
            apply_tab_muted_to_webview(&wv, next_muted);
        }
        crate::webext::notify_tab_properties_changed_native(
            &app,
            id,
            crate::webext::tab_props::MUTED,
        );
    }
    let snap = state.snapshot_for_window(&win_id);
    emit_chrome_state_snapshot_for_window(&app, state.inner(), &win_id, &snap);
    Ok(snap)
}

#[tauri::command]
pub(crate) fn chrome_toggle_tab_pip(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    tab_id: Option<String>,
) -> Result<(), String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let target_id = {
        let guard = state.inner.read().unwrap();
        match tab_id {
            Some(id) if !id.trim().is_empty() => Some(id),
            _ => guard
                .window(&win_id)
                .and_then(|w| w.active_tab())
                .filter(|t| t.is_web())
                .map(|t| t.id.clone()),
        }
    };
    if let Some(tid) = target_id {
        if let Some(wv) = app.get_webview(&tid) {
            crate::native::toggle_picture_in_picture_native(&wv);
        }
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn chrome_close_pip_keep_playing(app: AppHandle, state: State<'_, Arc<AppState>>) -> bool {
    close_active_pip_keep_playing(&app, state.inner())
}

#[tauri::command]
pub(crate) fn chrome_show_tab_popover(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    x: f64,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    {
        let mut map = tab_popover_map().lock().unwrap();
        let st = map.entry(win_id.clone()).or_default();
        st.home_hovered = true;
        st.hide_gen = st.hide_gen.wrapping_add(1);
    }
    position_and_show_tab_popover(&app, state.inner(), &win_id, x, true);
}

#[tauri::command]
pub(crate) fn chrome_hide_tab_popover(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    hide_tab_popover_now(&app, &win_id);
}

#[tauri::command]
pub(crate) fn chrome_tab_popover_hover(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    source: String,
    hovered: bool,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    let is_visible = {
        let mut map = tab_popover_map().lock().unwrap();
        let st = map.entry(win_id.clone()).or_default();
        if source == "popover" {
            st.popover_hovered = hovered;
        } else {
            st.home_hovered = hovered;
        }
        st.hide_gen = st.hide_gen.wrapping_add(1);
        st.visible
    };
    if is_visible && !hovered {
        ensure_hover_popover_watchdog(app, win_id, HoverPopoverKind::TabPopover);
    }
}

#[tauri::command]
pub(crate) fn chrome_cycle_tab(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    delta: i64,
) -> ChromeStateSnapshot {
    let win_id = window_id_for_webview(&webview, state.inner());
    cycle_tab_in_window(&app, state.inner(), &win_id, delta)
}

pub(crate) fn navigate_active_tab_to_url_in_window(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    clean_url: String,
) -> Result<ChromeStateSnapshot, String> {
    let tab_id = {
        let mut guard = state.inner.write().unwrap();
        let active_id = guard
            .ensure_at_least_one_tab_in(win_id)
            .ok_or_else(|| "Window not found.".to_string())?;
        apply_tab_url_metadata(&mut guard, &active_id, &clean_url);
        if let Some(win) = guard.window_mut(win_id) {
            win.active_tab_id = Some(active_id.clone());
        }
        active_id
    };

    prepare_tab_url(app, state, &tab_id, &clean_url, true)?;
    state.persist_session_for_window(win_id);
    let snap = state.snapshot_for_window(win_id);
    emit_chrome_state_snapshot_for_window(app, state, win_id, &snap);
    apply_layout_for_window(app, state, win_id);
    if let Some(wv) = app.get_webview(&tab_id) {
        let _ = wv.set_focus();
    }
    Ok(snap)
}

pub(crate) fn navigate_input_in_window(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    input: String,
) -> Result<ChromeStateSnapshot, String> {
    hide_menu_popover_now(app, win_id);
    hide_omnibox_popover_now(app, win_id);
    hide_find_bar_now(app, state, win_id);
    state.suggestions.cancel_current();
    if let Some(page) = InternalPage::from_url(&input) {
        return open_or_focus_internal_page_in_window(app, state, win_id, page);
    }
    let search_engine = {
        let guard = state.inner.read().unwrap();
        guard.browser_settings.search_engine.clone()
    };
    let parsed = normalize_user_navigation_input(&input, &search_engine)?;
    if let Some(page) = InternalPage::from_url(parsed.as_str()) {
        return open_or_focus_internal_page_in_window(app, state, win_id, page);
    }
    navigate_active_tab_to_url_in_window(app, state, win_id, parsed.to_string())
}

pub(crate) fn navigate_search_in_window(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    query: String,
) -> Result<ChromeStateSnapshot, String> {
    hide_menu_popover_now(app, win_id);
    hide_omnibox_popover_now(app, win_id);
    hide_find_bar_now(app, state, win_id);
    state.suggestions.cancel_current();
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Err("Enter a search query.".to_string());
    }
    let search_engine = {
        let guard = state.inner.read().unwrap();
        guard.browser_settings.search_engine.clone()
    };
    let parsed = BrowserSettings::build_search_url(&search_engine, trimmed)?;
    navigate_active_tab_to_url_in_window(app, state, win_id, parsed.to_string())
}

#[tauri::command]
pub(crate) fn chrome_navigate(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    input: String,
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    navigate_input_in_window(&app, state.inner(), &win_id, input)
}

#[tauri::command]
pub(crate) fn chrome_navigate_search(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    query: String,
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    navigate_search_in_window(&app, state.inner(), &win_id, query)
}

#[tauri::command]
pub(crate) async fn chrome_omnibox_local_suggestions(
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    query: String,
    seq: u64,
) -> Result<crate::suggestions::LocalSuggestionsResult, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    state.suggestions.advance_and_cancel(seq);
    let state_arc = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let (tabs, active_tab_id, is_private, search_engine, search_suggestions_enabled) = {
            let guard = state_arc.inner.read().unwrap();
            let win = guard.window(&win_id);
            (
                win.map(|w| w.tabs.clone()).unwrap_or_default(),
                win.and_then(|w| w.active_tab_id.clone()),
                win.map(|w| w.is_private).unwrap_or(false),
                guard.browser_settings.search_engine.clone(),
                guard.browser_settings.search_suggestions,
            )
        };
        let is_empty_query = query.trim().is_empty();
        // Chrome/Safari/Firefox never surface normal browsing history in private windows.
        let history = if is_private {
            Vec::new()
        } else {
            state_arc.history.all_entries()
        };
        let bookmarks = state_arc.bookmarks.list(None);
        let now = chrono::Utc::now();
        let (items, inline) = crate::suggestions::build_local_suggestions(
            &query,
            &tabs,
            active_tab_id.as_deref(),
            &history,
            &bookmarks,
            now,
        );
        let allow_remote = !is_empty_query
            && search_suggestions_enabled
            && !is_private
            && !crate::suggestions::should_skip_remote_suggestions(&query);
        let label = crate::suggestions::search_engine_label(&search_engine).to_string();
        crate::suggestions::LocalSuggestionsResult {
            seq,
            query,
            is_empty_query,
            items,
            inline,
            allow_remote,
            search_engine,
            search_engine_label: label,
        }
    })
    .await
    .map_err(|e| format!("Suggestion task failed: {e}"))
}

#[tauri::command]
pub(crate) async fn chrome_omnibox_remote_suggestions(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    query: String,
    seq: u64,
) -> Result<crate::suggestions::RemoteSuggestionsResult, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let (search_engine, enabled, is_private, active_web_tab_id) = {
        let guard = state.inner.read().unwrap();
        let win = guard.window(&win_id);
        let active_web = win
            .and_then(|w| w.active_tab())
            .filter(|t| t.is_web())
            .map(|t| t.id.clone());
        (
            guard.browser_settings.search_engine.clone(),
            guard.browser_settings.search_suggestions,
            win.map(|w| w.is_private).unwrap_or(false),
            active_web,
        )
    };

    if !enabled
        || is_private
        || crate::suggestions::should_skip_remote_suggestions(&query)
    {
        return Ok(crate::suggestions::RemoteSuggestionsResult {
            seq,
            query,
            items: Vec::new(),
            stale: false,
        });
    }

    if let Some(tab_id) = active_web_tab_id {
        if let Some(wv) = app.get_webview(&tab_id) {
            let rx = crate::native::is_webview_non_persistent_native(&wv);
            let is_non_persistent = tokio::time::timeout(std::time::Duration::from_millis(80), rx)
                .await
                .ok()
                .and_then(|r| r.ok())
                .unwrap_or(false);
            if is_non_persistent {
                return Ok(crate::suggestions::RemoteSuggestionsResult {
                    seq,
                    query,
                    items: Vec::new(),
                    stale: false,
                });
            }
        }
    }

    Ok(state
        .suggestions
        .fetch_remote_suggestions(&search_engine, &query, seq)
        .await)
}

#[tauri::command]
pub(crate) fn chrome_omnibox_cancel_remote(state: State<'_, Arc<AppState>>) {
    state.suggestions.cancel_current();
}

#[tauri::command]
pub(crate) fn chrome_show_omnibox_popover(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    x: f64,
    width: f64,
    payload: Value,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    let row_count = payload
        .get("items")
        .and_then(|v| v.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    let has_header = payload
        .get("header")
        .and_then(|v| v.as_str())
        .map(|s| !s.trim().is_empty())
        .unwrap_or(false);
    position_and_show_omnibox_popover(&app, &win_id, x, width, row_count, has_header, Some(payload));
}

#[tauri::command]
pub(crate) fn chrome_hide_omnibox_popover(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    state.suggestions.cancel_current();
    hide_omnibox_popover_now(&app, &win_id);
}

#[tauri::command]
pub(crate) fn chrome_omnibox_blur_hide(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    let (hovered, expected_gen) = {
        let mut map = omnibox_popover_map().lock().unwrap();
        let st = map.entry(win_id.clone()).or_default();
        if !st.visible {
            state.suggestions.cancel_current();
            return;
        }
        st.hide_gen = st.hide_gen.wrapping_add(1);
        (st.popover_hovered, st.hide_gen)
    };
    let delay_ms = if hovered { 160 } else { 110 };
    let app_c = app.clone();
    let state_c = state.inner().clone();
    let wid = win_id.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
        let should_hide = {
            let map = omnibox_popover_map().lock().unwrap();
            map.get(&wid)
                .is_some_and(|st| st.visible && st.hide_gen == expected_gen)
        };
        if should_hide {
            state_c.suggestions.cancel_current();
            let app_main = app_c.clone();
            let wid_main = wid.clone();
            let _ = app_c.run_on_main_thread(move || {
                hide_omnibox_popover_now(&app_main, &wid_main);
            });
        }
    });
}

#[tauri::command]
pub(crate) fn chrome_omnibox_hover(
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    hovered: bool,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    let mut map = omnibox_popover_map().lock().unwrap();
    map.entry(win_id).or_default().popover_hovered = hovered;
}

#[tauri::command]
pub(crate) fn chrome_omnibox_highlight(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    index: i64,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    if omnibox_popover_map()
        .lock()
        .unwrap()
        .get(&win_id)
        .is_some_and(|st| st.visible)
    {
        let _ = app.emit_to(
            win_wv_label(&win_id, "omnibox-popover"),
            "omnibox-highlight",
            index,
        );
    }
}

#[tauri::command]
pub(crate) fn chrome_omnibox_pick(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    kind: String,
    url: Option<String>,
    text: Option<String>,
    tab_id: Option<String>,
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    state.suggestions.cancel_current();
    hide_omnibox_popover_now(&app, &win_id);
    let _ = app.emit_to(win_wv_label(&win_id, "browser-bar"), "omnibox-picked", ());

    match kind.trim().to_ascii_lowercase().as_str() {
        "tab" => {
            if let Some(tid) = tab_id.filter(|s| !s.trim().is_empty()) {
                return switch_to_tab(&app, state.inner(), &tid);
            }
            if let Some(u) = url.filter(|s| !s.trim().is_empty()) {
                return navigate_input_in_window(&app, state.inner(), &win_id, u);
            }
            Ok(state.snapshot_for_window(&win_id))
        }
        "search" => {
            if let Some(u) = url.filter(|s| !s.trim().is_empty()) {
                return navigate_input_in_window(&app, state.inner(), &win_id, u);
            }
            let q = text.unwrap_or_default();
            navigate_search_in_window(&app, state.inner(), &win_id, q)
        }
        _ => {
            let target = url.or(text).unwrap_or_default();
            navigate_input_in_window(&app, state.inner(), &win_id, target)
        }
    }
}

#[tauri::command]
pub(crate) fn chrome_go_back(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let tab_id = {
        let guard = state.inner.read().unwrap();
        guard
            .window(&win_id)
            .and_then(|w| w.active_tab())
            .filter(|t| t.is_web())
            .map(|t| t.id.clone())
    };
    let Some(id) = tab_id else {
        return Ok(());
    };
    if let Some(sv) = app.get_webview(&id) {
        crate::native::go_back_webview_native(&sv);
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn chrome_go_forward(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let tab_id = {
        let guard = state.inner.read().unwrap();
        guard
            .window(&win_id)
            .and_then(|w| w.active_tab())
            .filter(|t| t.is_web())
            .map(|t| t.id.clone())
    };
    let Some(id) = tab_id else {
        return Ok(());
    };
    if let Some(sv) = app.get_webview(&id) {
        crate::native::go_forward_webview_native(&sv);
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn chrome_show_nav_history_menu(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    direction: String,
) -> Result<(), String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let tab_id = {
        let guard = state.inner.read().unwrap();
        guard
            .window(&win_id)
            .and_then(|w| w.active_tab())
            .filter(|t| t.is_web())
            .map(|t| t.id.clone())
    };
    let Some(id) = tab_id else {
        return Ok(());
    };
    let is_back = !direction.eq_ignore_ascii_case("forward");
    if let Some(sv) = app.get_webview(&id) {
        crate::native::show_back_forward_menu_native(&sv, is_back);
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn chrome_reload(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let tab_id = {
        let guard = state.inner.read().unwrap();
        guard
            .window(&win_id)
            .and_then(|w| w.active_tab())
            .filter(|t| t.is_web())
            .map(|t| t.id.clone())
    };
    let Some(id) = tab_id else {
        return Ok(());
    };
    reload_tab_by_id(&app, state.inner(), &id)
}

#[tauri::command]
pub(crate) fn chrome_stop_loading(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let tab_id = {
        let mut guard = state.inner.write().unwrap();
        let active = guard
            .window_mut(&win_id)
            .and_then(|w| w.active_tab_mut())
            .filter(|t| t.is_web());
        if let Some(tab) = active {
            tab.loading = false;
            tab.progress = 0.0;
            Some(tab.id.clone())
        } else {
            None
        }
    };
    if let Some(id) = tab_id {
        if let Some(sv) = app.get_webview(&id) {
            crate::native::stop_loading_webview_native(&sv);
        }
        let _ = app.emit_to(
            win_wv_label(&win_id, "browser-bar"),
            "tab-load-progress",
            json!({ "tabId": id, "progress": 0.0, "loading": false }),
        );
    }
    let snap = state.snapshot_for_window(&win_id);
    emit_chrome_state_snapshot_for_window(&app, state.inner(), &win_id, &snap);
    Ok(snap)
}

#[tauri::command]
pub(crate) fn chrome_open_find_bar(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    open_find_bar(&app, state.inner(), &win_id);
}

#[tauri::command]
pub(crate) fn chrome_close_find_bar(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    hide_find_bar_now(&app, state.inner(), &win_id);
}

#[derive(Default, Clone)]
struct PdfFindState {
    query: String,
    match_pages: Vec<usize>,
    active_idx: usize,
}

fn pdf_find_state_map() -> &'static std::sync::Mutex<HashMap<String, PdfFindState>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<HashMap<String, PdfFindState>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

pub(crate) fn clear_pdf_find_state_for_window(win_id: &str) {
    pdf_find_state_map().lock().unwrap().remove(win_id);
}

#[tauri::command]
pub(crate) async fn chrome_find_in_page(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    query: String,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let tab_id = {
        let mut map = find_bar_map().lock().unwrap();
        let st = map.entry(win_id.clone()).or_default();
        st.query = query.clone();
        if let Some(id) = st.tab_id.clone() {
            Some(id)
        } else {
            let guard = state.inner.read().unwrap();
            guard
                .window(&win_id)
                .and_then(|w| w.active_tab())
                .filter(|t| t.is_web())
                .map(|t| t.id.clone())
        }
    };
    let Some(id) = tab_id else {
        return Ok(json!({ "ok": true, "total": 0, "activeIndex": 0 }));
    };

    let tab_is_pdf = {
        let guard = state.inner.read().unwrap();
        guard
            .tab_by_id(&id)
            .filter(|t| t.is_web())
            .is_some_and(|t| is_tab_pdf_viewer_target(&t.id, &t.url))
    };

    if tab_is_pdf {
        let trimmed = query.trim().to_string();
        if trimmed.is_empty() {
            clear_pdf_find_state_for_window(&win_id);
            if let Some(wv) = app.get_webview(&id) {
                let _ = crate::native::find_in_pdf_webview_native(&wv, String::new(), false);
            }
            return Ok(json!({ "ok": true, "total": 0, "activeIndex": 0 }));
        }
        let matches = match resolve_active_pdf_working_path(&app, state.inner(), &win_id).await {
            Ok((_, _, path, _)) => {
                let q_c = trimmed.clone();
                tokio::task::spawn_blocking(move || {
                    crate::native::search_pdf_text_native(&path, &q_c, 200)
                })
                .await
                .ok()
                .and_then(|r| r.ok())
                .unwrap_or_default()
            }
            Err(_) => Vec::new(),
        };
        let pages: Vec<usize> = matches.iter().map(|m| m.page).collect();
        let total = pages.len();
        let first_page = pages.first().copied();
        {
            let mut map = pdf_find_state_map().lock().unwrap();
            map.insert(
                win_id.clone(),
                PdfFindState {
                    query: trimmed.clone(),
                    match_pages: pages,
                    active_idx: 0,
                },
            );
        }
        if let Some(wv) = app.get_webview(&id) {
            let found = tokio::time::timeout(
                std::time::Duration::from_secs(2),
                crate::native::find_in_pdf_webview_native(&wv, trimmed.clone(), false),
            )
            .await
            .ok()
            .and_then(|r| r.ok())
            .unwrap_or(false);
            if total == 0 && !found {
                return Ok(json!({ "ok": true, "total": 0, "activeIndex": 0 }));
            }
        }
        if let Some(pg) = first_page {
            let _ = app.emit_to(
                win_wv_label(&win_id, "pdf-viewer-bar"),
                "pdf-viewer-page",
                json!({ "page": pg }),
            );
            let _ = app.emit_to(
                win_wv_label(&win_id, "pdf-viewer-sidebar"),
                "pdf-viewer-page",
                json!({ "page": pg }),
            );
        }
        return Ok(json!({
            "ok": true,
            "total": total,
            "activeIndex": if total > 0 { 1 } else { 0 }
        }));
    }

    eval_tab_dispatch(
        &app,
        state.inner(),
        &id,
        json!({ "type": "FIND_IN_PAGE", "query": query }),
        true,
    )
    .await
    .or_else(|_| Ok(json!({ "ok": true, "total": 0, "activeIndex": 0 })))
}

#[tauri::command]
pub(crate) async fn chrome_find_step(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    delta: i64,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let tab_id = {
        let map = find_bar_map().lock().unwrap();
        map.get(&win_id).and_then(|st| st.tab_id.clone())
    };
    let Some(id) = tab_id else {
        return Ok(json!({ "ok": true, "total": 0, "activeIndex": 0 }));
    };

    let tab_is_pdf = {
        let guard = state.inner.read().unwrap();
        guard
            .tab_by_id(&id)
            .filter(|t| t.is_web())
            .is_some_and(|t| is_tab_pdf_viewer_target(&t.id, &t.url))
    };

    if tab_is_pdf {
        let backwards = delta < 0;
        let step_info = {
            let mut map = pdf_find_state_map().lock().unwrap();
            map.get_mut(&win_id).map(|st| {
                let total = st.match_pages.len();
                if total > 0 {
                    st.active_idx = if backwards {
                        (st.active_idx + total - 1) % total
                    } else {
                        (st.active_idx + 1) % total
                    };
                }
                let pg = st.match_pages.get(st.active_idx).copied();
                (st.query.clone(), total, st.active_idx, pg)
            })
        };
        let Some((query, total, active_idx, page_opt)) = step_info else {
            return Ok(json!({ "ok": true, "total": 0, "activeIndex": 0 }));
        };
        if query.is_empty() || total == 0 {
            return Ok(json!({ "ok": true, "total": 0, "activeIndex": 0 }));
        }
        if let Some(wv) = app.get_webview(&id) {
            let _ = tokio::time::timeout(
                std::time::Duration::from_secs(2),
                crate::native::find_in_pdf_webview_native(&wv, query, backwards),
            )
            .await;
        }
        if let Some(pg) = page_opt {
            let _ = app.emit_to(
                win_wv_label(&win_id, "pdf-viewer-bar"),
                "pdf-viewer-page",
                json!({ "page": pg }),
            );
            let _ = app.emit_to(
                win_wv_label(&win_id, "pdf-viewer-sidebar"),
                "pdf-viewer-page",
                json!({ "page": pg }),
            );
        }
        return Ok(json!({
            "ok": true,
            "total": total,
            "activeIndex": active_idx + 1
        }));
    }

    eval_tab_dispatch(
        &app,
        state.inner(),
        &id,
        json!({ "type": "FIND_STEP", "delta": delta }),
        true,
    )
    .await
    .or_else(|_| Ok(json!({ "ok": true, "total": 0, "activeIndex": 0 })))
}

fn history_csv_escape(field: &str) -> String {
    if field.contains(',') || field.contains('"') || field.contains('\n') || field.contains('\r') {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

fn format_history_csv(entries: &[crate::storage::HistoryEntry]) -> String {
    let mut out = String::from("title,url,visited_at,visit_count\n");
    for e in entries {
        out.push_str(&history_csv_escape(&e.title));
        out.push(',');
        out.push_str(&history_csv_escape(&e.url));
        out.push(',');
        out.push_str(&history_csv_escape(&e.visited_at));
        out.push(',');
        out.push_str(&e.visit_count.to_string());
        out.push('\n');
    }
    out
}

#[tauri::command]
pub(crate) fn chrome_get_history(
    state: State<'_, Arc<AppState>>,
    query: Option<String>,
    domain: Option<String>,
    offset: Option<usize>,
    limit: Option<usize>,
) -> Value {
    let off = offset.unwrap_or(0);
    let lim = limit.unwrap_or(500).clamp(1, 2_000);
    let (entries, total) = state
        .history
        .query_page(query.as_deref(), domain.as_deref(), off, lim);
    let has_more = off.saturating_add(entries.len()) < total;
    json!({
        "entries": entries,
        "total": total,
        "hasMore": has_more,
        "offset": off,
    })
}

#[tauri::command]
pub(crate) fn chrome_delete_history_entry(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Value {
    let deleted_entries = state.history.delete_many(&[id]);
    let deleted = !deleted_entries.is_empty();
    emit_to_all_windows_chrome(&app, state.inner(), "browser-history", "history-updated", ());
    json!({ "ok": true, "deleted": deleted, "deletedEntries": deleted_entries })
}

#[tauri::command]
pub(crate) fn chrome_delete_history_entries(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    ids: Vec<String>,
) -> Value {
    let deleted_entries = state.history.delete_many(&ids);
    emit_to_all_windows_chrome(&app, state.inner(), "browser-history", "history-updated", ());
    json!({
        "ok": true,
        "deletedCount": deleted_entries.len(),
        "deletedEntries": deleted_entries,
    })
}

#[tauri::command]
pub(crate) fn chrome_delete_history_domain(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    domain: String,
) -> Value {
    let deleted_entries = state.history.delete_domain_returning(&domain);
    emit_to_all_windows_chrome(&app, state.inner(), "browser-history", "history-updated", ());
    json!({
        "ok": true,
        "deletedCount": deleted_entries.len(),
        "deletedEntries": deleted_entries,
    })
}

#[tauri::command]
pub(crate) fn chrome_restore_history_entries(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    entries: Vec<crate::storage::HistoryEntry>,
) -> Value {
    let restored = state.history.restore_entries(&entries);
    emit_to_all_windows_chrome(&app, state.inner(), "browser-history", "history-updated", ());
    json!({ "ok": true, "restored": restored })
}

#[tauri::command]
pub(crate) fn chrome_copy_text(text: String) -> Value {
    crate::native::copy_text_to_clipboard_native(&text);
    json!({ "ok": true })
}

#[tauri::command]
pub(crate) fn chrome_clear_history(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    range: Option<String>,
) -> Value {
    state.history.clear(range.as_deref());
    emit_to_all_windows_chrome(&app, state.inner(), "browser-history", "history-updated", ());
    json!({ "ok": true })
}

#[tauri::command]
pub(crate) async fn chrome_clear_browsing_data(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    range: String,
    clear_history: bool,
    clear_cookies: bool,
    clear_cache: bool,
) -> Result<Value, String> {
    let range_norm = match range.as_str() {
        "hour" | "today" | "today_and_yesterday" | "day" | "week" | "all" => range.as_str(),
        _ => "all",
    };
    if clear_history {
        state.history.clear(Some(range_norm));
        emit_to_all_windows_chrome(&app, state.inner(), "browser-history", "history-updated", ());
    }
    if clear_cookies || clear_cache {
        let since_unix = crate::storage::history_clear_cutoff_utc(Some(range_norm))
            .map(|dt| dt.timestamp());
        let rx = crate::native::clear_browsing_data_native(
            &app,
            clear_cookies,
            clear_cache,
            since_unix,
        );
        let _ = rx.await;
    }
    Ok(json!({
        "ok": true,
        "clearedHistory": clear_history,
        "clearedCookies": clear_cookies,
        "clearedCache": clear_cache,
        "range": range_norm,
    }))
}

#[tauri::command]
pub(crate) fn chrome_get_recently_closed(
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Value {
    let win_id = window_id_for_webview(&webview, state.inner());
    let guard = state.inner.read().unwrap();
    if guard.window(&win_id).is_some_and(|w| w.is_private) {
        return json!({ "tabs": [], "windows": [] });
    }
    let tabs: Vec<Value> = guard
        .window(&win_id)
        .map(|w| {
            w.closed_tabs
                .iter()
                .enumerate()
                .rev()
                .take(15)
                .map(|(idx, ct)| {
                    json!({
                        "closedIndex": idx,
                        "url": ct.url,
                        "title": ct.title,
                        "favicon": ct.favicon,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let windows: Vec<Value> = guard
        .closed_windows
        .iter()
        .rev()
        .take(10)
        .map(|cw| {
            json!({
                "id": cw.id,
                "closedAt": cw.closed_at,
                "tabCount": cw.tabs.len(),
                "tabs": cw.tabs,
            })
        })
        .collect();
    json!({ "tabs": tabs, "windows": windows })
}

#[tauri::command]
pub(crate) fn chrome_reopen_closed_window(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    window_id: String,
) -> Result<Value, String> {
    let closed_win = {
        let mut guard = state.inner.write().unwrap();
        let Some(pos) = guard.closed_windows.iter().position(|w| w.id == window_id) else {
            return Err("Closed window is no longer available.".to_string());
        };
        guard.closed_windows.remove(pos)
    };
    let Some(first) = closed_win.tabs.first() else {
        return Err("Closed window has no tabs.".to_string());
    };
    let new_wid = create_browser_window(
        &app,
        state.inner(),
        false,
        Some(&first.url),
        None,
        None,
        false,
    )?;
    for tab in closed_win.tabs.iter().skip(1) {
        let _ = open_url_in_new_tab_in_window(
            &app,
            state.inner(),
            &new_wid,
            &tab.url,
            false,
            None,
        );
    }
    emit_to_all_windows_chrome(&app, state.inner(), "browser-history", "history-updated", ());
    Ok(json!({ "ok": true, "windowId": new_wid }))
}

#[tauri::command]
pub(crate) async fn chrome_export_history(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    format: String,
    query: Option<String>,
    domain: Option<String>,
) -> Result<Value, String> {
    let is_csv = format.eq_ignore_ascii_case("csv");
    let suggested = if is_csv {
        "navigator-history.csv".to_string()
    } else {
        "navigator-history.json".to_string()
    };
    let rx = crate::native::pick_save_path_native(&app, None, suggested);
    let Some(path) = rx.await.ok().flatten() else {
        return Ok(json!({ "ok": true, "canceled": true }));
    };
    let entries = state
        .history
        .export_entries(query.as_deref(), domain.as_deref());
    let count = entries.len();
    let payload = if is_csv {
        format_history_csv(&entries)
    } else {
        serde_json::to_string_pretty(&entries).map_err(|e| e.to_string())?
    };
    std::fs::write(&path, payload.as_bytes()).map_err(|e| e.to_string())?;
    Ok(json!({
        "ok": true,
        "canceled": false,
        "count": count,
        "path": path.to_string_lossy(),
    }))
}

#[tauri::command]
pub(crate) fn chrome_get_bookmarks(state: State<'_, Arc<AppState>>, query: Option<String>) -> Value {
    let entries = state.bookmarks.list(query.as_deref());
    let folders = state.bookmarks.list_folders();
    json!({ "entries": entries, "folders": folders })
}

#[tauri::command]
pub(crate) fn chrome_create_bookmark_folder(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    name: String,
) -> Result<Value, String> {
    let folder = state.bookmarks.create_folder(&name)?;
    let folders = state.bookmarks.list_folders();
    emit_bookmarks_updated(&app, state.inner());
    emit_chrome_state_all_windows(&app, state.inner());
    Ok(json!({ "ok": true, "folder": folder, "folders": folders }))
}

#[tauri::command]
pub(crate) fn chrome_rename_bookmark_folder(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    old_name: String,
    new_name: String,
) -> Result<Value, String> {
    let (folder, updated) = state.bookmarks.rename_folder(&old_name, &new_name)?;
    let folders = state.bookmarks.list_folders();
    emit_bookmarks_updated(&app, state.inner());
    emit_chrome_state_all_windows(&app, state.inner());
    Ok(json!({ "ok": true, "folder": folder, "updated": updated, "folders": folders }))
}

#[tauri::command]
pub(crate) fn chrome_delete_bookmark_folder(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    name: String,
    delete_bookmarks: Option<bool>,
) -> Result<Value, String> {
    let affected = state
        .bookmarks
        .delete_folder(&name, delete_bookmarks.unwrap_or(false))?;
    let folders = state.bookmarks.list_folders();
    emit_bookmarks_updated(&app, state.inner());
    emit_chrome_state_all_windows(&app, state.inner());
    Ok(json!({ "ok": true, "affected": affected, "folders": folders }))
}

#[tauri::command]
pub(crate) fn chrome_move_bookmark(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
    folder: String,
) -> Result<Value, String> {
    let entry = state.bookmarks.move_to_folder(&id, &folder)?;
    emit_bookmarks_updated(&app, state.inner());
    emit_chrome_state_all_windows(&app, state.inner());
    Ok(json!({ "ok": true, "entry": entry }))
}

#[tauri::command]
pub(crate) fn chrome_set_bookmark_folders(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    url: String,
    title: Option<String>,
    favicon: Option<String>,
    folders: Vec<String>,
) -> Result<Value, String> {
    let entries = state
        .bookmarks
        .set_url_folders(&url, title.as_deref(), favicon, &folders)?;
    let all_folders = state.bookmarks.list_folders();
    emit_bookmarks_updated(&app, state.inner());
    emit_chrome_state_all_windows(&app, state.inner());
    Ok(json!({ "ok": true, "entries": entries, "folders": all_folders }))
}

#[tauri::command]
pub(crate) fn chrome_bulk_bookmarks_action(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    action: String,
    ids: Vec<String>,
    folder: Option<String>,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let id_set: std::collections::HashSet<String> = ids.into_iter().collect();
    if id_set.is_empty() {
        return Ok(json!({ "ok": true, "affected": 0 }));
    }
    let all_entries = state.bookmarks.list(None);
    let selected: Vec<_> = all_entries
        .into_iter()
        .filter(|b| id_set.contains(&b.id))
        .collect();
    let mut affected = 0usize;

    match action.trim() {
        "delete" => {
            let target_ids: Vec<String> = selected.iter().map(|b| b.id.clone()).collect();
            let deleted = state.bookmarks.remove_returning(&target_ids);
            affected = deleted.len();
            emit_bookmarks_updated(&app, state.inner());
            emit_chrome_state_all_windows(&app, state.inner());
            return Ok(json!({ "ok": true, "affected": affected, "deletedEntries": deleted }));
        }
        "move" => {
            let target = folder.as_deref().unwrap_or("Bookmarks");
            for b in &selected {
                if state.bookmarks.move_to_folder(&b.id, target).is_ok() {
                    affected += 1;
                }
            }
            emit_bookmarks_updated(&app, state.inner());
            emit_chrome_state_all_windows(&app, state.inner());
        }
        "copy" => {
            let target = folder.as_deref().unwrap_or("Bookmarks");
            for b in &selected {
                if state
                    .bookmarks
                    .add(&b.url, Some(&b.title), b.favicon.clone(), Some(target))
                    .is_ok()
                {
                    affected += 1;
                }
            }
            emit_bookmarks_updated(&app, state.inner());
            emit_chrome_state_all_windows(&app, state.inner());
        }
        "open" => {
            let mut after = state
                .inner
                .read()
                .unwrap()
                .window(&win_id)
                .and_then(|w| w.active_tab_id.clone());
            for (idx, b) in selected.into_iter().take(20).enumerate() {
                if let Ok(new_id) = open_url_in_new_tab_in_window(
                    &app,
                    state.inner(),
                    &win_id,
                    &b.url,
                    idx == 0,
                    after.as_deref(),
                ) {
                    after = Some(new_id);
                    affected += 1;
                }
            }
        }
        _ => return Err("Unknown bulk bookmark action.".to_string()),
    }

    Ok(json!({ "ok": true, "affected": affected }))
}

#[tauri::command]
pub(crate) async fn chrome_show_bookmark_folder_menu(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    folder: String,
    anchor_x: Option<f64>,
) -> Result<Option<ChromeStateSnapshot>, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let root_folder = crate::storage::normalize_bookmark_folder(&folder);
    if root_folder.is_empty() {
        return Ok(None);
    }
    let all_entries = state.bookmarks.list(None);
    let all_folders = state.bookmarks.list_folders();
    let items: Vec<crate::native::BookmarkFolderMenuItem> = all_entries
        .iter()
        .map(|b| crate::native::BookmarkFolderMenuItem {
            title: b.title.clone(),
            url: b.url.clone(),
            folder: crate::storage::normalize_bookmark_folder(&b.folder),
        })
        .collect();

    let rx = crate::native::show_bookmark_folder_menu_native(
        &webview,
        root_folder,
        items,
        all_folders,
        anchor_x,
    );
    let Some(action) = rx.await.ok().flatten() else {
        return Ok(None);
    };

    match action {
        crate::native::BookmarkFolderMenuAction::OpenUrl { url, new_tab } => {
            if new_tab {
                let after = state
                    .inner
                    .read()
                    .unwrap()
                    .window(&win_id)
                    .and_then(|w| w.active_tab_id.clone());
                let _ = open_url_in_new_tab_in_window(
                    &app,
                    state.inner(),
                    &win_id,
                    &url,
                    true,
                    after.as_deref(),
                )?;
                Ok(Some(state.snapshot_for_window(&win_id)))
            } else {
                let snap = navigate_input_in_window(&app, state.inner(), &win_id, url)?;
                Ok(Some(snap))
            }
        }
        crate::native::BookmarkFolderMenuAction::OpenAllInFolder(target_folder) => {
            let norm = crate::storage::normalize_bookmark_folder(&target_folder);
            let prefix = format!("{norm}/");
            let urls: Vec<String> = all_entries
                .into_iter()
                .filter(|b| {
                    let f = crate::storage::normalize_bookmark_folder(&b.folder);
                    f == norm || f.starts_with(&prefix)
                })
                .map(|b| b.url)
                .take(20)
                .collect();
            let mut after = state
                .inner
                .read()
                .unwrap()
                .window(&win_id)
                .and_then(|w| w.active_tab_id.clone());
            for (idx, u) in urls.into_iter().enumerate() {
                if let Ok(new_id) = open_url_in_new_tab_in_window(
                    &app,
                    state.inner(),
                    &win_id,
                    &u,
                    idx == 0,
                    after.as_deref(),
                ) {
                    after = Some(new_id);
                }
            }
            Ok(Some(state.snapshot_for_window(&win_id)))
        }
    }
}

#[tauri::command]
pub(crate) async fn chrome_show_bookmark_picker_menu(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<Option<ChromeStateSnapshot>, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let active_web = {
        let guard = state.inner.read().unwrap();
        guard
            .window(&win_id)
            .and_then(|w| w.active_tab())
            .filter(|t| t.is_web())
            .cloned()
    };
    let Some(tab) = active_web else {
        return Ok(None);
    };
    let is_bookmarked = state.bookmarks.is_bookmarked(&tab.url);
    let current_folder = state.bookmarks.folder_for_url(&tab.url);
    let folders = state.bookmarks.list_folders();

    let rx = crate::native::show_bookmark_folder_picker_native(
        &webview,
        current_folder,
        folders,
        is_bookmarked,
    );
    let Some(action) = rx.await.ok().flatten() else {
        return Ok(None);
    };

    match action {
        crate::native::BookmarkPickerAction::SaveToFolder(folder) => {
            let folder_opt = if folder.trim().is_empty() {
                None
            } else {
                Some(folder.as_str())
            };
            let _ = state
                .bookmarks
                .add(&tab.url, Some(&tab.title), tab.favicon, folder_opt)?;
            emit_bookmarks_updated(&app, state.inner());
            emit_chrome_state_all_windows(&app, state.inner());
            Ok(Some(state.snapshot_for_window(&win_id)))
        }
        crate::native::BookmarkPickerAction::RemoveBookmark => {
            let _ = state.bookmarks.remove(&tab.url);
            emit_bookmarks_updated(&app, state.inner());
            emit_chrome_state_all_windows(&app, state.inner());
            Ok(Some(state.snapshot_for_window(&win_id)))
        }
        crate::native::BookmarkPickerAction::ManageBookmarks => {
            let snap = open_or_focus_internal_page_in_window(
                &app,
                state.inner(),
                &win_id,
                InternalPage::Bookmarks,
            )?;
            Ok(Some(snap))
        }
    }
}

#[tauri::command]
pub(crate) fn chrome_add_bookmark(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    url: String,
    title: Option<String>,
    favicon: Option<String>,
    folder: Option<String>,
) -> Result<Value, String> {
    let entry = state
        .bookmarks
        .add(&url, title.as_deref(), favicon, folder.as_deref())?;
    emit_bookmarks_updated(&app, state.inner());
    emit_chrome_state_all_windows(&app, state.inner());
    Ok(json!({ "ok": true, "entry": entry }))
}

#[tauri::command]
pub(crate) fn chrome_update_bookmark(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
    title: String,
    url: String,
    folder: String,
) -> Result<Value, String> {
    let entry = state.bookmarks.update(&id, &title, &url, &folder)?;
    emit_bookmarks_updated(&app, state.inner());
    emit_chrome_state_all_windows(&app, state.inner());
    Ok(json!({ "ok": true, "entry": entry }))
}

#[tauri::command]
pub(crate) fn chrome_remove_bookmark(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id_or_url: String,
) -> Value {
    let deleted = state.bookmarks.remove_returning(&[id_or_url]);
    let removed = !deleted.is_empty();
    emit_bookmarks_updated(&app, state.inner());
    emit_chrome_state_all_windows(&app, state.inner());
    json!({ "ok": true, "removed": removed, "deletedEntries": deleted })
}

#[tauri::command]
pub(crate) fn chrome_restore_bookmarks(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    entries: Vec<crate::storage::BookmarkEntry>,
) -> Value {
    let restored = state.bookmarks.restore_entries(&entries);
    if restored > 0 {
        emit_bookmarks_updated(&app, state.inner());
        emit_chrome_state_all_windows(&app, state.inner());
    }
    json!({ "ok": true, "restored": restored })
}

#[tauri::command]
pub(crate) fn chrome_toggle_active_bookmark(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let active_web = {
        let guard = state.inner.read().unwrap();
        guard
            .window(&win_id)
            .and_then(|w| w.active_tab())
            .filter(|t| t.is_web())
            .cloned()
    };
    let Some(tab) = active_web else {
        return Ok(json!({ "ok": false, "bookmarked": false }));
    };
    let (bookmarked, entry) = state
        .bookmarks
        .toggle(&tab.url, Some(&tab.title), tab.favicon)?;
    emit_bookmarks_updated(&app, state.inner());
    emit_chrome_state_all_windows(&app, state.inner());
    Ok(json!({ "ok": true, "bookmarked": bookmarked, "entry": entry }))
}

#[tauri::command]
pub(crate) fn chrome_get_default_browser_status() -> crate::native::DefaultBrowserStatus {
    crate::native::get_default_browser_status_native()
}

#[tauri::command]
pub(crate) async fn chrome_set_default_browser(app: AppHandle) -> Result<Value, String> {
    let rx = crate::native::request_set_default_browser_native(&app);
    let res = tokio::time::timeout(std::time::Duration::from_secs(30), rx)
        .await
        .map_err(|_| "Timed out waiting for macOS default browser confirmation.".to_string())?
        .map_err(|_| "Default browser request canceled.".to_string())?;
    res?;
    let status = crate::native::get_default_browser_status_native();
    Ok(json!({ "ok": true, "status": status }))
}

#[tauri::command]
pub(crate) fn chrome_get_site_permissions(state: State<'_, Arc<AppState>>) -> Value {
    json!({ "rules": state.site_permissions.list() })
}

#[tauri::command]
pub(crate) fn chrome_remove_site_permission(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    origin: String,
    permission: String,
) -> Value {
    let removed = state.site_permissions.remove(&origin, &permission);
    crate::native::clear_session_permission(&origin, &permission);
    sync_open_tabs_permission_state(&app, state.inner(), &origin, &permission);
    let rules = state.site_permissions.list();
    emit_to_all_windows_chrome(
        &app,
        state.inner(),
        "browser-settings",
        "site-permissions-updated",
        json!({ "rules": rules }),
    );
    json!({ "ok": true, "removed": removed, "rules": rules })
}

#[tauri::command]
pub(crate) fn chrome_reveal_data_folder(state: State<'_, Arc<AppState>>) -> Result<String, String> {
    reveal_path_in_file_manager(&state.data_dir)?;
    Ok(state.data_dir.to_string_lossy().to_string())
}

#[tauri::command]
pub(crate) fn chrome_get_downloads(state: State<'_, Arc<AppState>>) -> DownloadsSnapshot {
    state.downloads_snapshot()
}

#[tauri::command]
pub(crate) async fn chrome_get_download_thumbnail(
    state: State<'_, Arc<AppState>>,
    id: String,
    size: Option<u32>,
) -> Result<Value, String> {
    let target_id = id.trim();
    if target_id.is_empty() {
        return Ok(json!({ "ok": false }));
    }
    let path_opt = state
        .downloads_snapshot()
        .items
        .into_iter()
        .find(|item| item.id == target_id)
        .map(|item| PathBuf::from(item.path));
    let Some(path) = path_opt else {
        return Ok(json!({ "ok": false }));
    };
    let max_px = size.unwrap_or(64).clamp(32, 480);
    let rendered = tokio::task::spawn_blocking(move || {
        crate::native::render_file_thumbnail_data_url_native(&path, max_px)
    })
    .await
    .ok()
    .flatten();
    if let Some((data_url, is_preview)) = rendered {
        Ok(json!({ "ok": true, "dataUrl": data_url, "isPreview": is_preview }))
    } else {
        Ok(json!({ "ok": false }))
    }
}

#[tauri::command]
pub(crate) fn chrome_open_downloads_window(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    hide_download_toast_now(&app, &win_id);
    open_or_focus_downloads_window(&app, state.inner())
}

#[tauri::command]
pub(crate) fn chrome_cancel_download(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> DownloadsSnapshot {
    let canceled = state.downloads.cancel(&id);
    if !canceled {
        if let Some(item) = state.downloads.get_item(&id) {
            if item.state == DownloadState::Downloading {
                state
                    .downloads
                    .finish_item(&id, DownloadState::Canceled, None, None, None);
            }
        }
    }
    emit_downloads_state(&app, state.inner());
    schedule_download_toast_auto_hide(&app, state.inner());
    state.downloads_snapshot()
}

#[tauri::command]
pub(crate) fn chrome_retry_download(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<DownloadsSnapshot, String> {
    let item = state
        .downloads
        .get_item(&id)
        .ok_or_else(|| "Download not found.".to_string())?;
    let parsed = Url::parse(&item.url).map_err(|_| "Invalid download URL.".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("Only HTTP/HTTPS downloads can be retried.".to_string());
    }
    start_http_download(app, state.inner().clone(), parsed, None, None, false);
    Ok(state.downloads_snapshot())
}

#[tauri::command]
pub(crate) fn chrome_remove_download(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> DownloadsSnapshot {
    state.downloads.remove_item(&id);
    emit_downloads_state(&app, state.inner());
    state.downloads_snapshot()
}

#[tauri::command]
pub(crate) fn chrome_delete_downloaded_file(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<DownloadsSnapshot, String> {
    if let Some(item) = state.downloads.get_item(&id) {
        if !item.path.trim().is_empty() {
            crate::native::trash_file_native(Path::new(&item.path))?;
        }
    }
    state.downloads.remove_item(&id);
    emit_downloads_state(&app, state.inner());
    Ok(state.downloads_snapshot())
}

#[tauri::command]
pub(crate) fn chrome_clear_completed_downloads(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> DownloadsSnapshot {
    state.downloads.clear_completed();
    emit_downloads_state(&app, state.inner());
    state.downloads_snapshot()
}

#[tauri::command]
pub(crate) fn chrome_open_downloaded_file(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<(), String> {
    let item = state
        .downloads
        .get_item(&id)
        .ok_or_else(|| "Download not found.".to_string())?;
    if item.path.trim().is_empty() {
        return Err("Downloaded file path is missing.".to_string());
    }
    let path = Path::new(&item.path);
    if path.is_file() && (is_supported_image_path(path) || is_supported_pdf_path(path)) {
        let target_wid = state.inner.read().unwrap().first_normal_window_id();
        let wid = match target_wid {
            Some(w) => w,
            None => create_browser_window(&app, state.inner(), false, None, None, None, false)?,
        };
        let _ = open_local_file_in_browser(&app, state.inner(), &wid, path, true)?;
        return Ok(());
    }
    open_downloaded_file(path)
}

#[tauri::command]
pub(crate) fn chrome_reveal_downloaded_file(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<(), String> {
    let item = state
        .downloads
        .get_item(&id)
        .ok_or_else(|| "Download not found.".to_string())?;
    if item.path.trim().is_empty() {
        return Err("Downloaded file path is missing.".to_string());
    }
    reveal_file_in_file_manager(Path::new(&item.path))
}

#[tauri::command]
pub(crate) fn chrome_reveal_downloads_folder(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let dir = {
        let guard = state.inner.read().unwrap();
        effective_download_dir(&guard.browser_settings.downloads.download_dir)
    };
    reveal_path_in_file_manager(&dir)
}

#[tauri::command]
pub(crate) fn chrome_hide_download_toast(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    hide_download_toast_now(&app, &win_id);
}

#[tauri::command]
pub(crate) fn chrome_download_toast_hover(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    hovered: bool,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    {
        let mut map = download_toast_map().lock().unwrap();
        let st = map.entry(win_id.clone()).or_default();
        st.hovered = hovered;
        st.hide_gen = st.hide_gen.wrapping_add(1);
    }
    if !hovered {
        schedule_download_toast_auto_hide_for(&app, state.inner(), &win_id);
    }
}

#[tauri::command]
pub(crate) fn chrome_open_settings_window(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let _ = open_or_focus_internal_page_in_window(&app, state.inner(), &win_id, InternalPage::Settings)?;
    Ok(())
}

#[tauri::command]
pub(crate) fn chrome_get_settings(state: State<'_, Arc<AppState>>) -> Value {
    build_settings_payload(state.inner())
}

#[tauri::command]
pub(crate) fn chrome_update_settings(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    patch: Value,
) -> Result<Value, String> {
    let ext_patch_opt = patch.get("extensions").cloned();
    let (prev_ext, next_ext) = {
        let mut guard = state.inner.write().unwrap();
        let prev = guard.browser_settings.extensions.clone();
        let mut current_val =
            serde_json::to_value(&guard.browser_settings).unwrap_or_else(|_| json!({}));
        merge_json_patch(&mut current_val, &patch);
        let mut next: BrowserSettings = serde_json::from_value(current_val)
            .unwrap_or_else(|_| guard.browser_settings.clone());
        next.sanitize();
        let next_e = next.extensions.clone();
        guard.browser_settings = next;
        (prev, next_e)
    };
    apply_browser_settings_live(&app, state.inner());
    let final_settings = state.inner.read().unwrap().browser_settings.clone();
    save_browser_settings(&state.data_dir, &final_settings)?;
    if final_settings.cache_size_limit_mb > 0 {
        enforce_cache_size_limit_async(app.clone(), final_settings.cache_size_limit_mb);
    }

    if ext_patch_opt.is_some()
        && prev_ext.experimental_web_extensions != next_ext.experimental_web_extensions
    {
        let app_c = app.clone();
        let state_c = state.inner().clone();
        tauri::async_runtime::spawn(async move {
            let _ = sync_web_extensions_async(app_c, state_c).await;
        });
    }

    Ok(build_settings_payload(state.inner()))
}

pub(crate) fn emit_home_background_updated(app: &AppHandle, state: &AppState) {
    let guard = state.inner.read().unwrap();
    let payload = json!({
        "hasImage": !guard.browser_settings.home_background_image.is_empty(),
        "name": guard.browser_settings.home_background_name,
    });
    drop(guard);
    emit_to_all_windows_chrome(app, state, "browser-home", "home-background-updated", payload.clone());
    emit_to_all_windows_chrome(app, state, "browser-settings", "home-background-updated", payload);
}

#[tauri::command]
pub(crate) fn chrome_reset_settings(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    let defaults = BrowserSettings::default();
    remove_home_background_files(&state.data_dir);
    {
        let mut guard = state.inner.write().unwrap();
        guard.browser_settings = defaults.clone();
    }
    save_browser_settings(&state.data_dir, &defaults)?;
    apply_browser_settings_live(&app, state.inner());
    emit_home_background_updated(&app, state.inner());
    let app_c = app.clone();
    let state_c = state.inner().clone();
    tauri::async_runtime::spawn(async move {
        let _ = sync_web_extensions_async(app_c, state_c).await;
    });
    Ok(build_settings_payload(state.inner()))
}

#[tauri::command]
pub(crate) async fn chrome_get_home_background(state: State<'_, Arc<AppState>>) -> Result<Value, String> {
    let (stored, name) = {
        let guard = state.inner.read().unwrap();
        (
            guard.browser_settings.home_background_image.clone(),
            guard.browser_settings.home_background_name.clone(),
        )
    };
    if stored.is_empty() {
        return Ok(json!({ "hasImage": false, "name": "", "dataUrl": Value::Null }));
    }
    let data_dir = state.data_dir.clone();
    let data_url = tokio::task::spawn_blocking(move || {
        load_home_background_data_url(&data_dir, &stored)
    })
    .await
    .map_err(|e| e.to_string())?;
    if let Some(url) = data_url {
        Ok(json!({ "hasImage": true, "name": name, "dataUrl": url }))
    } else {
        Ok(json!({ "hasImage": false, "name": "", "dataUrl": Value::Null }))
    }
}

#[tauri::command]
pub(crate) async fn chrome_pick_home_background(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    let rx = crate::native::pick_home_background_image_native(&app);
    let picked = tokio::time::timeout(std::time::Duration::from_secs(120), rx)
        .await
        .ok()
        .and_then(|r| r.ok())
        .flatten();
    let Some(source_path) = picked else {
        return Ok(json!({ "ok": true, "picked": false }));
    };
    let data_dir = state.data_dir.clone();
    let (stored_name, display_name) =
        tokio::task::spawn_blocking(move || save_home_background(&data_dir, &source_path))
            .await
            .map_err(|e| e.to_string())??;
    let updated = {
        let mut guard = state.inner.write().unwrap();
        guard.browser_settings.home_background_image = stored_name.clone();
        guard.browser_settings.home_background_name = display_name.clone();
        guard.browser_settings.sanitize();
        guard.browser_settings.clone()
    };
    save_browser_settings(&state.data_dir, &updated)?;
    apply_browser_settings_live(&app, state.inner());
    emit_home_background_updated(&app, state.inner());
    Ok(json!({
        "ok": true,
        "picked": true,
        "hasImage": true,
        "name": display_name,
    }))
}

#[tauri::command]
pub(crate) fn chrome_clear_home_background(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    remove_home_background_files(&state.data_dir);
    let updated = {
        let mut guard = state.inner.write().unwrap();
        guard.browser_settings.home_background_image.clear();
        guard.browser_settings.home_background_name.clear();
        guard.browser_settings.clone()
    };
    save_browser_settings(&state.data_dir, &updated)?;
    apply_browser_settings_live(&app, state.inner());
    emit_home_background_updated(&app, state.inner());
    Ok(json!({ "ok": true, "hasImage": false, "name": "" }))
}

#[tauri::command]
pub(crate) async fn chrome_fetch_shortcut_icon(
    state: State<'_, Arc<AppState>>,
    url: String,
) -> Result<crate::shortcut_icons::ShortcutIconResult, String> {
    let data_dir = state.data_dir.clone();
    Ok(crate::shortcut_icons::fetch_shortcut_icon(&data_dir, &url).await)
}

#[tauri::command]
pub(crate) async fn chrome_reset_browser_data(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    let rx = crate::native::clear_website_data_native(&app, None, false);
    let ok = tokio::time::timeout(std::time::Duration::from_secs(10), rx)
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or(false);
    state.history.clear(None);
    state.site_permissions.clear_all();
    crate::native::clear_all_session_permissions();
    crate::storage::clear_session(&state.data_dir);
    emit_to_all_windows_chrome(&app, state.inner(), "browser-history", "history-updated", ());
    emit_to_all_windows_chrome(
        &app,
        state.inner(),
        "browser-settings",
        "site-permissions-updated",
        json!({ "rules": [] }),
    );
    reset_all_browser_tabs_to_home(&app, state.inner());
    let domains_rx = crate::native::list_website_data_domains_native(&app);
    let domains = tokio::time::timeout(std::time::Duration::from_secs(5), domains_rx)
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or_default();
    Ok(json!({ "ok": ok, "domains": domains }))
}

#[tauri::command]
pub(crate) async fn chrome_pick_download_folder(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    let current_dir = {
        let guard = state.inner.read().unwrap();
        effective_download_dir(&guard.browser_settings.downloads.download_dir)
    };
    let rx = crate::native::pick_download_folder_native(&app, Some(current_dir));
    let picked = tokio::time::timeout(std::time::Duration::from_secs(120), rx)
        .await
        .ok()
        .and_then(|r| r.ok())
        .flatten();
    if let Some(dir) = picked {
        let updated = {
            let mut guard = state.inner.write().unwrap();
            guard.browser_settings.downloads.download_dir = dir.clone();
            guard.browser_settings.sanitize();
            guard.browser_settings.clone()
        };
        save_browser_settings(&state.data_dir, &updated)?;
        emit_downloads_state(&app, state.inner());
        let payload = build_settings_payload(state.inner());
        emit_to_all_windows_chrome(&app, state.inner(), "browser-settings", "settings-updated", payload.clone());
        Ok(json!({
            "ok": true,
            "picked": true,
            "downloadDir": dir,
            "effectiveDownloadDir": payload.get("effectiveDownloadDir").cloned().unwrap_or(Value::Null),
            "settings": updated,
        }))
    } else {
        Ok(json!({ "ok": true, "picked": false }))
    }
}

pub(crate) fn normalize_domain_filter(raw: &str) -> Option<String> {
    let trimmed = raw.trim().to_ascii_lowercase();
    if trimmed.is_empty() || trimmed == "all" || trimmed == "*" {
        return None;
    }
    let host = if trimmed.contains("://") {
        Url::parse(&trimmed)
            .ok()
            .and_then(|u| u.host_str().map(|h| h.to_string()))
            .unwrap_or(trimmed)
    } else {
        trimmed
            .split('/')
            .next()
            .unwrap_or("")
            .split(':')
            .next()
            .unwrap_or("")
            .to_string()
    };
    let clean = host.trim_start_matches("www.").trim_matches('.');
    if clean.is_empty() {
        None
    } else {
        Some(clean.to_string())
    }
}

#[tauri::command]
pub(crate) async fn chrome_get_site_data_domains(app: AppHandle) -> Result<Value, String> {
    let rx = crate::native::list_website_data_domains_native(&app);
    let domains = tokio::time::timeout(std::time::Duration::from_secs(5), rx)
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or_default();
    Ok(json!({ "ok": true, "domains": domains }))
}

#[tauri::command]
pub(crate) async fn chrome_clear_site_data(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    domain: Option<String>,
    cache_only: Option<bool>,
) -> Result<Value, String> {
    let target_domain = domain.as_deref().and_then(normalize_domain_filter);
    let cache_only = cache_only.unwrap_or(false);
    let domains = target_domain.as_ref().map(|d| vec![d.clone()]);

    let rx = crate::native::clear_website_data_native(&app, domains, cache_only);
    let ok = tokio::time::timeout(std::time::Duration::from_secs(10), rx)
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or(false);

    let reload_ids: Vec<String> = {
        let guard = state.inner.read().unwrap();
        guard
            .windows
            .values()
            .filter(|w| !w.is_private)
            .flat_map(|w| {
                w.tabs.iter().filter(|t| {
                    if !w.created_tab_webviews.contains(&t.id) {
                        return false;
                    }
                    let Some(ref target) = target_domain else {
                        return true;
                    };
                    Url::parse(&t.url)
                        .ok()
                        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                        .map(|h| h == *target || h.ends_with(&format!(".{target}")))
                        .unwrap_or(false)
                })
            })
            .map(|t| t.id.clone())
            .collect()
    };
    for id in reload_ids {
        let _ = reload_tab_by_id(&app, state.inner(), &id);
    }

    let domains_rx = crate::native::list_website_data_domains_native(&app);
    let remaining_domains = tokio::time::timeout(std::time::Duration::from_secs(5), domains_rx)
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or_default();
    Ok(json!({ "ok": ok, "domains": remaining_domains }))
}


#[tauri::command]
pub(crate) fn chrome_zoom_step(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    delta: i32,
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    step_active_tab_zoom_in_window(&app, state.inner(), &win_id, delta)
}

#[tauri::command]
pub(crate) fn chrome_reset_tab_zoom(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    reset_active_tab_zoom_in_window(&app, state.inner(), &win_id)
}

#[tauri::command]
pub(crate) fn chrome_open_devtools(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    open_devtools_in_window(&app, state.inner(), &win_id);
    Ok(())
}

#[tauri::command]
pub(crate) async fn chrome_toggle_reader_mode(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    toggle_reader_mode_in_window(&app, state.inner(), &win_id).await
}

#[tauri::command]
pub(crate) fn chrome_pin_tab(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
    pinned: bool,
) -> Result<ChromeStateSnapshot, String> {
    pin_tab_by_id(&app, state.inner(), tab_id.trim(), pinned)
}

#[tauri::command]
pub(crate) fn chrome_duplicate_tab(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
) -> Result<ChromeStateSnapshot, String> {
    duplicate_tab_by_id(&app, state.inner(), tab_id.trim())
}

#[tauri::command]
pub(crate) fn chrome_close_other_tabs(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
) -> Result<ChromeStateSnapshot, String> {
    close_other_tabs_by_id(&app, state.inner(), tab_id.trim())
}

#[tauri::command]
pub(crate) fn chrome_close_tabs_to_right(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
) -> Result<ChromeStateSnapshot, String> {
    close_tabs_to_right_by_id(&app, state.inner(), tab_id.trim())
}

#[tauri::command]
pub(crate) async fn chrome_show_tab_context_menu(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
    selected_tab_ids: Option<Vec<String>>,
) -> Result<ChromeStateSnapshot, String> {
    let tid = tab_id.trim().to_string();
    let (win_id, is_pinned, is_muted, is_web, can_close_others, can_close_right, multi_ids, split_ctx) = {
        let guard = state.inner.read().unwrap();
        let Some(wid) = guard.window_id_for_tab(&tid) else {
            return Err("Tab not found.".to_string());
        };
        let win = guard.window(&wid).unwrap();
        let Some(pos) = win.tabs.iter().position(|t| t.id == tid) else {
            return Err("Tab not found.".to_string());
        };
        let tab = &win.tabs[pos];
        let others = win.tabs.iter().any(|t| t.id != tid && !t.pinned);
        let right = win.tabs.iter().skip(pos + 1).any(|t| !t.pinned);
        let valid_multi: Vec<String> = selected_tab_ids
            .unwrap_or_default()
            .into_iter()
            .filter(|id| win.tabs.iter().any(|t| t.id == *id))
            .collect();
        let multi = if valid_multi.len() > 1 && valid_multi.iter().any(|id| id == &tid) {
            valid_multi
        } else {
            Vec::new()
        };
        let active_tab = win.active_tab();
        let is_active = active_tab.is_some_and(|t| t.id == tid);
        let active_pinned = active_tab.is_some_and(|t| t.pinned);
        let active_split = win.active_split_group();
        let active_split_count = active_split.map(|g| g.tab_ids.len()).unwrap_or(1);
        let tab_split = win.split_group_for_tab(&tid);
        let in_split = tab_split.is_some();
        let (split_count, can_move_left, can_move_right, can_equalize) = if let Some(g) = tab_split
        {
            let idx = g.tab_ids.iter().position(|id| id == &tid).unwrap_or(0);
            let n = g.tab_ids.len().max(1);
            let equal = 1.0 / (n as f64);
            let needs_eq = g.ratios.len() == n
                && g.ratios.iter().any(|r| (*r - equal).abs() > 0.015);
            (n, idx > 0, idx + 1 < n, needs_eq)
        } else {
            (1, false, false, false)
        };
        let in_active_split = active_split.is_some_and(|g| g.tab_ids.iter().any(|id| id == &tid));
        let can_add_to_active_split = !is_active
            && !tab.pinned
            && !active_pinned
            && !in_active_split
            && active_split_count < crate::state::MAX_SPLIT_PANES;
        let can_split_with_new = is_active
            && !tab.pinned
            && active_split_count < crate::state::MAX_SPLIT_PANES;
        let can_split_selected = multi.len() >= 2
            && multi.len() <= crate::state::MAX_SPLIT_PANES
            && multi
                .iter()
                .all(|id| win.tab_by_id(id).is_some_and(|t| !t.pinned));
        let split_ctx = crate::native::TabSplitMenuInfo {
            in_split,
            split_count,
            can_add_to_active_split,
            can_split_with_new,
            can_move_left,
            can_move_right,
            can_equalize,
            can_split_selected,
            is_active,
        };
        (
            wid,
            tab.pinned,
            tab.muted,
            tab.is_web(),
            others,
            right,
            multi,
            split_ctx,
        )
    };

    hide_tab_popover_now(&app, &win_id);
    hide_tab_hover_card_now(&app, &win_id);
    let can_sleep = can_sleep_tab(state.inner(), &tid);
    let selected_count = multi_ids.len();
    let rx = crate::native::show_tab_context_menu_native(
        &webview,
        is_pinned,
        is_muted,
        is_web,
        can_sleep,
        can_close_others,
        can_close_right,
        selected_count,
        split_ctx,
    );
    let picked = rx.await.ok().flatten();
    if let Some(action) = picked {
        if selected_count > 1 {
            match action {
                crate::native::TabContextMenuAction::SplitSelectedTabs => {
                    return split_selected_tabs_in_window(&app, state.inner(), &win_id, &multi_ids);
                }
                crate::native::TabContextMenuAction::TogglePin => {
                    return pin_tabs_by_ids(&app, state.inner(), &win_id, &multi_ids, !is_pinned);
                }
                crate::native::TabContextMenuAction::Duplicate => {
                    return duplicate_tabs_by_ids(&app, state.inner(), &win_id, &multi_ids);
                }
                crate::native::TabContextMenuAction::Reload => {
                    return reload_tabs_by_ids(&app, state.inner(), &win_id, &multi_ids);
                }
                crate::native::TabContextMenuAction::ToggleMute => {
                    let target_muted = !is_muted;
                    for mid in &multi_ids {
                        let updated = {
                            let mut guard = state.inner.write().unwrap();
                            guard.tab_by_id_mut(mid).and_then(|t| {
                                if t.is_home() {
                                    None
                                } else {
                                    t.muted = target_muted;
                                    Some(target_muted)
                                }
                            })
                        };
                        if let Some(m) = updated {
                            let _ = eval_tab_dispatch(
                                &app,
                                state.inner(),
                                mid,
                                json!({ "type": "SET_TAB_MUTED", "muted": m }),
                                false,
                            )
                            .await;
                        }
                    }
                    let snap = state.snapshot_for_window(&win_id);
                    emit_chrome_state_snapshot_for_window(&app, state.inner(), &win_id, &snap);
                    return Ok(snap);
                }
                crate::native::TabContextMenuAction::Close => {
                    return close_tabs_by_ids(&app, state.inner(), &win_id, &multi_ids);
                }
                _ => {}
            }
        }
        match action {
            crate::native::TabContextMenuAction::TogglePin => {
                return pin_tab_by_id(&app, state.inner(), &tid, !is_pinned);
            }
            crate::native::TabContextMenuAction::Duplicate => {
                return duplicate_tab_by_id(&app, state.inner(), &tid);
            }
            crate::native::TabContextMenuAction::Reload => {
                let _ = reload_tab_by_id(&app, state.inner(), &tid);
            }
            crate::native::TabContextMenuAction::ToggleMute => {
                let next_muted = {
                    let mut guard = state.inner.write().unwrap();
                    guard.tab_by_id_mut(&tid).and_then(|t| {
                        if t.is_home() {
                            None
                        } else {
                            t.muted = !t.muted;
                            Some(t.muted)
                        }
                    })
                };
                if let Some(muted) = next_muted {
                    let _ = eval_tab_dispatch(
                        &app,
                        state.inner(),
                        &tid,
                        json!({ "type": "SET_TAB_MUTED", "muted": muted }),
                        false,
                    )
                    .await;
                    let snap = state.snapshot_for_window(&win_id);
                    emit_chrome_state_snapshot_for_window(&app, state.inner(), &win_id, &snap);
                    return Ok(snap);
                }
            }
            crate::native::TabContextMenuAction::PutToSleep => {
                return sleep_tab_by_id(&app, state.inner(), &tid);
            }
            crate::native::TabContextMenuAction::Close => {
                return close_tab_by_id(&app, state.inner(), &tid);
            }
            crate::native::TabContextMenuAction::CloseOthers => {
                return close_other_tabs_by_id(&app, state.inner(), &tid);
            }
            crate::native::TabContextMenuAction::CloseToRight => {
                return close_tabs_to_right_by_id(&app, state.inner(), &tid);
            }
            crate::native::TabContextMenuAction::SplitWithActive => {
                return split_tab_with_active_in_window(&app, state.inner(), &win_id, &tid);
            }
            crate::native::TabContextMenuAction::NewSplitTab => {
                return split_with_new_tab_in_window(&app, state.inner(), &win_id);
            }
            crate::native::TabContextMenuAction::RemoveFromSplit => {
                return unsplit_tab_in_window(&app, state.inner(), &win_id, &tid, false);
            }
            crate::native::TabContextMenuAction::UnsplitAll => {
                return unsplit_tab_in_window(&app, state.inner(), &win_id, &tid, true);
            }
            crate::native::TabContextMenuAction::SwapSplitLeft => {
                return move_split_pane_in_window(&app, state.inner(), &win_id, &tid, -1);
            }
            crate::native::TabContextMenuAction::SwapSplitRight => {
                return move_split_pane_in_window(&app, state.inner(), &win_id, &tid, 1);
            }
            crate::native::TabContextMenuAction::EqualizeSplitWidths => {
                let reset = {
                    let mut guard = state.inner.write().unwrap();
                    guard
                        .window_mut(&win_id)
                        .and_then(|win| {
                            let gid = win.split_group_for_tab(&tid).map(|g| g.id.clone())?;
                            Some(win.reset_split_ratios(&gid))
                        })
                        .unwrap_or(false)
                };
                if reset {
                    apply_layout_for_window_animated(&app, state.inner(), &win_id);
                    state.persist_session_for_window(&win_id);
                    let snap = state.snapshot_for_window(&win_id);
                    emit_chrome_state_snapshot_for_window(&app, state.inner(), &win_id, &snap);
                    return Ok(snap);
                }
            }
            crate::native::TabContextMenuAction::SplitSelectedTabs => {
                return split_selected_tabs_in_window(&app, state.inner(), &win_id, &multi_ids);
            }
        }
    }
    Ok(state.snapshot_for_window(&win_id))
}

#[tauri::command]
pub(crate) async fn chrome_import_bookmarks_html(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    let rx = crate::native::pick_import_bookmarks_html_native(&app);
    let Some(path) = rx.await.ok().flatten() else {
        return Ok(json!({ "canceled": true }));
    };
    let html = std::fs::read_to_string(&path)
        .map_err(|e| format!("Could not read bookmark file: {e}"))?;
    let (added, skipped) = state.bookmarks.import_netscape_html(&html);
    emit_bookmarks_updated(&app, state.inner());
    emit_chrome_state_all_windows(&app, state.inner());
    Ok(json!({
        "canceled": false,
        "added": added,
        "skipped": skipped,
    }))
}

#[tauri::command]
pub(crate) async fn chrome_export_bookmarks_html(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    let rx = crate::native::pick_export_bookmarks_html_native(&app);
    let Some(path) = rx.await.ok().flatten() else {
        return Ok(json!({ "canceled": true }));
    };
    let html = state.bookmarks.export_netscape_html();
    std::fs::write(&path, html)
        .map_err(|e| format!("Could not write bookmark file: {e}"))?;
    Ok(json!({
        "canceled": false,
        "path": path.to_string_lossy().to_string(),
    }))
}

#[tauri::command]
pub(crate) fn chrome_open_tab_search(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    show_tab_search_popover(&app, state.inner(), &win_id);
}

#[tauri::command]
pub(crate) fn chrome_hide_tab_search(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    hide_tab_search_popover_now(&app, &win_id);
}

#[tauri::command]
pub(crate) fn chrome_get_tab_search_items(
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    query: Option<String>,
) -> Value {
    let win_id = window_id_for_webview(&webview, state.inner());
    let mut payload = build_tab_search_payload(state.inner(), &win_id);
    let trimmed = query.as_deref().unwrap_or("").trim();
    if !trimmed.is_empty() && !trimmed.starts_with('>') {
        let is_private = state.is_window_private(&win_id);
        let bookmarks: Vec<Value> = state
            .bookmarks
            .list(Some(trimmed))
            .into_iter()
            .take(40)
            .map(|b| {
                json!({
                    "id": b.id,
                    "title": b.title,
                    "url": b.url,
                    "favicon": b.favicon,
                    "folder": b.folder,
                })
            })
            .collect();
        let history: Vec<Value> = if is_private {
            Vec::new()
        } else {
            let (rows, _total) = state.history.query_page(Some(trimmed), None, 0, 40);
            rows.into_iter()
                .map(|h| {
                    json!({
                        "id": h.id,
                        "title": h.title,
                        "url": h.url,
                        "favicon": h.favicon,
                        "visitedAt": h.visited_at,
                    })
                })
                .collect()
        };
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("bookmarks".to_string(), json!(bookmarks));
            obj.insert("history".to_string(), json!(history));
        }
    }
    payload
}

#[tauri::command]
pub(crate) async fn chrome_tab_search_pick(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    kind: String,
    tab_id: Option<String>,
    window_id: Option<String>,
    closed_index: Option<usize>,
    url: Option<String>,
    action: Option<String>,
) -> Result<Value, String> {
    let cur_win_id = window_id_for_webview(&webview, state.inner());
    hide_tab_search_popover_now(&app, &cur_win_id);

    if kind == "closed" {
        let src_win = window_id.unwrap_or_else(|| cur_win_id.clone());
        let idx = closed_index.ok_or_else(|| "Missing closedIndex.".to_string())?;
        let _ = reopen_closed_tab_at_index_in_window(&app, state.inner(), &src_win, &cur_win_id, idx)?;
        return Ok(json!({ "ok": true }));
    }

    if kind == "bookmark" || kind == "history" {
        let target_url = url
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "Missing url.".to_string())?;
        let _ = open_url_in_new_tab_in_window(&app, state.inner(), &cur_win_id, target_url, true, None)?;
        return Ok(json!({ "ok": true }));
    }

    if kind == "action" {
        let act = action.as_deref().unwrap_or("").trim();
        let active_tab_id = state
            .inner
            .read()
            .unwrap()
            .window(&cur_win_id)
            .and_then(|w| w.active_tab_id.clone());
        match act {
            "new_tab" => {
                let _ = create_new_home_tab_in_window(&app, state.inner(), &cur_win_id);
            }
            "new_window" => {
                let _ = create_browser_window(&app, state.inner(), false, None, None, None, false)?;
            }
            "new_private_window" => {
                let _ = create_browser_window(&app, state.inner(), true, None, None, None, false)?;
            }
            "split_tab" => {
                let _ = split_with_new_tab_in_window(&app, state.inner(), &cur_win_id)?;
            }
            "unsplit_tab" => {
                if let Some(tid) = active_tab_id.as_deref() {
                    let _ = unsplit_tab_in_window(&app, state.inner(), &cur_win_id, tid, false)?;
                }
            }
            "toggle_reader" => {
                let _ = toggle_reader_mode_in_window(&app, state.inner(), &cur_win_id).await?;
            }
            "toggle_pip" => {
                if let Some(tid) = active_tab_id.as_deref() {
                    if let Some(wv) = app.get_webview(tid) {
                        crate::native::toggle_picture_in_picture_native(&wv);
                    }
                }
            }
            "toggle_bookmarks_bar" => {
                let _ = toggle_bookmarks_bar(&app, state.inner())?;
            }
            "open_history" => {
                let _ = open_or_focus_internal_page_in_window(&app, state.inner(), &cur_win_id, InternalPage::History)?;
            }
            "open_bookmarks" => {
                let _ = open_or_focus_internal_page_in_window(&app, state.inner(), &cur_win_id, InternalPage::Bookmarks)?;
            }
            "open_downloads" => {
                open_or_focus_downloads_window(&app, state.inner())?;
            }
            "open_passwords" => {
                let _ = open_or_focus_internal_page_in_window(&app, state.inner(), &cur_win_id, InternalPage::Passwords)?;
            }
            "open_extensions" => {
                let _ = open_or_focus_internal_page_in_window(&app, state.inner(), &cur_win_id, InternalPage::Extensions)?;
            }
            "open_settings" => {
                let _ = open_or_focus_internal_page_in_window(&app, state.inner(), &cur_win_id, InternalPage::Settings)?;
            }
            "open_performance" => {
                open_or_focus_performance_window(&app)?;
            }
            "toggle_theme" => {
                let updated = {
                    let mut guard = state.inner.write().unwrap();
                    let is_light = resolve_effective_is_light(&guard.browser_settings.theme);
                    let next_theme = if is_light { "dark" } else { "light" };
                    guard.browser_settings.theme = next_theme.to_string();
                    guard.browser_settings.sanitize();
                    guard.browser_settings.clone()
                };
                apply_browser_settings_live(&app, state.inner());
                let _ = save_browser_settings(&state.data_dir, &updated);
            }
            "clear_cache" => {
                let rx = crate::native::clear_browsing_data_native(&app, false, true, None);
                let _ = rx.await;
            }
            "hard_reload" => {
                if let Some(tid) = active_tab_id.as_deref() {
                    let _ = hard_reload_tab_by_id(&app, state.inner(), tid)?;
                }
            }
            "open_devtools" => {
                open_devtools_in_window(&app, state.inner(), &cur_win_id);
            }
            _ => return Err(format!("Unknown command palette action: {act}")),
        }
        return Ok(json!({ "ok": true }));
    }

    let tid = tab_id.ok_or_else(|| "Missing tabId.".to_string())?;
    let target_win = state
        .inner
        .read()
        .unwrap()
        .window_id_for_tab(&tid)
        .ok_or_else(|| "Tab not found.".to_string())?;
    let _ = switch_to_tab(&app, state.inner(), &tid)?;
    if let Some(win) = app.get_window(&target_win) {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
    Ok(json!({ "ok": true }))
}

#[tauri::command]
pub(crate) fn chrome_toggle_bookmarks_bar(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    let show = toggle_bookmarks_bar(&app, state.inner())?;
    Ok(json!({ "ok": true, "showBookmarksBar": show }))
}

#[tauri::command]
pub(crate) async fn chrome_sleep_tab(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
) -> Result<ChromeStateSnapshot, String> {
    let tid = tab_id.trim().to_string();
    if let Some(wv) = app.get_webview(&tid) {
        if let Ok(Ok(m)) = tokio::time::timeout(
            std::time::Duration::from_millis(160),
            crate::native::sample_tab_page_metrics_native(&wv),
        )
        .await
        {
            let guards = crate::performance::TabActivityGuards {
                on_call: m.on_call,
                uploading: m.uploading,
                unsaved_form: m.unsaved_form,
            };
            crate::performance::update_tab_activity_guard(&tid, guards);
            if let Some(reason) = guards.sleep_block_reason() {
                return Err(format!("Tab cannot sleep right now: {reason}."));
            }
        }
    }
    if let Some(reason) = crate::performance::tab_activity_sleep_block_reason(&tid) {
        return Err(format!("Tab cannot sleep right now: {reason}."));
    }
    sleep_tab_by_id(&app, state.inner(), &tid)
}

#[tauri::command]
pub(crate) fn chrome_reload_tab(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
) -> Result<(), String> {
    let tid = tab_id.trim();
    if tid.is_empty() {
        return Ok(());
    }
    crate::reload_tab_by_id(&app, state.inner(), tid)
}

#[tauri::command]
pub(crate) fn chrome_stop_performance_monitor() {
    crate::native::stop_process_network_monitor_native();
}

#[tauri::command]
pub(crate) async fn chrome_end_performance_process(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    pid: Option<i32>,
    kind: String,
    tab_ids: Option<Vec<String>>,
    extension_id: Option<String>,
) -> Result<Value, String> {
    match kind.as_str() {
        "browser" | "ui" => Err("The main browser process cannot be ended here.".to_string()),
        "extension" => {
            let ext_id = extension_id
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| "Missing extension ID.".to_string())?;
            let updated = {
                let mut guard = state.inner.write().unwrap();
                let mut found = false;
                for ext in &mut guard.browser_settings.extensions.web_extensions {
                    if ext.id == ext_id {
                        ext.enabled = false;
                        found = true;
                    }
                }
                if !found {
                    return Err("Extension not found.".to_string());
                }
                guard.browser_settings.sanitize();
                guard.browser_settings.clone()
            };
            save_browser_settings(&state.data_dir, &updated)?;
            let _ = crate::webext::unload_extension_context_native(&app, ext_id.to_string());
            let _ = sync_web_extensions_async(app.clone(), state.inner().clone()).await;
            emit_to_all_windows_chrome(
                &app,
                state.inner(),
                "browser-settings",
                "settings-updated",
                build_settings_payload(state.inner()),
            );
            Ok(json!({ "ok": true, "action": "disabled_extension" }))
        }
        "tab" | "tab_group" => {
            let tids: Vec<String> = tab_ids
                .unwrap_or_default()
                .into_iter()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if let Some(p) = pid.filter(|&p| p > 0) {
                if !crate::performance::is_verified_browser_child_pid(p) {
                    return Err(format!("Process {p} is not a recognized Navigator web process."));
                }
                for tid in &tids {
                    crate::native::mark_tab_intentionally_terminated_native(tid);
                }
                crate::native::terminate_process_pid_native(p)?;
                Ok(json!({ "ok": true, "action": "terminated_pid", "pid": p }))
            } else {
                for tid in &tids {
                    let _ = close_tab_by_id(&app, state.inner(), tid);
                }
                Ok(json!({ "ok": true, "action": "closed_tabs" }))
            }
        }
        "gpu" | "networking" | "helper" => {
            let p = pid
                .filter(|&p| p > 0)
                .ok_or_else(|| "Process ID is unavailable.".to_string())?;
            if !crate::performance::is_verified_browser_child_pid(p) {
                return Err(format!("Process {p} is not a recognized Navigator child process."));
            }
            crate::native::terminate_process_pid_native(p)?;
            Ok(json!({ "ok": true, "action": "terminated_pid", "pid": p }))
        }
        other => Err(format!("Unsupported process kind: {other}")),
    }
}

#[tauri::command]
pub(crate) fn chrome_open_performance_window(app: AppHandle) -> Result<(), String> {
    open_or_focus_performance_window(&app)
}

#[tauri::command]
pub(crate) async fn chrome_get_performance_snapshot(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<crate::performance::PerformanceSnapshot, String> {
    Ok(crate::performance::collect_performance_snapshot(&app, state.inner()).await)
}

#[tauri::command]
pub(crate) async fn chrome_sleep_idle_tabs_now(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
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
                if win.created_tab_webviews.contains(&tab.id)
                    && tab.is_web()
                    && !tab.pinned
                    && !tab.audible
                    && !tab.sleeping
                {
                    out.push(tab.id.clone());
                }
            }
        }
        out
    };
    let mut slept = 0usize;
    for tid in candidates {
        if let Some(wv) = app.get_webview(&tid) {
            if let Ok(Ok(m)) = tokio::time::timeout(
                std::time::Duration::from_millis(120),
                crate::native::sample_tab_page_metrics_native(&wv),
            )
            .await
            {
                crate::performance::update_tab_activity_guard(
                    &tid,
                    crate::performance::TabActivityGuards {
                        on_call: m.on_call,
                        uploading: m.uploading,
                        unsaved_form: m.unsaved_form,
                    },
                );
            }
        }
        if can_sleep_tab(state.inner(), &tid) && sleep_tab_by_id(&app, state.inner(), &tid).is_ok() {
            slept += 1;
        }
    }
    Ok(json!({ "ok": true, "slept": slept }))
}

#[tauri::command]
pub(crate) fn chrome_toggle_site_info_popover(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    x: f64,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    toggle_site_info_popover(&app, state.inner(), &win_id, x);
}

#[tauri::command]
pub(crate) fn chrome_hide_site_info_popover(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    hide_site_info_popover_now(&app, &win_id);
}

#[tauri::command]
pub(crate) fn chrome_resize_site_info_popover(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    height: f64,
) -> Result<(), String> {
    if !webview.label().ends_with("site-info-popover") {
        return Err("Only the site info popover can resize itself.".to_string());
    }
    let win_id = window_id_for_webview(&webview, state.inner());
    if height.is_finite() {
        crate::resize_site_info_popover_to_height(&app, &win_id, height);
    }
    Ok(())
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReportedTabAnchor {
    pub(crate) tab_id: String,
    pub(crate) x: f64,
    pub(crate) width: f64,
}

#[tauri::command]
pub(crate) fn chrome_report_tab_anchors(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    anchors: Vec<ReportedTabAnchor>,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    let tuples = anchors
        .into_iter()
        .map(|a| (a.tab_id, a.x, a.width))
        .collect();
    crate::popovers::update_tab_anchors_for_window(&app, state.inner(), &win_id, tuples);
}

#[tauri::command]
pub(crate) fn chrome_get_pending_permission_prompt(
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Value {
    let win_id = window_id_for_webview(&webview, state.inner());
    match crate::popovers::get_pending_permission_prompt(&win_id) {
        Some(payload) => json!({ "pending": true, "prompt": payload }),
        None => json!({ "pending": false }),
    }
}

#[tauri::command]
pub(crate) fn chrome_resolve_permission_prompt(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    request_id: String,
    allowed: bool,
    remember: bool,
) -> Value {
    let win_id = window_id_for_webview(&webview, state.inner());
    crate::popovers::resolve_permission_popover(&app, &win_id, &request_id, allowed, remember);
    json!({ "ok": true })
}

#[tauri::command]
pub(crate) fn chrome_resize_permission_popover(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    height: f64,
) -> Result<(), String> {
    if !webview.label().ends_with("permission-popover") {
        return Err("Only the permission popover can resize itself.".to_string());
    }
    let win_id = window_id_for_webview(&webview, state.inner());
    if height.is_finite() {
        crate::popovers::resize_permission_popover_to_height(&app, &win_id, height);
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn chrome_get_site_info(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let (active_tab, is_private, keep_signed_in) = {
        let guard = state.inner.read().unwrap();
        let win = guard.window(&win_id);
        (
            win.and_then(|w| w.active_tab()).cloned(),
            win.map(|w| w.is_private).unwrap_or(false),
            guard.browser_settings.keep_signed_in,
        )
    };
    let Some(tab) = active_tab else {
        return Ok(json!({ "isWeb": false }));
    };
    if !tab.is_web() {
        return Ok(json!({ "isWeb": false, "url": tab.url }));
    }
    let Ok(parsed) = Url::parse(&tab.url) else {
        return Ok(json!({ "isWeb": false, "url": tab.url }));
    };
    let scheme = parsed.scheme().to_ascii_lowercase();
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let origin = parsed.origin().ascii_serialization().to_ascii_lowercase();
    let is_https = scheme == "https";

    let cert = if let Some(tab_wv) = app.get_webview(&tab.id) {
        let rx = crate::native::inspect_webview_certificate_native(&tab_wv);
        tokio::time::timeout(std::time::Duration::from_millis(800), rx)
            .await
            .ok()
            .and_then(|r| r.ok())
            .unwrap_or_default()
    } else {
        crate::native::SiteCertificateInfo::default()
    };

    let cookie_count = if !host.is_empty() {
        let rx = crate::native::count_cookies_for_host_native(
            &app,
            host.clone(),
            is_private,
            keep_signed_in,
        );
        tokio::time::timeout(std::time::Duration::from_millis(800), rx)
            .await
            .ok()
            .and_then(|r| r.ok())
            .unwrap_or(0)
    } else {
        0
    };

    let perm_val = |perm: &str| -> String {
        state
            .get_site_permission(&win_id, &origin, perm)
            .unwrap_or_else(|| "default".to_string())
    };
    let permissions = json!({
        "camera": perm_val("camera"),
        "microphone": perm_val("microphone"),
        "location": perm_val("location"),
        "notifications": perm_val("notifications"),
        "autoplay": perm_val("autoplay"),
        "popups": perm_val("popups"),
        "clipboard": perm_val("clipboard"),
        "screen_capture": perm_val("screen_capture"),
    });

    let blocked_count = state
        .blocked_counts
        .lock()
        .unwrap()
        .get(&tab.id)
        .copied()
        .unwrap_or(0);

    let host_for_kc = host.clone();
    let saved_credentials = tokio::task::spawn_blocking(move || {
        crate::native::keychain_list_credentials_for_host_native(&host_for_kc)
    })
    .await
    .unwrap_or_default();

    let (content_blocker_enabled, content_blocker_paused, default_permissions) = {
        let guard = state.inner.read().unwrap();
        let enabled = guard.browser_settings.content_blocker_enabled;
        let paused = guard
            .browser_settings
            .content_blocker_allowlist
            .iter()
            .any(|h| h.eq_ignore_ascii_case(&host));
        let p = &guard.browser_settings.permissions;
        let defs = json!({
            "camera": p.camera,
            "microphone": p.microphone,
            "location": p.location,
            "notifications": p.notifications,
            "autoplay": p.autoplay,
            "popups": p.popups,
            "clipboard": p.clipboard,
            "screen_capture": p.screen_capture,
        });
        (enabled, paused, defs)
    };

    Ok(json!({
        "isWeb": true,
        "tabId": tab.id,
        "url": tab.url,
        "scheme": scheme,
        "host": host,
        "origin": origin,
        "isSecure": is_https,
        "isPrivate": is_private,
        "certificate": cert,
        "cookieCount": cookie_count,
        "permissions": permissions,
        "defaultPermissions": default_permissions,
        "savedCredentials": saved_credentials,
        "contentBlockerEnabled": content_blocker_enabled,
        "contentBlockerPaused": content_blocker_paused,
        "blockedCount": blocked_count,
    }))
}

#[tauri::command]
pub(crate) async fn chrome_show_site_certificate(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    hide_site_info_popover_now(&app, &win_id);
    let tab_id = {
        let guard = state.inner.read().unwrap();
        guard
            .window(&win_id)
            .and_then(|w| w.active_tab())
            .filter(|t| t.is_web())
            .map(|t| t.id.clone())
    };
    let Some(tid) = tab_id else {
        return Ok(json!({ "ok": true, "shown": false }));
    };
    let Some(tab_wv) = app.get_webview(&tid) else {
        return Ok(json!({ "ok": true, "shown": false }));
    };
    let rx = crate::native::show_webview_certificate_panel_native(&tab_wv);
    let shown = tokio::time::timeout(std::time::Duration::from_secs(5), rx)
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or(false);
    Ok(json!({ "ok": true, "shown": shown }))
}

fn sync_open_tabs_permission_state(
    app: &AppHandle,
    state: &AppState,
    origin: &str,
    permission: &str,
) {
    let target_origin = crate::storage::normalize_origin(origin);
    if target_origin.is_empty() {
        return;
    }
    let matching_tabs: Vec<(String, String)> = {
        let guard = state.inner.read().unwrap();
        let mut out = Vec::new();
        for win in guard.windows.values() {
            for tab in &win.tabs {
                if !tab.is_web() || !win.created_tab_webviews.contains(&tab.id) {
                    continue;
                }
                if crate::storage::normalize_origin(&tab.url) == target_origin {
                    out.push((win.id.clone(), tab.id.clone()));
                }
            }
        }
        out
    };
    let perm_key = match permission.trim().to_ascii_lowercase().as_str() {
        "location" | "geolocation" => "geolocation",
        "camera" => "camera",
        "microphone" => "microphone",
        "notifications" | "notification" => "notifications",
        _ => return,
    };
    let perm_json = serde_json::to_string(perm_key).unwrap_or_else(|_| "\"\"".to_string());
    for (wid, tid) in matching_tabs {
        let eff = state.effective_site_permission_state(&wid, &target_origin, permission);
        let state_json = serde_json::to_string(eff).unwrap_or_else(|_| "\"denied\"".to_string());
        if let Some(wv) = app.get_webview(&tid) {
            let js = format!(
                "(function(){{ try {{ var fn = globalThis[Symbol.for('__wb_sync_site_perm')]; if (typeof fn === 'function') fn({perm_json}, {state_json}); }} catch(e){{}} }})();"
            );
            let _ = wv.eval(&js);
        }
    }
}

#[tauri::command]
pub(crate) fn chrome_set_site_permission(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    origin: String,
    permission: String,
    decision: String,
) -> Value {
    let win_id = window_id_for_webview(&webview, state.inner());
    let dec = decision.trim().to_ascii_lowercase();
    let is_autoplay_mute = permission.eq_ignore_ascii_case("autoplay") && dec == "mute";
    if dec == "allow" || dec == "deny" || is_autoplay_mute {
        state.set_site_permission(&win_id, &origin, &permission, &dec);
    } else {
        state.remove_site_permission(&win_id, &origin, &permission);
    }
    if dec != "allow" {
        crate::native::clear_session_permission(&origin, &permission);
    } else {
        // Trigger macOS OS-level TCC prompt (Camera / Microphone / Location / Notifications)
        // right away when the user explicitly grants a site permission so Navigator appears
        // in System Settings and the site can access hardware immediately.
        let _ = crate::native::ensure_os_permission_native(&app, permission.clone());
    }
    sync_open_tabs_permission_state(&app, state.inner(), &origin, &permission);
    if !state.is_window_private(&win_id) {
        let rules = state.site_permissions.list();
        emit_to_all_windows_chrome(
            &app,
            state.inner(),
            "browser-settings",
            "site-permissions-updated",
            json!({ "rules": rules }),
        );
    }
    json!({ "ok": true })
}

#[tauri::command]
pub(crate) async fn chrome_forget_site(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    origin_or_url: String,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let is_private = state.is_window_private(&win_id);
    let host = normalize_domain_filter(&origin_or_url)
        .ok_or_else(|| "Invalid site domain.".to_string())?;
    let origin = crate::storage::normalize_origin(&origin_or_url);

    let rx = crate::native::clear_website_data_native(&app, Some(vec![host.clone()]), false);
    let ok = tokio::time::timeout(std::time::Duration::from_secs(10), rx)
        .await
        .ok()
        .and_then(|r| r.ok())
        .unwrap_or(false);

    let removed_perms = state.site_permissions.remove_for_origin(&origin);
    crate::native::clear_session_permissions_for_origin(&origin);
    for p in ["camera", "microphone", "location", "notifications"] {
        sync_open_tabs_permission_state(&app, state.inner(), &origin, p);
    }
    state.site_zoom.reset_for_url(&origin_or_url);
    let removed_history = if !is_private {
        state.history.delete_domain(&host)
    } else {
        0
    };

    if !is_private {
        emit_to_all_windows_chrome(&app, state.inner(), "browser-history", "history-updated", ());
        let rules = state.site_permissions.list();
        emit_to_all_windows_chrome(
            &app,
            state.inner(),
            "browser-settings",
            "site-permissions-updated",
            json!({ "rules": rules }),
        );
    }

    hide_site_info_popover_now(&app, &win_id);

    let active_tab_id = {
        let guard = state.inner.read().unwrap();
        guard
            .window(&win_id)
            .and_then(|w| w.active_tab())
            .filter(|t| t.is_web())
            .map(|t| t.id.clone())
    };
    if let Some(tid) = active_tab_id {
        let _ = reload_tab_by_id(&app, state.inner(), &tid);
    }

    Ok(json!({
        "ok": ok,
        "host": host,
        "removedHistory": removed_history,
        "removedPermissions": removed_perms,
    }))
}

#[tauri::command]
pub(crate) async fn chrome_delete_saved_credential(
    host: String,
    username: String,
) -> Result<Value, String> {
    let deleted = tokio::task::spawn_blocking(move || {
        crate::native::keychain_delete_credential_native(&host, &username)
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(json!({ "ok": true, "deleted": deleted }))
}

#[tauri::command]
pub(crate) fn chrome_open_dropped_text_in_new_tab(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    text: String,
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(state.snapshot_for_window(&win_id));
    }
    if let Some(page) = InternalPage::from_url(trimmed) {
        return open_or_focus_internal_page_in_window(&app, state.inner(), &win_id, page);
    }
    let search_engine = {
        let guard = state.inner.read().unwrap();
        guard.browser_settings.search_engine.clone()
    };
    let parsed = normalize_user_navigation_input(trimmed, &search_engine)?;
    let after = state
        .inner
        .read()
        .unwrap()
        .window(&win_id)
        .and_then(|w| w.active_tab_id.clone());
    let _ = open_url_in_new_tab_in_window(
        &app,
        state.inner(),
        &win_id,
        parsed.as_str(),
        true,
        after.as_deref(),
    )?;
    Ok(state.snapshot_for_window(&win_id))
}

#[tauri::command]
pub(crate) async fn chrome_read_local_image(path: String) -> Result<Value, String> {
    let trimmed = path.trim().to_string();
    if trimmed.is_empty() {
        return Err("Image path is missing.".to_string());
    }
    tokio::task::spawn_blocking(move || {
        let p = PathBuf::from(&trimmed);
        if !p.is_file() {
            return Err("Image file not found.".to_string());
        }
        if !is_supported_image_path(&p) {
            return Err("Unsupported image format.".to_string());
        }
        let meta = std::fs::metadata(&p).map_err(|e| format!("Failed to read image: {e}"))?;
        let size_bytes = meta.len();
        const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;
        if size_bytes > MAX_IMAGE_BYTES {
            return Err("Image exceeds the 64 MB built-in viewer limit.".to_string());
        }
        let bytes = std::fs::read(&p).map_err(|e| format!("Failed to read image: {e}"))?;
        let mime = image_mime_for_path(&p);
        let b64 = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &bytes);
        let data_url = format!("data:{mime};base64,{b64}");
        let filename = p
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("image")
            .to_string();
        Ok(json!({
            "ok": true,
            "filename": filename,
            "path": p.to_string_lossy().to_string(),
            "mime": mime,
            "sizeBytes": size_bytes,
            "dataUrl": data_url,
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) fn chrome_reveal_local_file(path: String) -> Result<(), String> {
    let p = Path::new(path.trim());
    if !p.exists() {
        return Err("File not found.".to_string());
    }
    reveal_file_in_file_manager(p)
}

#[tauri::command]
pub(crate) fn chrome_open_local_file_externally(path: String) -> Result<(), String> {
    let p = Path::new(path.trim());
    if !p.is_file() {
        return Err("File not found.".to_string());
    }
    open_downloaded_file(p)
}

#[tauri::command]
pub(crate) async fn chrome_list_all_credentials() -> Vec<crate::native::SavedCredentialSummary> {
    tokio::task::spawn_blocking(crate::native::keychain_list_all_credentials_native)
        .await
        .unwrap_or_default()
}

#[tauri::command]
pub(crate) async fn chrome_reveal_credential(
    host: String,
    username: String,
) -> Result<String, String> {
    crate::native::authenticate_local_user_native(
        "Authenticate to view saved password".to_string(),
    )
    .await
    .map_err(|_| "Authentication canceled.".to_string())??;
    tokio::task::spawn_blocking(move || {
        crate::native::keychain_get_credential_password_native(&host, &username)
            .ok_or_else(|| "Password not found in Keychain.".to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn chrome_copy_credential_password(
    host: String,
    username: String,
) -> Result<Value, String> {
    crate::native::authenticate_local_user_native(
        "Authenticate to copy saved password".to_string(),
    )
    .await
    .map_err(|_| "Authentication canceled.".to_string())??;
    let pw = tokio::task::spawn_blocking(move || {
        crate::native::keychain_get_credential_password_native(&host, &username)
            .ok_or_else(|| "Password not found in Keychain.".to_string())
    })
    .await
    .map_err(|e| e.to_string())??;
    crate::native::copy_secret_to_clipboard_native(&pw, 45);
    Ok(json!({ "ok": true, "clearAfterSecs": 45 }))
}

#[tauri::command]
pub(crate) fn chrome_lock_passwords() -> Value {
    crate::native::lock_passwords_auth_native();
    json!({ "ok": true, "unlocked": false })
}

#[tauri::command]
pub(crate) async fn chrome_import_credentials_csv(app: AppHandle) -> Result<Value, String> {
    let Some(path) = crate::native::pick_import_csv_native(&app)
        .await
        .map_err(|_| "File picker canceled.".to_string())?
    else {
        return Ok(json!({ "canceled": true, "imported": 0, "skipped": 0 }));
    };
    tokio::task::spawn_blocking(move || {
        let raw = std::fs::read_to_string(&path)
            .map_err(|e| format!("Could not read CSV file: {e}"))?;
        let rows = crate::passwords_csv::parse_credentials_csv(&raw);
        let mut imported = 0usize;
        let mut skipped = 0usize;
        for row in rows {
            if crate::native::keychain_save_credential_native(
                &row.host,
                &row.username,
                &row.password,
                row.is_https,
            )
            .is_ok()
            {
                imported += 1;
            } else {
                skipped += 1;
            }
        }
        Ok(json!({ "canceled": false, "imported": imported, "skipped": skipped }))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn chrome_export_credentials_csv(app: AppHandle) -> Result<Value, String> {
    crate::native::authenticate_local_user_native(
        "Authenticate to export saved passwords".to_string(),
    )
    .await
    .map_err(|_| "Authentication canceled.".to_string())??;
    let Some(path) =
        crate::native::pick_export_csv_native(&app, "navigator-passwords.csv".to_string())
            .await
            .map_err(|_| "Save dialog canceled.".to_string())?
    else {
        return Ok(json!({ "canceled": true, "exported": 0 }));
    };
    tokio::task::spawn_blocking(move || {
        let summaries = crate::native::keychain_list_all_credentials_native();
        let mut creds = Vec::with_capacity(summaries.len());
        for s in summaries {
            if let Some(pw) =
                crate::native::keychain_get_credential_password_native(&s.host, &s.username)
            {
                creds.push(crate::native::SavedCredential {
                    host: s.host,
                    username: s.username,
                    password: pw,
                });
            }
        }
        let csv = crate::passwords_csv::format_credentials_csv(&creds);
        std::fs::write(&path, csv.as_bytes())
            .map_err(|e| format!("Could not write CSV file: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(json!({
            "canceled": false,
            "exported": creds.len(),
            "path": path.to_string_lossy().to_string(),
        }))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) fn chrome_get_autofill_profiles(
    state: State<'_, Arc<AppState>>,
) -> Vec<crate::storage::AutofillProfile> {
    state.autofill.list()
}

#[tauri::command]
pub(crate) fn chrome_save_autofill_profile(
    state: State<'_, Arc<AppState>>,
    profile: crate::storage::AutofillProfile,
) -> crate::storage::AutofillProfile {
    state.autofill.save(profile)
}

#[tauri::command]
pub(crate) fn chrome_delete_autofill_profile(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> bool {
    state.autofill.delete(&id)
}

#[tauri::command]
pub(crate) async fn chrome_save_credential(
    host: String,
    username: String,
    password: String,
) -> Result<(), String> {
    let clean_host = host
        .trim()
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .split('/')
        .next()
        .unwrap_or("")
        .to_string();
    tokio::task::spawn_blocking(move || {
        crate::native::keychain_save_credential_native(&clean_host, &username, &password, true)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn chrome_update_credential(
    old_host: String,
    old_username: String,
    host: String,
    username: String,
    password: String,
) -> Result<(), String> {
    crate::native::authenticate_local_user_native(
        "Authenticate to update saved password".to_string(),
    )
    .await
    .map_err(|_| "Authentication canceled.".to_string())??;
    let clean_host = host
        .trim()
        .trim_start_matches("http://")
        .trim_start_matches("https://")
        .split('/')
        .next()
        .unwrap_or("")
        .to_string();
    tokio::task::spawn_blocking(move || {
        if !old_host.eq_ignore_ascii_case(&clean_host) || old_username != username {
            let _ = crate::native::keychain_delete_credential_native(&old_host, &old_username);
        }
        crate::native::keychain_save_credential_native(&clean_host, &username, &password, true)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) fn chrome_print_active_tab(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    hide_menu_popover_now(&app, &win_id);
    let active = state
        .inner
        .read()
        .unwrap()
        .window(&win_id)
        .and_then(|w| w.active_tab())
        .map(|t| (t.id.clone(), t.url.clone()));
    if let Some((tid, url)) = active {
        if is_tab_pdf_viewer_target(&tid, &url) {
            let _ = crate::native::native_pdf_print(&app, &win_id);
            return Ok(());
        }
        if let Some(sv) = app.get_webview(&tid) {
            let _ = sv.eval("window.print();");
        }
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn chrome_save_active_page(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<bool, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    hide_menu_popover_now(&app, &win_id);
    let active = state
        .inner
        .read()
        .unwrap()
        .window(&win_id)
        .and_then(|w| w.active_tab())
        .filter(|t| t.is_web())
        .map(|t| (t.id.clone(), t.url.clone()))
        .ok_or_else(|| "No web page active.".to_string())?;
    if is_tab_pdf_viewer_target(&active.0, &active.1) {
        let res = save_active_pdf_copy_inner(&app, state.inner(), &win_id).await?;
        let saved = !res.get("canceled").and_then(|v| v.as_bool()).unwrap_or(true);
        return Ok(saved);
    }
    save_active_page_as(&app, state.inner(), &active.0).await
}

#[tauri::command]
pub(crate) async fn chrome_view_active_page_source(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    hide_menu_popover_now(&app, &win_id);
    let tid = state
        .inner
        .read()
        .unwrap()
        .window(&win_id)
        .and_then(|w| w.active_tab())
        .filter(|t| t.is_web())
        .map(|t| t.id.clone())
        .ok_or_else(|| "No web page active.".to_string())?;
    open_view_source_for_tab(&app, state.inner(), &win_id, &tid).await
}

#[tauri::command]
pub(crate) fn chrome_get_page_source(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Value {
    let found = state.view_source_entries.lock().unwrap().get(&id).cloned();
    match found {
        Some((url, html)) => json!({ "ok": true, "url": url, "html": html }),
        None => json!({ "ok": false, "url": "", "html": "" }),
    }
}

#[tauri::command]
pub(crate) fn chrome_hard_reload(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let tid = state
        .inner
        .read()
        .unwrap()
        .window(&win_id)
        .and_then(|w| w.active_tab())
        .map(|t| t.id.clone());
    if let Some(tid) = tid {
        hard_reload_tab_by_id(&app, state.inner(), &tid)?;
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn chrome_toggle_site_content_blocker(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    host: String,
) -> Result<Value, String> {
    let clean = host
        .trim()
        .trim_start_matches('.')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if clean.is_empty() {
        return Err("Invalid host.".to_string());
    }
    let (settings, paused_now) = {
        let mut guard = state.inner.write().unwrap();
        let list = &mut guard.browser_settings.content_blocker_allowlist;
        let paused = if let Some(pos) = list.iter().position(|h| h.eq_ignore_ascii_case(&clean)) {
            list.remove(pos);
            false
        } else {
            list.push(clean.clone());
            true
        };
        guard.browser_settings.sanitize();
        (guard.browser_settings.clone(), paused)
    };
    save_browser_settings(&state.data_dir, &settings)?;
    apply_browser_settings_live(&app, state.inner());
    let win_id = window_id_for_webview(&webview, state.inner());
    if let Some(tid) = state
        .inner
        .read()
        .unwrap()
        .window(&win_id)
        .and_then(|w| w.active_tab())
        .map(|t| t.id.clone())
    {
        let _ = reload_tab_by_id(&app, state.inner(), &tid);
    }
    Ok(json!({ "ok": true, "host": clean, "paused": paused_now }))
}

#[tauri::command]
pub(crate) fn chrome_close_tabs(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    tab_ids: Vec<String>,
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    close_tabs_by_ids(&app, state.inner(), &win_id, &tab_ids)
}

#[tauri::command]
pub(crate) fn chrome_pin_tabs(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    tab_ids: Vec<String>,
    pinned: bool,
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    pin_tabs_by_ids(&app, state.inner(), &win_id, &tab_ids, pinned)
}

#[tauri::command]
pub(crate) async fn chrome_mute_tabs(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    tab_ids: Vec<String>,
    muted: bool,
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    for tid in &tab_ids {
        let updated = {
            let mut guard = state.inner.write().unwrap();
            guard.tab_by_id_mut(tid).and_then(|t| {
                if t.is_home() {
                    None
                } else {
                    t.muted = muted;
                    Some(muted)
                }
            })
        };
        if let Some(m) = updated {
            let _ = eval_tab_dispatch(
                &app,
                state.inner(),
                tid,
                json!({ "type": "SET_TAB_MUTED", "muted": m }),
                false,
            )
            .await;
        }
    }
    let snap = state.snapshot_for_window(&win_id);
    emit_chrome_state_snapshot_for_window(&app, state.inner(), &win_id, &snap);
    Ok(snap)
}

#[tauri::command]
pub(crate) fn chrome_reload_tabs(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    tab_ids: Vec<String>,
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    reload_tabs_by_ids(&app, state.inner(), &win_id, &tab_ids)
}

#[tauri::command]
pub(crate) fn chrome_duplicate_tabs(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    tab_ids: Vec<String>,
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    duplicate_tabs_by_ids(&app, state.inner(), &win_id, &tab_ids)
}

#[tauri::command]
pub(crate) fn chrome_pause_download(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> DownloadsSnapshot {
    let _ = state.downloads.request_pause(&id);
    emit_downloads_state(&app, state.inner());
    state.downloads_snapshot()
}

#[tauri::command]
pub(crate) fn chrome_resume_download(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<DownloadsSnapshot, String> {
    crate::downloader::resume_http_download(app.clone(), state.inner().clone(), id)?;
    Ok(state.downloads_snapshot())
}

#[tauri::command]
pub(crate) fn chrome_start_download_drag(
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<Value, String> {
    let path_opt = {
        let items = state.downloads.items.lock().unwrap();
        items
            .iter()
            .find(|i| i.id == id && i.state == DownloadState::Completed)
            .map(|i| std::path::PathBuf::from(&i.path))
    };
    let Some(path) = path_opt else {
        return Ok(json!({ "ok": false, "started": false }));
    };
    if !path.is_file() {
        return Ok(json!({ "ok": false, "started": false }));
    }
    let started = crate::native::start_file_drag_native(&webview, path);
    Ok(json!({ "ok": true, "started": started }))
}

#[tauri::command]
pub(crate) async fn chrome_detect_importable_browsers() -> Vec<crate::importer::DetectedBrowser> {
    tokio::task::spawn_blocking(crate::importer::detect_importable_browsers)
        .await
        .unwrap_or_default()
}

#[tauri::command]
pub(crate) async fn chrome_import_browser_data(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    browser_id: String,
    import_bookmarks: bool,
    import_history: bool,
) -> Result<crate::importer::ImportReport, String> {
    let st = state.inner().clone();
    let report = tokio::task::spawn_blocking(move || {
        crate::importer::import_browser_data(&st, &browser_id, import_bookmarks, import_history)
    })
    .await
    .map_err(|e| e.to_string())??;
    if report.bookmarks_imported > 0 {
        emit_bookmarks_updated(&app, state.inner());
    }
    Ok(report)
}

#[tauri::command]
pub(crate) fn chrome_open_about_window(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    open_or_focus_about_window(&app, state.inner(), false)
}

#[tauri::command]
pub(crate) fn chrome_get_updater_state(
    state: State<'_, Arc<AppState>>,
) -> crate::updater::UpdaterSnapshot {
    state.updater.snapshot()
}

#[tauri::command]
pub(crate) async fn chrome_check_for_updates(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<crate::updater::UpdaterSnapshot, String> {
    Ok(crate::updater::check_for_updates(app, state.inner().clone()).await)
}

#[tauri::command]
pub(crate) async fn chrome_install_update(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<crate::updater::UpdaterSnapshot, String> {
    crate::updater::install_available_update(app, state.inner().clone()).await
}

#[tauri::command]
pub(crate) fn chrome_apply_update(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<crate::updater::UpdaterSnapshot, String> {
    crate::updater::apply_staged_update_and_restart(app, state.inner().clone())
}

#[tauri::command]
pub(crate) fn chrome_set_update_repo(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    repo: String,
) -> Result<crate::updater::UpdaterSnapshot, String> {
    let clean = crate::updater::sanitize_github_repo(&repo);
    if !repo.trim().is_empty() && clean.is_empty() {
        return Err("Enter a valid GitHub repository like owner/repo.".to_string());
    }
    {
        let mut guard = state.inner.write().unwrap();
        guard.browser_settings.update_repo = clean.clone();
        guard.browser_settings.sanitize();
        let _ = save_browser_settings(&state.data_dir, &guard.browser_settings);
    }
    let snap = state.updater.set_repo(&clean);
    crate::updater::emit_updater_state(&app, state.inner(), &snap);
    Ok(snap)
}

// ── Split Tabs & Tab Hover Card Commands ─────────────────────────────────────

#[tauri::command]
pub(crate) fn chrome_split_tabs(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    split_tab_with_active_in_window(&app, state.inner(), &win_id, tab_id.trim())
}

#[tauri::command]
pub(crate) fn chrome_split_with_new_tab(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    split_with_new_tab_in_window(&app, state.inner(), &win_id)
}

#[tauri::command]
pub(crate) fn chrome_unsplit_tab(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
    dissolve_all: Option<bool>,
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    unsplit_tab_in_window(
        &app,
        state.inner(),
        &win_id,
        tab_id.trim(),
        dissolve_all.unwrap_or(false),
    )
}

#[tauri::command]
pub(crate) fn chrome_swap_split_panes(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
    direction: i32,
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    move_split_pane_in_window(&app, state.inner(), &win_id, tab_id.trim(), direction)
}

#[tauri::command]
pub(crate) fn chrome_focus_pane(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    if let Some(tid) = tab_id_for_pane_webview_label(&win_id, webview.label()) {
        let _ = focus_split_pane_by_tab_id(&app, state.inner(), &win_id, &tid);
    }
}

#[tauri::command]
pub(crate) fn chrome_show_tab_hover_card(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
    anchor_x: f64,
    anchor_w: f64,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    show_tab_hover_card(&app, state.inner(), &win_id, tab_id.trim(), anchor_x, anchor_w);
}

#[tauri::command]
pub(crate) fn chrome_hide_tab_hover_card(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    hide_tab_hover_card_now(&app, &win_id);
}

#[tauri::command]
pub(crate) fn chrome_tab_hover_card_hover(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    source: String,
    hovered: bool,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    set_tab_hover_card_hover(&app, &win_id, source.trim(), hovered);
}

#[tauri::command]
pub(crate) fn chrome_toggle_tab_bookmark(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let (url, title, favicon) = {
        let guard = state.inner.read().unwrap();
        let Some(tab) = guard
            .window(&win_id)
            .and_then(|w| w.tab_by_id(tab_id.trim()))
        else {
            return Err("Tab not found.".to_string());
        };
        if !tab.is_web() {
            return Err("Only web pages can be bookmarked.".to_string());
        }
        (tab.url.clone(), tab.title.clone(), tab.favicon.clone())
    };
    let (bookmarked, _) = state.bookmarks.toggle(&url, Some(&title), favicon)?;
    emit_bookmarks_updated(&app, state.inner());
    emit_chrome_state_all_windows(&app, state.inner());
    Ok(json!({ "bookmarked": bookmarked }))
}

#[tauri::command]
pub(crate) fn chrome_open_bookmark_popover(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    tab_id: Option<String>,
    anchor_x: Option<f64>,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    open_bookmark_popover_for_tab(&app, state.inner(), &win_id, tab_id.as_deref(), anchor_x)
}

#[tauri::command]
pub(crate) fn chrome_hide_bookmark_popover(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    hide_bookmark_popover_now(&app, &win_id);
}

#[tauri::command]
pub(crate) fn chrome_resize_bookmark_popover(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    height: f64,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    resize_bookmark_popover(&app, state.inner(), &win_id, height);
}

// ── Safe Browsing ─────────────────────────────────────────────────────────────

#[tauri::command]
pub(crate) fn chrome_get_safe_browsing_status() -> Value {
    serde_json::to_value(crate::safebrowsing::status()).unwrap_or_else(|_| json!({}))
}

// ── macOS Share Sheet & AirDrop ───────────────────────────────────────────────

#[tauri::command]
pub(crate) fn chrome_share_active_page(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    anchor_x: Option<f64>,
    anchor_y: Option<f64>,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let active_web = {
        let guard = state.inner.read().unwrap();
        guard
            .window(&win_id)
            .and_then(|w| w.active_tab())
            .filter(|t| t.is_web())
            .map(|t| (t.url.clone(), t.title.clone()))
    };
    let Some((url, title)) = active_web else {
        return Err("No web page to share.".to_string());
    };
    // When triggered from the 3-dot menu (which hides immediately), anchor to browser-bar
    // right below the menu button so the native macOS Share Sheet / AirDrop picker opens cleanly.
    let bar_lbl = win_wv_label(&win_id, "browser-bar");
    let (target_wv, ax, ay) = if webview.label() != bar_lbl {
        if let Some(bar_wv) = app.get_webview(&bar_lbl) {
            let win_w = app
                .get_window(&win_id)
                .and_then(|w| {
                    let scale = w.scale_factor().unwrap_or(1.0);
                    w.inner_size().ok().map(|s| s.to_logical::<f64>(scale).width)
                })
                .unwrap_or(1000.0);
            let top_h = top_chrome_height(state.inner());
            (
                bar_wv,
                anchor_x.or(Some((win_w - 28.0).max(20.0))),
                anchor_y.or(Some((top_h - 4.0).max(28.0))),
            )
        } else {
            (webview, anchor_x, anchor_y)
        }
    } else {
        (webview, anchor_x, anchor_y)
    };
    crate::native::show_share_sheet_native(&target_wv, url, Some(title), ax, ay);
    Ok(json!({ "ok": true }))
}

// ── PDF Tools (Native PDFKit Backend + Undo/Redo History) ────────────────────

#[derive(Clone)]
struct PdfWorkingHistory {
    orig_url: String,
    revisions: Vec<PathBuf>,
    cursor: usize,
    next_rev_id: u64,
}

impl PdfWorkingHistory {
    fn new(orig_url: String, initial_path: PathBuf) -> Self {
        Self {
            orig_url,
            revisions: vec![initial_path],
            cursor: 0,
            next_rev_id: 1,
        }
    }

    fn current_path(&self) -> PathBuf {
        self.revisions[self.cursor].clone()
    }

    fn can_undo(&self) -> bool {
        self.cursor > 0
    }

    fn can_redo(&self) -> bool {
        self.cursor + 1 < self.revisions.len()
    }

    fn matches_url(&self, base_url: &str) -> bool {
        if self.orig_url == base_url {
            return true;
        }
        self.revisions.iter().any(|p| {
            Url::from_file_path(p)
                .ok()
                .map(|u| u.to_string() == base_url)
                .unwrap_or(false)
        })
    }
}

fn is_temp_pdf_working_file(path: &Path) -> bool {
    path.parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        == Some("pdf_working")
}

fn pdf_working_map() -> &'static std::sync::Mutex<HashMap<String, PdfWorkingHistory>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<HashMap<String, PdfWorkingHistory>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

pub(crate) fn clear_pdf_working_copy_for_tab(tab_id: &str) {
    if let Some(hist) = pdf_working_map().lock().unwrap().remove(tab_id) {
        for p in hist.revisions {
            if is_temp_pdf_working_file(&p) {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
}

fn sanitize_pdf_tab_key(tab_id: &str) -> String {
    tab_id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn strip_url_fragment(raw: &str) -> String {
    match raw.split_once('#') {
        Some((base, _)) => base.to_string(),
        None => raw.to_string(),
    }
}

fn pdf_remote_fetch_inflight() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static SET: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    SET.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
}

/// Fast synchronous lookup for a PDF tab's local/cached file path (returns `(pref_key, path)`).
pub(crate) fn cached_pdf_path_for_tab(tab_id: &str, raw_url: &str) -> Option<(String, PathBuf)> {
    let base_url = strip_url_fragment(raw_url);
    {
        let map = pdf_working_map().lock().unwrap();
        if let Some(hist) = map.get(tab_id) {
            let cur = hist.current_path();
            if cur.exists() && hist.matches_url(&base_url) {
                return Some((hist.orig_url.clone(), cur));
            }
        }
    }
    if base_url.to_ascii_lowercase().starts_with("file://") {
        if let Ok(parsed) = Url::parse(&base_url) {
            if let Ok(path) = parsed.to_file_path() {
                if path.exists() {
                    pdf_working_map().lock().unwrap().insert(
                        tab_id.to_string(),
                        PdfWorkingHistory::new(base_url.clone(), path.clone()),
                    );
                    return Some((base_url, path));
                }
            }
        }
    }
    None
}

/// Canonical preference key (original URL/file path) for storing per-file last page & zoom.
pub(crate) fn pdf_pref_key_for_tab(state: &AppState, tab_id: &str) -> Option<String> {
    if let Some(hist) = pdf_working_map().lock().unwrap().get(tab_id) {
        if !hist.orig_url.is_empty() {
            return Some(hist.orig_url.clone());
        }
    }
    let guard = state.inner.read().unwrap();
    guard
        .tab_by_id(tab_id)
        .map(|t| strip_url_fragment(&t.url))
        .filter(|u| !u.is_empty())
}

/// Fetch a remote `http(s)://` PDF in the background into `<data_dir>/pdf_working/`, then
/// re-run window layout so the native PDFKit view seamlessly takes over.
pub(crate) fn ensure_remote_pdf_cached_async(
    app: AppHandle,
    state: Arc<AppState>,
    win_id: String,
    tab_id: String,
    base_url: String,
) {
    let key = format!("{tab_id}|{base_url}");
    {
        let mut inflight = pdf_remote_fetch_inflight().lock().unwrap();
        if !inflight.insert(key.clone()) {
            return;
        }
    }
    tauri::async_runtime::spawn(async move {
        let fetched = resolve_active_pdf_working_path(&app, &state, &win_id).await.is_ok();
        pdf_remote_fetch_inflight().lock().unwrap().remove(&key);
        if fetched {
            apply_layout_for_window(&app, &state, &win_id);
        }
    });
}

fn reload_native_pdf_view_preserving_state(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    tab_id: &str,
    path: PathBuf,
) {
    let (rect, native_mounted) = {
        let map = pdf_viewer_chrome_map().lock().unwrap();
        map.get(win_id)
            .map(|st| (st.last_content_rect, st.native_mounted))
            .unwrap_or(((0.0, 0.0, 600.0, 600.0), false))
    };
    if native_mounted {
        if let Some(window) = app.get_window(win_id) {
            let is_light = {
                let g = state.inner.read().unwrap();
                let is_priv = g.window(win_id).map(|w| w.is_private).unwrap_or(false);
                resolve_effective_is_light(&g.browser_settings.theme) && !is_priv
            };
            crate::native::sync_native_pdf_view(
                &window,
                win_id,
                tab_id,
                Some(path),
                rect,
                is_light,
                None,
                None,
                true,
            );
            return;
        }
    }
    if let Some(wv) = app.get_webview(tab_id) {
        crate::native::load_file_url_native(&wv, &path);
    }
}

/// Commit a PDF mutation that was already applied live in `PDFView` (e.g. freehand ink drawing
/// or direct selection highlight) into the Undo/Redo stack without reloading or jumping scroll.
pub(crate) fn commit_external_pdf_mutation(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    tab_id: &str,
    staged_path: PathBuf,
) -> (bool, bool) {
    let (orig_url, next_rev) = {
        let map = pdf_working_map().lock().unwrap();
        if let Some(hist) = map.get(tab_id) {
            (hist.orig_url.clone(), hist.next_rev_id)
        } else {
            let fallback = pdf_pref_key_for_tab(state, tab_id).unwrap_or_default();
            (fallback, 1)
        }
    };
    let dest = next_pdf_working_output_path(state, tab_id, next_rev);
    let moved = std::fs::rename(&staged_path, &dest)
        .or_else(|_| {
            std::fs::copy(&staged_path, &dest).map(|_| ())
                .inspect(|_| {
                    let _ = std::fs::remove_file(&staged_path);
                })
        })
        .is_ok();
    if !moved {
        let _ = std::fs::remove_file(&staged_path);
        return (false, false);
    }

    let (can_undo, can_redo) = {
        let mut map = pdf_working_map().lock().unwrap();
        let hist = map
            .entry(tab_id.to_string())
            .or_insert_with(|| PdfWorkingHistory::new(orig_url, dest.clone()));
        for dropped in hist.revisions.drain((hist.cursor + 1)..) {
            if is_temp_pdf_working_file(&dropped) {
                let _ = std::fs::remove_file(&dropped);
            }
        }
        hist.revisions.push(dest.clone());
        hist.cursor = hist.revisions.len() - 1;
        hist.next_rev_id = next_rev + 1;
        while hist.revisions.len() > 21 {
            let old = hist.revisions.remove(1);
            if is_temp_pdf_working_file(&old) {
                let _ = std::fs::remove_file(&old);
            }
            hist.cursor = hist.cursor.saturating_sub(1);
        }
        (hist.can_undo(), hist.can_redo())
    };
    emit_pdf_history_sync(app, win_id, can_undo, can_redo);
    (can_undo, can_redo)
}

async fn resolve_active_pdf_working_path(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
) -> Result<(String, String, PathBuf, u64), String> {
    let active = {
        let guard = state.inner.read().unwrap();
        guard
            .window(win_id)
            .and_then(|w| w.active_tab())
            .filter(|t| t.is_web())
            .map(|t| (t.id.clone(), t.url.clone()))
    };
    let Some((tab_id, raw_url)) = active else {
        return Err("No active PDF tab.".to_string());
    };
    let base_url = strip_url_fragment(&raw_url);

    // Reuse existing cached/edited working copy if it matches either the original source URL
    // or any working revision URL in this tab's undo/redo stack.
    {
        let map = pdf_working_map().lock().unwrap();
        if let Some(hist) = map.get(&tab_id) {
            let cur = hist.current_path();
            if cur.exists() && hist.matches_url(&base_url) {
                return Ok((tab_id, hist.orig_url.clone(), cur, hist.next_rev_id));
            }
        }
    }

    // Clear stale revisions if tab navigated to a completely different PDF
    clear_pdf_working_copy_for_tab(&tab_id);

    // Local file:// PDF
    if base_url.to_ascii_lowercase().starts_with("file://") {
        let parsed = Url::parse(&base_url).map_err(|_| "Invalid local PDF URL.".to_string())?;
        let path = parsed
            .to_file_path()
            .map_err(|_| "Could not resolve local PDF file path.".to_string())?;
        if !path.exists() {
            return Err("Local PDF file not found.".to_string());
        }
        pdf_working_map()
            .lock()
            .unwrap()
            .insert(tab_id.clone(), PdfWorkingHistory::new(base_url.clone(), path.clone()));
        return Ok((tab_id, base_url, path, 1));
    }

    // Remote http(s):// PDF — download once into <data_dir>/pdf_working/
    if base_url.starts_with("http://") || base_url.starts_with("https://") {
        let (is_private, keep_signed_in, ua) = {
            let guard = state.inner.read().unwrap();
            let is_priv = guard.window(win_id).map(|w| w.is_private).unwrap_or(false);
            let keep = guard.browser_settings.keep_signed_in;
            let ua_str = guard
                .browser_settings
                .effective_user_agent(crate::native::default_safari_ua())
                .to_string();
            (is_priv, keep, ua_str)
        };
        let cookie_hdr = if let Ok(parsed_url) = Url::parse(&base_url) {
            tokio::time::timeout(
                std::time::Duration::from_secs(2),
                crate::native::get_cookie_header_for_url_native(
                    app,
                    parsed_url,
                    is_private,
                    keep_signed_in,
                ),
            )
            .await
            .ok()
            .and_then(|r| r.ok())
            .flatten()
        } else {
            None
        };

        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(25))
            .user_agent(ua)
            .build()
            .map_err(|e| format!("Could not build HTTP client: {e}"))?;
        let mut req = client.get(&base_url);
        if let Some(cookie) = cookie_hdr.filter(|c| !c.is_empty()) {
            req = req.header(reqwest::header::COOKIE, cookie);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("Failed to fetch PDF: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("PDF request returned HTTP {}.", resp.status()));
        }
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| format!("Failed to read PDF bytes: {e}"))?;
        if bytes.len() < 5 || !bytes.starts_with(b"%PDF-") {
            return Err("The active page is not a readable PDF document.".to_string());
        }

        let work_dir = state.data_dir.join("pdf_working");
        let _ = std::fs::create_dir_all(&work_dir);
        let work_path = work_dir.join(format!("{}_v0.pdf", sanitize_pdf_tab_key(&tab_id)));
        std::fs::write(&work_path, &bytes)
            .map_err(|e| format!("Failed to cache PDF working copy: {e}"))?;
        pdf_working_map()
            .lock()
            .unwrap()
            .insert(
                tab_id.clone(),
                PdfWorkingHistory::new(base_url.clone(), work_path.clone()),
            );
        return Ok((tab_id, base_url, work_path, 1));
    }

    Err("The active tab is not displaying a PDF document.".to_string())
}

fn next_pdf_working_output_path(state: &AppState, tab_id: &str, rev: u64) -> PathBuf {
    let work_dir = state.data_dir.join("pdf_working");
    let _ = std::fs::create_dir_all(&work_dir);
    work_dir.join(format!("{}_v{}.pdf", sanitize_pdf_tab_key(tab_id), rev))
}

fn emit_pdf_history_sync(app: &AppHandle, win_id: &str, can_undo: bool, can_redo: bool) {
    let payload = json!({
        "reloadInfo": true,
        "canUndo": can_undo,
        "canRedo": can_redo,
    });
    let _ = app.emit_to(
        win_wv_label(win_id, "pdf-viewer-bar"),
        "pdf-viewer-sync",
        payload.clone(),
    );
    let _ = app.emit_to(
        win_wv_label(win_id, "pdf-viewer-sidebar"),
        "pdf-viewer-sync",
        payload,
    );
}

fn commit_edited_pdf_working_copy(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    tab_id: &str,
    orig_url: String,
    _old_path: &Path,
    new_path: PathBuf,
    new_rev: u64,
) -> (bool, bool) {
    let (can_undo, can_redo) = {
        let mut map = pdf_working_map().lock().unwrap();
        let hist = map
            .entry(tab_id.to_string())
            .or_insert_with(|| PdfWorkingHistory::new(orig_url, new_path.clone()));
        // Drop any redo future beyond current cursor
        for dropped in hist.revisions.drain((hist.cursor + 1)..) {
            if is_temp_pdf_working_file(&dropped) {
                let _ = std::fs::remove_file(&dropped);
            }
        }
        hist.revisions.push(new_path.clone());
        hist.cursor = hist.revisions.len() - 1;
        hist.next_rev_id = new_rev + 1;
        // Cap revision history at 20 steps while preserving revision[0] (clean original)
        while hist.revisions.len() > 21 {
            let old = hist.revisions.remove(1);
            if is_temp_pdf_working_file(&old) {
                let _ = std::fs::remove_file(&old);
            }
            hist.cursor = hist.cursor.saturating_sub(1);
        }
        (hist.can_undo(), hist.can_redo())
    };
    reload_native_pdf_view_preserving_state(app, state, win_id, tab_id, new_path);
    emit_pdf_history_sync(app, win_id, can_undo, can_redo);
    (can_undo, can_redo)
}

#[tauri::command]
pub(crate) fn chrome_toggle_pdf_sidebar(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    section: Option<String>,
) -> bool {
    let win_id = window_id_for_webview(&webview, state.inner());
    toggle_pdf_viewer_sidebar(&app, state.inner(), &win_id, section)
}

#[tauri::command]
pub(crate) fn chrome_close_pdf_sidebar(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    close_pdf_viewer_sidebar(&app, state.inner(), &win_id);
}

#[tauri::command]
pub(crate) fn chrome_toggle_pdf_tools_popover(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<bool, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    toggle_pdf_tools_popover(&app, state.inner(), &win_id)
}

#[tauri::command]
pub(crate) fn chrome_hide_pdf_tools_popover(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    hide_pdf_tools_popover_now(&app, &win_id);
}

#[tauri::command]
pub(crate) async fn chrome_pdf_get_info(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let (tab_id, _, path, _) = resolve_active_pdf_working_path(&app, state.inner(), &win_id).await?;
    let (can_undo, can_redo) = {
        let map = pdf_working_map().lock().unwrap();
        map.get(&tab_id)
            .map(|h| (h.can_undo(), h.can_redo()))
            .unwrap_or((false, false))
    };
    let summary = tokio::task::spawn_blocking(move || crate::native::inspect_pdf_file_native(&path))
        .await
        .map_err(|e| format!("PDF inspection task failed: {e}"))??;
    Ok(json!({
        "title": summary.title,
        "author": summary.author,
        "pageCount": summary.page_count,
        "outline": summary.outline,
        "canUndo": can_undo,
        "canRedo": can_redo,
    }))
}

#[tauri::command]
pub(crate) async fn chrome_pdf_get_thumbnails(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    start_page: Option<usize>,
    max_pages: Option<usize>,
) -> Result<Vec<Value>, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let (_, _, path, _) = resolve_active_pdf_working_path(&app, state.inner(), &win_id).await?;
    let start = start_page.unwrap_or(1).max(1);
    let max_p = max_pages.unwrap_or(12).clamp(1, 24);
    let thumbs = tokio::task::spawn_blocking(move || {
        crate::native::render_pdf_thumbnails_native(&path, start, max_p, 130.0)
    })
    .await
    .map_err(|e| format!("PDF thumbnail task failed: {e}"))??;
    Ok(thumbs
        .into_iter()
        .map(|(page, data_url)| json!({ "page": page, "dataUrl": data_url }))
        .collect())
}

#[tauri::command]
pub(crate) async fn chrome_pdf_search(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    query: String,
) -> Result<Vec<crate::native::PdfSearchMatch>, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let (_, _, path, _) = resolve_active_pdf_working_path(&app, state.inner(), &win_id).await?;
    tokio::task::spawn_blocking(move || crate::native::search_pdf_text_native(&path, &query, 60))
        .await
        .map_err(|e| format!("PDF search task failed: {e}"))?
}

#[tauri::command]
pub(crate) fn chrome_pdf_go_to_page(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    page: usize,
    total_pages: Option<usize>,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let active_id = {
        let guard = state.inner.read().unwrap();
        guard
            .window(&win_id)
            .and_then(|w| w.active_tab())
            .filter(|t| t.is_web())
            .map(|t| t.id.clone())
    };
    let Some(tab_id) = active_id else {
        return Err("No active PDF tab.".to_string());
    };
    let target_page = page.max(1);
    let total = total_pages.unwrap_or(target_page).max(1);
    let native_mounted = pdf_viewer_chrome_map()
        .lock()
        .unwrap()
        .get(&win_id)
        .map(|st| st.native_mounted)
        .unwrap_or(false);
    if native_mounted {
        crate::native::native_pdf_go_to_page(&app, &win_id, target_page);
    } else if let Some(wv) = app.get_webview(&tab_id) {
        crate::native::scroll_pdf_webview_to_page_native(&wv, target_page, total);
        let js = format!(
            "try {{ const u = new URL(location.href); u.hash = 'page={p}'; location.replace(u.toString()); }} catch(_) {{ location.hash = 'page={p}'; }}",
            p = target_page
        );
        let _ = wv.eval(&js);
    }
    let _ = app.emit_to(
        win_wv_label(&win_id, "pdf-viewer-bar"),
        "pdf-viewer-page",
        json!({ "page": target_page }),
    );
    let _ = app.emit_to(
        win_wv_label(&win_id, "pdf-viewer-sidebar"),
        "pdf-viewer-page",
        json!({ "page": target_page }),
    );
    Ok(json!({ "ok": true, "page": target_page }))
}

#[tauri::command]
pub(crate) async fn chrome_pdf_rotate(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    page: Option<usize>,
    delta_deg: Option<i32>,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let (tab_id, orig_url, in_path, rev) =
        resolve_active_pdf_working_path(&app, state.inner(), &win_id).await?;
    let next_rev = rev + 1;
    let out_path = next_pdf_working_output_path(state.inner(), &tab_id, next_rev);
    let in_c = in_path.clone();
    let out_c = out_path.clone();
    let deg = delta_deg.unwrap_or(90);
    tokio::task::spawn_blocking(move || {
        crate::native::rotate_pdf_pages_native(&in_c, &out_c, page, deg)
    })
    .await
    .map_err(|e| format!("PDF rotate task failed: {e}"))??;
    let (can_undo, can_redo) = commit_edited_pdf_working_copy(
        &app,
        state.inner(),
        &win_id,
        &tab_id,
        orig_url,
        &in_path,
        out_path,
        next_rev,
    );
    Ok(json!({ "ok": true, "canUndo": can_undo, "canRedo": can_redo }))
}

#[tauri::command]
pub(crate) async fn chrome_pdf_highlight_text(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    phrase: String,
    color: Option<String>,
    page: Option<usize>,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let (tab_id, orig_url, in_path, rev) =
        resolve_active_pdf_working_path(&app, state.inner(), &win_id).await?;
    let next_rev = rev;
    let out_path = next_pdf_working_output_path(state.inner(), &tab_id, next_rev);
    let in_c = in_path.clone();
    let out_c = out_path.clone();
    let color_str = color.unwrap_or_else(|| "yellow".to_string());
    let count = tokio::task::spawn_blocking(move || {
        crate::native::highlight_pdf_text_native(&in_c, &out_c, &phrase, &color_str, page)
    })
    .await
    .map_err(|e| format!("PDF highlight task failed: {e}"))??;
    let mut can_undo = false;
    let mut can_redo = false;
    if count > 0 {
        let res = commit_edited_pdf_working_copy(
            &app,
            state.inner(),
            &win_id,
            &tab_id,
            orig_url,
            &in_path,
            out_path,
            next_rev,
        );
        can_undo = res.0;
        can_redo = res.1;
    }
    Ok(json!({ "ok": true, "count": count, "canUndo": can_undo, "canRedo": can_redo }))
}

#[tauri::command]
pub(crate) async fn chrome_pdf_remove_highlight(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    phrase: Option<String>,
    page: Option<usize>,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let (tab_id, orig_url, in_path, rev) =
        resolve_active_pdf_working_path(&app, state.inner(), &win_id).await?;
    let next_rev = rev;
    let out_path = next_pdf_working_output_path(state.inner(), &tab_id, next_rev);
    let in_c = in_path.clone();
    let out_c = out_path.clone();
    let removed = tokio::task::spawn_blocking(move || {
        crate::native::remove_pdf_highlights_native(&in_c, &out_c, phrase.as_deref(), page)
    })
    .await
    .map_err(|e| format!("PDF remove highlight task failed: {e}"))??;
    let mut can_undo = false;
    let mut can_redo = false;
    if removed > 0 {
        let res = commit_edited_pdf_working_copy(
            &app,
            state.inner(),
            &win_id,
            &tab_id,
            orig_url,
            &in_path,
            out_path,
            next_rev,
        );
        can_undo = res.0;
        can_redo = res.1;
    }
    Ok(json!({ "ok": true, "removed": removed, "canUndo": can_undo, "canRedo": can_redo }))
}

#[tauri::command]
pub(crate) async fn chrome_pdf_add_note(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    page: usize,
    text: String,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let (tab_id, orig_url, in_path, rev) =
        resolve_active_pdf_working_path(&app, state.inner(), &win_id).await?;
    let next_rev = rev;
    let out_path = next_pdf_working_output_path(state.inner(), &tab_id, next_rev);
    let in_c = in_path.clone();
    let out_c = out_path.clone();
    tokio::task::spawn_blocking(move || {
        crate::native::add_pdf_note_native(&in_c, &out_c, page.max(1), &text)
    })
    .await
    .map_err(|e| format!("PDF note task failed: {e}"))??;
    let (can_undo, can_redo) = commit_edited_pdf_working_copy(
        &app,
        state.inner(),
        &win_id,
        &tab_id,
        orig_url,
        &in_path,
        out_path,
        next_rev,
    );
    Ok(json!({ "ok": true, "canUndo": can_undo, "canRedo": can_redo }))
}

#[tauri::command]
pub(crate) fn chrome_pdf_undo(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let active_id = {
        let guard = state.inner.read().unwrap();
        guard
            .window(&win_id)
            .and_then(|w| w.active_tab())
            .filter(|t| t.is_web())
            .map(|t| t.id.clone())
    };
    let Some(tab_id) = active_id else {
        return Ok(json!({ "ok": false, "canUndo": false, "canRedo": false }));
    };
    let result = {
        let mut map = pdf_working_map().lock().unwrap();
        map.get_mut(&tab_id).and_then(|hist| {
            if hist.cursor > 0 {
                hist.cursor -= 1;
                Some((hist.current_path(), hist.can_undo(), hist.can_redo()))
            } else {
                None
            }
        })
    };
    let Some((path, can_undo, can_redo)) = result else {
        return Ok(json!({ "ok": false, "canUndo": false, "canRedo": false }));
    };
    reload_native_pdf_view_preserving_state(&app, state.inner(), &win_id, &tab_id, path);
    emit_pdf_history_sync(&app, &win_id, can_undo, can_redo);
    Ok(json!({ "ok": true, "canUndo": can_undo, "canRedo": can_redo }))
}

#[tauri::command]
pub(crate) fn chrome_pdf_redo(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let active_id = {
        let guard = state.inner.read().unwrap();
        guard
            .window(&win_id)
            .and_then(|w| w.active_tab())
            .filter(|t| t.is_web())
            .map(|t| t.id.clone())
    };
    let Some(tab_id) = active_id else {
        return Ok(json!({ "ok": false, "canUndo": false, "canRedo": false }));
    };
    let result = {
        let mut map = pdf_working_map().lock().unwrap();
        map.get_mut(&tab_id).and_then(|hist| {
            if hist.cursor + 1 < hist.revisions.len() {
                hist.cursor += 1;
                Some((hist.current_path(), hist.can_undo(), hist.can_redo()))
            } else {
                None
            }
        })
    };
    let Some((path, can_undo, can_redo)) = result else {
        return Ok(json!({ "ok": false, "canUndo": false, "canRedo": false }));
    };
    reload_native_pdf_view_preserving_state(&app, state.inner(), &win_id, &tab_id, path);
    emit_pdf_history_sync(&app, &win_id, can_undo, can_redo);
    Ok(json!({ "ok": true, "canUndo": can_undo, "canRedo": can_redo }))
}

#[tauri::command]
pub(crate) async fn chrome_pdf_get_current_page(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    total_pages: usize,
) -> Result<Option<usize>, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let native_mounted = pdf_viewer_chrome_map()
        .lock()
        .unwrap()
        .get(&win_id)
        .map(|st| st.native_mounted)
        .unwrap_or(false);
    if native_mounted {
        if let Ok(Ok(Some((page, _, _, _)))) = tokio::time::timeout(
            std::time::Duration::from_millis(250),
            crate::native::native_pdf_get_state(&app, &win_id),
        )
        .await
        {
            return Ok(Some(page));
        }
    }
    let active_id = {
        let guard = state.inner.read().unwrap();
        guard
            .window(&win_id)
            .and_then(|w| w.active_tab())
            .filter(|t| t.is_web())
            .map(|t| t.id.clone())
    };
    let Some(tab_id) = active_id else {
        return Ok(None);
    };
    let Some(wv) = app.get_webview(&tab_id) else {
        return Ok(None);
    };
    let page = tokio::time::timeout(
        std::time::Duration::from_millis(250),
        crate::native::read_pdf_webview_current_page_native(&wv, total_pages.max(1)),
    )
    .await
    .ok()
    .and_then(|r| r.ok())
    .flatten();
    Ok(page)
}

pub(crate) async fn save_active_pdf_copy_inner(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
) -> Result<Value, String> {
    let (_, orig_url, working_path, _) =
        resolve_active_pdf_working_path(app, state, win_id).await?;
    let suggested = {
        let guessed = Url::parse(&orig_url)
            .map(|u| guess_filename_from_url(&u, Some(&working_path)))
            .unwrap_or_else(|_| "document.pdf".to_string());
        if guessed.to_ascii_lowercase().ends_with(".pdf") {
            guessed
        } else {
            format!("{guessed}.pdf")
        }
    };
    let initial_dir = Some(effective_download_dir(
        &state.inner.read().unwrap().browser_settings.downloads.download_dir,
    ));
    let rx = crate::native::pick_save_path_native(app, initial_dir, suggested);
    let Some(dest) = rx.await.ok().flatten() else {
        return Ok(json!({ "ok": true, "canceled": true }));
    };
    std::fs::copy(&working_path, &dest)
        .map_err(|e| format!("Failed to save PDF copy: {e}"))?;
    Ok(json!({
        "ok": true,
        "canceled": false,
        "path": dest.to_string_lossy().to_string()
    }))
}

#[tauri::command]
pub(crate) async fn chrome_pdf_save_copy(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    save_active_pdf_copy_inner(&app, state.inner(), &win_id).await
}

#[tauri::command]
pub(crate) fn chrome_pdf_set_zoom(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    mode: String,
    scale: Option<f64>,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    let zmode = crate::native::zoom_mode_from_str(&mode);
    crate::native::native_pdf_set_zoom(&app, &win_id, zmode, scale);
}

#[tauri::command]
pub(crate) async fn chrome_pdf_show_zoom_menu(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    current_mode: Option<String>,
    current_zoom: Option<f64>,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let (mode, zoom) = {
        let map = pdf_viewer_chrome_map().lock().unwrap();
        let st = map.get(&win_id);
        let m = current_mode.unwrap_or_else(|| {
            st.map(|s| s.zoom_mode.clone())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "fit-width".to_string())
        });
        let z = current_zoom.unwrap_or_else(|| st.map(|s| s.last_zoom).unwrap_or(1.0));
        (m, z)
    };
    let rx = crate::native::show_pdf_zoom_menu_native(&webview, mode, zoom);
    if let Ok(Some((picked_mode, picked_scale))) = rx.await {
        crate::native::native_pdf_set_zoom(&app, &win_id, picked_mode, picked_scale);
        return Ok(json!({
            "picked": true,
            "mode": crate::native::zoom_mode_to_str(picked_mode),
            "scale": picked_scale,
        }));
    }
    Ok(json!({ "picked": false }))
}

#[tauri::command]
pub(crate) fn chrome_pdf_set_editing(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    editing: bool,
) -> bool {
    let win_id = window_id_for_webview(&webview, state.inner());
    set_pdf_viewer_editing(&app, state.inner(), &win_id, editing)
}

#[tauri::command]
pub(crate) fn chrome_pdf_set_draw_mode(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    enabled: bool,
    color: Option<String>,
    width: Option<f64>,
) {
    let win_id = window_id_for_webview(&webview, state.inner());
    crate::native::native_pdf_set_draw_mode(
        &app,
        &win_id,
        enabled,
        color.unwrap_or_else(|| "red".to_string()),
        width.unwrap_or(2.5),
    );
}

#[tauri::command]
pub(crate) async fn chrome_pdf_highlight_selection(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    color: Option<String>,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let tab_id = {
        let guard = state.inner.read().unwrap();
        guard
            .window(&win_id)
            .and_then(|w| w.active_tab())
            .filter(|t| t.is_web())
            .map(|t| t.id.clone())
    };
    let Some(tid) = tab_id else {
        return Err("No active PDF tab.".to_string());
    };
    let col = color.unwrap_or_else(|| "yellow".to_string());
    let res = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        crate::native::native_pdf_highlight_selection(&app, &win_id, col),
    )
    .await
    .ok()
    .and_then(|r| r.ok())
    .flatten();
    let Some((count, staged_path)) = res else {
        return Ok(json!({ "ok": true, "count": 0, "canUndo": false, "canRedo": false }));
    };
    if count == 0 || staged_path.as_os_str().is_empty() {
        return Ok(json!({ "ok": true, "count": 0 }));
    }
    let (can_undo, can_redo) =
        commit_external_pdf_mutation(&app, state.inner(), &win_id, &tid, staged_path);
    Ok(json!({
        "ok": true,
        "count": count,
        "canUndo": can_undo,
        "canRedo": can_redo,
    }))
}

#[tauri::command]
pub(crate) async fn chrome_pdf_find(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    query: String,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let (total, active_idx, page) = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        crate::native::native_pdf_find(&app, &win_id, query),
    )
    .await
    .ok()
    .and_then(|r| r.ok())
    .unwrap_or((0, 0, None));
    Ok(json!({
        "total": total,
        "activeIndex": active_idx,
        "page": page,
    }))
}

#[tauri::command]
pub(crate) async fn chrome_pdf_find_step(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    delta: i32,
) -> Result<Value, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let (total, active_idx, page) = tokio::time::timeout(
        std::time::Duration::from_secs(3),
        crate::native::native_pdf_find_step(&app, &win_id, delta),
    )
    .await
    .ok()
    .and_then(|r| r.ok())
    .unwrap_or((0, 0, None));
    Ok(json!({
        "total": total,
        "activeIndex": active_idx,
        "page": page,
    }))
}

#[tauri::command]
pub(crate) async fn chrome_pdf_print(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<bool, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let ok = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        crate::native::native_pdf_print(&app, &win_id),
    )
    .await
    .ok()
    .and_then(|r| r.ok())
    .unwrap_or(false);
    Ok(ok)
}

#[tauri::command]
pub(crate) fn chrome_get_confirm_dialog_state(
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Option<crate::popovers::ConfirmDialogPayload> {
    let win_id = window_id_for_webview(&webview, state.inner());
    get_confirm_dialog_payload(&win_id)
}

#[tauri::command]
pub(crate) fn chrome_resolve_confirm_dialog(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    confirmed: bool,
) -> Result<(), String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    let app_c = app.clone();
    let state_c = state.inner().clone();
    app.run_on_main_thread(move || {
        resolve_confirm_dialog(&app_c, &state_c, &win_id, confirmed);
    })
    .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn chrome_set_extension_host_access(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
    host_access_mode: String,
    allowed_hosts: Vec<String>,
) -> Result<Value, String> {
    let updated = {
        let mut guard = state.inner.write().unwrap();
        let Some(ext) = guard
            .browser_settings
            .extensions
            .web_extensions
            .iter_mut()
            .find(|e| e.id == id)
        else {
            return Err("Extension not found.".to_string());
        };
        ext.host_access_mode = host_access_mode;
        ext.allowed_hosts = allowed_hosts;
        guard.browser_settings.sanitize();
        guard.browser_settings.clone()
    };
    save_browser_settings(&state.data_dir, &updated)?;
    let _ = crate::webext::unload_extension_context_native(&app, id);
    sync_web_extensions_async(app, state.inner().clone()).await;
    Ok(json!({ "ok": true }))
}

#[tauri::command]
pub(crate) async fn chrome_check_extension_updates(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    let exts = state
        .inner
        .read()
        .unwrap()
        .browser_settings
        .extensions
        .web_extensions
        .clone();
    let mut found = Vec::new();
    for ext in &exts {
        if let Some(cand) = crate::webext::check_extension_update(ext).await {
            found.push(cand);
        }
    }
    {
        let mut map = state.extension_updates.lock().unwrap();
        map.clear();
        for c in &found {
            map.insert(c.id.clone(), c.clone());
        }
    }
    emit_extensions_updated(&app, state.inner());
    Ok(json!({ "updates": found }))
}

#[tauri::command]
pub(crate) async fn chrome_update_web_extension(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<Value, String> {
    let cand = state
        .extension_updates
        .lock()
        .unwrap()
        .get(&id)
        .cloned()
        .ok_or_else(|| "No update available for this extension.".to_string())?;
    let existing = state
        .inner
        .read()
        .unwrap()
        .browser_settings
        .extensions
        .web_extensions
        .iter()
        .find(|e| e.id == id)
        .cloned()
        .ok_or_else(|| "Extension not found.".to_string())?;
    let old_path = existing.path.clone();
    let upgraded = crate::webext::upgrade_installed_extension_in_place(
        state.data_dir.clone(),
        existing,
        cand.download_url,
    )
    .await?;
    let updated_settings = {
        let mut guard = state.inner.write().unwrap();
        if let Some(slot) = guard
            .browser_settings
            .extensions
            .web_extensions
            .iter_mut()
            .find(|e| e.id == id)
        {
            *slot = upgraded.clone();
        }
        guard.browser_settings.sanitize();
        guard.browser_settings.clone()
    };
    save_browser_settings(&state.data_dir, &updated_settings)?;
    state.extension_updates.lock().unwrap().remove(&id);
    let _ = crate::webext::unload_extension_context_native(&app, id);
    sync_web_extensions_async(app, state.inner().clone()).await;
    if old_path != upgraded.path {
        crate::webext::remove_web_extension_package(&state.data_dir, &old_path);
    }
    Ok(json!({ "ok": true, "extension": upgraded }))
}

#[tauri::command]
pub(crate) async fn chrome_get_extension_commands(
    app: AppHandle,
    id: String,
) -> Vec<crate::webext::ExtensionCommandInfo> {
    tokio::task::spawn_blocking(move || crate::webext::list_extension_commands_native(&app, &id))
        .await
        .unwrap_or_default()
}

#[tauri::command]
pub(crate) async fn chrome_set_extension_command_shortcut(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
    command_id: String,
    shortcut: String,
) -> Result<Value, String> {
    let app_c = app.clone();
    let id_c = id.clone();
    let cmd_c = command_id.clone();
    let sc_c = shortcut.clone();
    tokio::task::spawn_blocking(move || {
        crate::webext::set_extension_command_shortcut_native(&app_c, &id_c, &cmd_c, &sc_c)
    })
    .await
    .map_err(|e| e.to_string())??;
    let updated = {
        let mut guard = state.inner.write().unwrap();
        let Some(ext) = guard
            .browser_settings
            .extensions
            .web_extensions
            .iter_mut()
            .find(|e| e.id == id)
        else {
            return Err("Extension not found.".to_string());
        };
        if shortcut.trim().is_empty() {
            ext.custom_shortcuts.remove(&command_id);
        } else {
            ext.custom_shortcuts.insert(command_id, shortcut.trim().to_string());
        }
        guard.browser_settings.sanitize();
        guard.browser_settings.clone()
    };
    save_browser_settings(&state.data_dir, &updated)?;
    Ok(json!({ "ok": true }))
}

#[tauri::command]
pub(crate) fn chrome_get_crash_recovery_state(state: State<'_, Arc<AppState>>) -> Value {
    let guard = state.pending_crash_recovery.lock().unwrap();
    if let Some(ref saved) = *guard {
        let web_count = saved
            .tabs
            .iter()
            .filter(|t| {
                let u = t.url.trim();
                u.starts_with("http://") || u.starts_with("https://")
            })
            .count();
        json!({
            "pending": true,
            "tabCount": saved.tabs.len(),
            "webTabCount": web_count,
        })
    } else {
        json!({ "pending": false, "tabCount": 0, "webTabCount": 0 })
    }
}

#[tauri::command]
pub(crate) fn chrome_resolve_crash_recovery(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    restore: bool,
) -> ChromeStateSnapshot {
    let win_id = window_id_for_webview(&webview, state.inner());
    let saved_opt = state.pending_crash_recovery.lock().unwrap().take();
    if !restore {
        state.persist_session_for_window(&win_id);
        return state.snapshot_for_window(&win_id);
    }
    let Some(saved) = saved_opt else {
        return state.snapshot_for_window(&win_id);
    };

    let (active_tab_id, active_url) = {
        let mut guard = state.inner.write().unwrap();
        let default_zoom = guard.browser_settings.default_zoom;
        let mut restored = Vec::with_capacity(saved.tabs.len());
        for st in saved.tabs {
            let id = guard.allocate_tab_id();
            let url = st.url.trim();
            let mut tab = if url.is_empty() {
                BrowserTab::new_home(id)
            } else if let Some(page) = InternalPage::from_url(url) {
                BrowserTab::for_internal(id, page)
            } else if Url::parse(url)
                .map(|u| matches!(u.scheme(), "http" | "https"))
                .unwrap_or(false)
            {
                let mut t = BrowserTab::for_url(id, url);
                if !st.title.trim().is_empty() {
                    t.title = st.title;
                }
                t.favicon = st.favicon;
                t.pinned = st.pinned;
                t.zoom = state.site_zoom.get_for_url(url).unwrap_or(default_zoom);
                t.loading = false;
                t.progress = 0.0;
                t
            } else {
                BrowserTab::new_home(id)
            };
            tab.loading = false;
            tab.progress = 0.0;
            restored.push(tab);
        }
        if restored.is_empty() {
            (None, None)
        } else {
            let idx = saved.active_index.min(restored.len() - 1);
            let act_id = restored[idx].id.clone();
            let act_url = restored[idx]
                .is_web()
                .then(|| restored[idx].url.clone());
            if let Some(win) = guard.window_mut(&win_id) {
                win.tabs = restored;
                win.active_tab_id = Some(act_id.clone());
                win.split_groups = saved
                    .split_groups
                    .into_iter()
                    .filter_map(|sg| {
                        let tab_ids: Vec<String> = sg
                            .tab_indices
                            .into_iter()
                            .filter_map(|i| win.tabs.get(i).map(|t| t.id.clone()))
                            .collect();
                        if tab_ids.len() < 2 {
                            return None;
                        }
                        let even = 1.0 / (tab_ids.len() as f64);
                        let ratios = if sg.ratios.len() == tab_ids.len() {
                            sg.ratios
                        } else {
                            vec![even; tab_ids.len()]
                        };
                        Some(crate::state::SplitGroup {
                            id: format!("split-{}", uuid::Uuid::new_v4().simple()),
                            tab_ids,
                            ratios,
                        })
                    })
                    .collect();
                win.normalize_split_groups();
            }
            (Some(act_id), act_url)
        }
    };

    if let (Some(tid), Some(url)) = (active_tab_id, active_url) {
        let _ = ensure_tab_webview(&app, state.inner(), &tid, &url, true);
    }
    apply_layout_for_window(&app, state.inner(), &win_id);
    state.persist_session_for_window(&win_id);
    let snap = state.snapshot_for_window(&win_id);
    crate::bridge::emit_chrome_state_snapshot(&app, state.inner(), &snap);
    snap
}

#[tauri::command]
pub(crate) fn chrome_get_filter_lists_status(state: State<'_, Arc<AppState>>) -> Value {
    let guard = state.inner.read().unwrap();
    let fl = &guard.browser_settings.filter_lists;
    json!({
        "adsAndTrackers": fl.ads_and_trackers,
        "cookieAnnoyances": fl.cookie_annoyances,
        "customRuleCount": fl.custom_rules.len(),
        "lastUpdatedUnix": fl.last_updated_unix,
    })
}

#[tauri::command]
pub(crate) async fn chrome_refresh_filter_lists(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    let ts = crate::content_filters::refresh_filter_lists_in_background(&state.data_dir).await?;
    let updated = {
        let mut guard = state.inner.write().unwrap();
        guard.browser_settings.filter_lists.last_updated_unix = ts;
        guard.browser_settings.clone()
    };
    save_browser_settings(&state.data_dir, &updated)?;
    apply_browser_settings_live(&app, state.inner());
    Ok(json!({
        "ok": true,
        "lastUpdatedUnix": ts,
    }))
}


#[cfg(test)]
mod history_export_tests {
    use super::*;

    #[test]
    fn format_history_csv_escapes_commas_quotes_and_newlines() {
        let entries = vec![crate::storage::HistoryEntry {
            id: "1".into(),
            url: "https://example.com/watch?a=1&b=2".into(),
            title: "Hello, \"World\"\nLine 2".into(),
            favicon: None,
            visited_at: "2026-12-29T10:00:00Z".into(),
            visit_count: 3,
        }];
        let csv = format_history_csv(&entries);
        assert!(csv.starts_with("title,url,visited_at,visit_count\n"));
        assert!(csv.contains("\"Hello, \"\"World\"\"\nLine 2\",https://example.com/watch?a=1&b=2,2026-12-29T10:00:00Z,3\n"));
    }
}
