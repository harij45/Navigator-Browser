use crate::*;

const BROWSER_SUBMENU_ID: &str = "menu_browser_submenu";

fn truncate_menu_tab_title(raw: &str, max_chars: usize) -> String {
    let clean = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = clean.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}…")
    } else {
        collected
    }
}

pub(crate) fn refresh_native_browser_tabs_menu(app: &AppHandle, state: &AppState) {
    static LAST_SIG: std::sync::OnceLock<std::sync::Mutex<String>> = std::sync::OnceLock::new();
    let (wid, active_id, tabs): (String, Option<String>, Vec<(String, String)>) = {
        let guard = state.inner.read().unwrap();
        let wid = guard.focused_window_id();
        if let Some(win) = guard.window(&wid) {
            let active_id = win.active_tab_id.clone().or_else(|| win.tabs.first().map(|t| t.id.clone()));
            let tabs = win
                .tabs
                .iter()
                .map(|t| {
                    let raw_title = if t.is_home() {
                        "New Tab".to_string()
                    } else {
                        let trimmed = t.title.trim();
                        if trimmed.is_empty() {
                            default_title_for_url(&t.url)
                        } else {
                            trimmed.to_string()
                        }
                    };
                    (t.id.clone(), truncate_menu_tab_title(&raw_title, 42))
                })
                .collect();
            (wid, active_id, tabs)
        } else {
            (String::new(), None, Vec::new())
        }
    };

    let sig = {
        let mut s = format!("{wid}|{}|", active_id.as_deref().unwrap_or(""));
        for (id, title) in &tabs {
            s.push_str(id);
            s.push(':');
            s.push_str(title);
            s.push('\n');
        }
        s
    };

    {
        let mut last = LAST_SIG
            .get_or_init(|| std::sync::Mutex::new(String::new()))
            .lock()
            .unwrap();
        if *last == sig {
            return;
        }
        *last = sig;
    }

    let app_c = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(menu) = app_c.menu() else {
            return;
        };
        let Some(MenuItemKind::Submenu(sub)) = menu.get(BROWSER_SUBMENU_ID) else {
            return;
        };
        if let Ok(items) = sub.items() {
            let keep_until = items
                .iter()
                .position(|it| it.id().as_ref() == "menu_next_tab");
            if let Some(last_fixed_idx) = keep_until {
                for idx in ((last_fixed_idx + 1)..items.len()).rev() {
                    let _ = sub.remove_at(idx);
                }
            } else {
                return;
            }
        }
        if let Ok(sep) = PredefinedMenuItem::separator(&app_c) {
            let _ = sub.append(&sep);
        }
        if tabs.is_empty() {
            if let Ok(empty_item) = MenuItem::with_id(
                &app_c,
                "menu_tab_empty",
                "No Open Tabs",
                false,
                None::<&str>,
            ) {
                let _ = sub.append(&empty_item);
            }
            return;
        }
        let total = tabs.len();
        for (idx, (tid, title)) in tabs.into_iter().enumerate() {
            let is_active = active_id.as_deref() == Some(tid.as_str());
            let accel = if idx < 8 {
                Some(format!("CmdOrCtrl+{}", idx + 1))
            } else if total >= 9 && idx == total - 1 {
                Some("CmdOrCtrl+9".to_string())
            } else {
                None
            };
            if let Ok(item) = CheckMenuItem::with_id(
                &app_c,
                format!("menu_tab_id:{tid}"),
                title,
                true,
                is_active,
                accel.as_deref(),
            ) {
                let _ = sub.append(&item);
            }
        }
    });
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


pub(crate) fn install_app_menu(app: &mut tauri::App, state: &Arc<AppState>) -> Result<(), Box<dyn std::error::Error>> {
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
                let command_palette_item = MenuItem::with_id(
                    handle,
                    "menu_command_palette",
                    "Command Palette…",
                    true,
                    Some("CmdOrCtrl+K"),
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

                let browser_submenu = Submenu::with_id_and_items(
                    handle,
                    BROWSER_SUBMENU_ID,
                    "Browser",
                    true,
                    &[
                        &focus_url_item,
                        &command_palette_item,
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
                refresh_native_browser_tabs_menu(handle, &state);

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
                        "menu_command_palette" | "menu_search_tabs" => {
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
                        other if other.starts_with("menu_tab_id:") => {
                            let tid = other.trim_start_matches("menu_tab_id:");
                            if !tid.is_empty() {
                                let _ = switch_to_tab(app_handle, &menu_state, tid);
                            }
                        }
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

    Ok(())
}
