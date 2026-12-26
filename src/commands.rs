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
    create_new_home_tab_in_window(&app, state.inner(), &win_id)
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
) -> Result<ChromeStateSnapshot, String> {
    let win_id = window_id_for_webview(&webview, state.inner());
    reopen_closed_tab_in_window(&app, state.inner(), &win_id)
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
        "about" | "navigator://about" => InternalPage::About,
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
        auto_pip_tabs().lock().unwrap().remove(&tid);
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

pub(crate) fn schedule_tab_popover_hide_check(
    app: AppHandle,
    win_id: String,
    expected_gen: u64,
    delay_ms: u64,
) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
        let still_candidate = {
            let map = tab_popover_map().lock().unwrap();
            map.get(&win_id).is_some_and(|st| {
                st.hide_gen == expected_gen && !st.home_hovered && !st.popover_hovered && st.visible
            })
        };
        if !still_candidate {
            return;
        }
        let cursor_in_popover = if let Some(pop) = app.get_webview(&win_wv_label(&win_id, "tab-popover")) {
            crate::native::is_cursor_inside_webview_native(&pop, 4.0, 2.0, 2.0)
                .await
                .unwrap_or(false)
        } else {
            false
        };
        if cursor_in_popover {
            schedule_tab_popover_hide_check(app, win_id, expected_gen, 160);
            return;
        }
        let should_hide = {
            let map = tab_popover_map().lock().unwrap();
            map.get(&win_id).is_some_and(|st| {
                st.hide_gen == expected_gen && !st.home_hovered && !st.popover_hovered && st.visible
            })
        };
        if should_hide {
            let app_main = app.clone();
            let wid_main = win_id.clone();
            let _ = app.run_on_main_thread(move || {
                hide_tab_popover_now(&app_main, &wid_main);
            });
        }
    });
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
    let is_home = source != "popover";
    let maybe_gen = {
        let mut map = tab_popover_map().lock().unwrap();
        let st = map.entry(win_id.clone()).or_default();
        if source == "popover" {
            st.popover_hovered = hovered;
        } else {
            st.home_hovered = hovered;
        }
        st.hide_gen = st.hide_gen.wrapping_add(1);
        if !st.home_hovered && !st.popover_hovered && st.visible {
            Some(st.hide_gen)
        } else {
            None
        }
    };
    if let Some(expected_gen) = maybe_gen {
        let delay_ms = if is_home { 340 } else { 200 };
        schedule_tab_popover_hide_check(app, win_id, expected_gen, delay_ms);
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

#[tauri::command]
pub(crate) fn chrome_get_history(
    state: State<'_, Arc<AppState>>,
    query: Option<String>,
    limit: Option<usize>,
) -> Value {
    let entries = state.history.query(query.as_deref(), limit.unwrap_or(500));
    json!({ "entries": entries })
}

#[tauri::command]
pub(crate) fn chrome_delete_history_entry(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Value {
    let deleted = state.history.delete(&id);
    emit_to_all_windows_chrome(&app, state.inner(), "browser-history", "history-updated", ());
    json!({ "ok": true, "deleted": deleted })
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
pub(crate) fn chrome_get_bookmarks(state: State<'_, Arc<AppState>>, query: Option<String>) -> Value {
    let entries = state.bookmarks.list(query.as_deref());
    json!({ "entries": entries })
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
    let removed = state.bookmarks.remove(&id_or_url);
    emit_bookmarks_updated(&app, state.inner());
    emit_chrome_state_all_windows(&app, state.inner());
    json!({ "ok": true, "removed": removed })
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
    let (win_id, is_pinned, is_muted, is_web, can_close_others, can_close_right, multi_ids) = {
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
        (wid, tab.pinned, tab.muted, tab.is_web(), others, right, multi)
    };

    hide_tab_popover_now(&app, &win_id);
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
    );
    let picked = rx.await.ok().flatten();
    if let Some(action) = picked {
        if selected_count > 1 {
            match action {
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
) -> Value {
    let win_id = window_id_for_webview(&webview, state.inner());
    build_tab_search_payload(state.inner(), &win_id)
}

#[tauri::command]
pub(crate) fn chrome_tab_search_pick(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    kind: String,
    tab_id: Option<String>,
    window_id: Option<String>,
    closed_index: Option<usize>,
) -> Result<Value, String> {
    let cur_win_id = window_id_for_webview(&webview, state.inner());
    hide_tab_search_popover_now(&app, &cur_win_id);

    if kind == "closed" {
        let src_win = window_id.unwrap_or_else(|| cur_win_id.clone());
        let idx = closed_index.ok_or_else(|| "Missing closedIndex.".to_string())?;
        let _ = reopen_closed_tab_at_index_in_window(&app, state.inner(), &src_win, &cur_win_id, idx)?;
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
pub(crate) fn chrome_sleep_tab(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
) -> Result<ChromeStateSnapshot, String> {
    sleep_tab_by_id(&app, state.inner(), tab_id.trim())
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
pub(crate) fn chrome_sleep_idle_tabs_now(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<Value, String> {
    let candidates: Vec<String> = {
        let guard = state.inner.read().unwrap();
        let mut out = Vec::new();
        for win in guard.windows.values() {
            for tab in &win.tabs {
                if win.active_tab_id.as_deref() == Some(tab.id.as_str()) {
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
    });

    let host_for_kc = host.clone();
    let saved_credentials = tokio::task::spawn_blocking(move || {
        crate::native::keychain_list_credentials_for_host_native(&host_for_kc)
    })
    .await
    .unwrap_or_default();

    let (content_blocker_enabled, content_blocker_paused) = {
        let guard = state.inner.read().unwrap();
        let enabled = guard.browser_settings.content_blocker_enabled;
        let paused = guard
            .browser_settings
            .content_blocker_allowlist
            .iter()
            .any(|h| h.eq_ignore_ascii_case(&host));
        (enabled, paused)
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
        "savedCredentials": saved_credentials,
        "contentBlockerEnabled": content_blocker_enabled,
        "contentBlockerPaused": content_blocker_paused,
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
    if dec == "allow" || dec == "deny" {
        state.set_site_permission(&win_id, &origin, &permission, &dec);
    } else {
        state.site_permissions.remove(&origin, &permission);
    }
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
    tokio::task::spawn_blocking(move || {
        crate::native::keychain_get_credential_password_native(&host, &username)
            .ok_or_else(|| "Password not found in Keychain.".to_string())
    })
    .await
    .map_err(|e| e.to_string())?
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
    let tid = state
        .inner
        .read()
        .unwrap()
        .window(&win_id)
        .and_then(|w| w.active_tab())
        .map(|t| t.id.clone());
    if let Some(tid) = tid {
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
    let tid = state
        .inner
        .read()
        .unwrap()
        .window(&win_id)
        .and_then(|w| w.active_tab())
        .filter(|t| t.is_web())
        .map(|t| t.id.clone())
        .ok_or_else(|| "No web page active.".to_string())?;
    save_active_page_as(&app, state.inner(), &tid).await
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
    for target in [
        "browser-bar",
        "menu-popover",
        "browser-settings",
        "browser-about",
    ] {
        emit_to_all_windows_chrome(
            &app,
            state.inner(),
            target,
            "updater-state-changed",
            snap.clone(),
        );
    }
    Ok(snap)
}

