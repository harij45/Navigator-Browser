use crate::*;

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
        ContextMenuAction::CopyCleanLink => {
            if let Some(url) = target.and_then(|t| t.link_url) {
                let clean = crate::url_clean::strip_tracking_params(&url).unwrap_or(url);
                crate::native::copy_text_to_clipboard_native(&clean);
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
        ContextMenuAction::CopyCleanPageUrl => {
            let url = fallback_page_url
                .filter(|s| !s.trim().is_empty())
                .or_else(|| target.and_then(|t| t.page_url));
            if let Some(u) = url {
                let clean = crate::url_clean::strip_tracking_params(&u).unwrap_or(u);
                crate::native::copy_text_to_clipboard_native(&clean);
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

