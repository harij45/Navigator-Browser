use crate::*;

#[allow(clippy::too_many_arguments)]
fn ensure_popover_webview(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    base_label: &str,
    html_path: &str,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    radius: f64,
    border_alpha: f64,
    extra_init_js: Option<&str>,
    disable_drag_drop: bool,
) -> Option<tauri::Webview> {
    let label = win_wv_label(win_id, base_label);
    if let Some(existing) = app.get_webview(&label) {
        return Some(existing);
    }
    let window = app.get_window(win_id)?;
    let is_private = state.is_window_private(win_id);
    let is_light = resolve_effective_is_light(&state.inner.read().unwrap().browser_settings.theme);
    let (_, _, popover_bg) = theme_colors(is_private, is_light);
    let mut init = build_chrome_init_script(win_id, is_private, is_light);
    if let Some(extra) = extra_init_js {
        init.push('\n');
        init.push_str(extra);
    }
    let mut builder = WebviewBuilder::new(&label, WebviewUrl::App(html_path.into()))
        .accept_first_mouse(true)
        .background_color(popover_bg)
        .initialization_script(&init);
    if disable_drag_drop {
        builder = builder.disable_drag_drop_handler();
    }
    let created = window
        .add_child(builder, LogicalPosition::new(x, y), LogicalSize::new(w, h))
        .ok()?;
    if disable_drag_drop {
        crate::native::install_webview_drag_drop_hook(&created);
    }
    crate::native::style_webview_card(&created, radius, border_alpha);
    Some(created)
}

#[derive(Default)]
pub(crate) struct MenuPopoverState {
    pub(crate) visible: bool,
    pub(crate) last_hidden_at: Option<std::time::Instant>,
}

pub(crate) fn menu_popover_map() -> &'static std::sync::Mutex<HashMap<String, MenuPopoverState>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<HashMap<String, MenuPopoverState>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

pub(crate) fn hide_menu_popover_now(app: &AppHandle, win_id: &str) {
    let was_visible = {
        let mut map = menu_popover_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        let prev = st.visible;
        st.visible = false;
        if prev {
            st.last_hidden_at = Some(std::time::Instant::now());
        }
        prev
    };
    if was_visible {
        if let Some(pop) = app.get_webview(&win_wv_label(win_id, "menu-popover")) {
            hide_webview_cached(&pop);
        }
        let _ = app.emit_to(
            win_wv_label(win_id, "browser-bar"),
            "menu-popover-visibility",
            false,
        );
    }
}

pub(crate) fn menu_popover_desired_height(ext_count: usize, win_h: f64) -> f64 {
    let extra = if ext_count == 0 {
        0.0
    } else {
        // Divider + section header + rows
        30.0 + (ext_count as f64) * 28.0
    };
    (526.0 + extra).min((win_h - TOP_BAR_H - 16.0).max(160.0))
}

pub(crate) fn resize_menu_popover_if_visible(app: &AppHandle, win_id: &str, ext_count: usize) {
    if !is_menu_popover_visible_for(win_id) {
        return;
    }
    let Some(window) = app.get_window(win_id) else {
        return;
    };
    let Ok(phys) = window.inner_size() else {
        return;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let logical: LogicalSize<f64> = phys.to_logical(scale);
    let win_w = logical.width.max(480.0);
    let win_h = logical.height.max(360.0);
    let pop_w = 236.0_f64.min(win_w - 16.0);
    let pop_h = menu_popover_desired_height(ext_count, win_h);
    let x = (win_w - pop_w - 8.0).max(8.0);
    let y = TOP_BAR_H - 2.0;
    if let Some(pop) = app.get_webview(&win_wv_label(win_id, "menu-popover")) {
        set_webview_frame(&pop, x, y, pop_w, pop_h);
    }
}

pub(crate) fn resize_menu_popover_to_height(app: &AppHandle, win_id: &str, content_height: f64) {
    if !is_menu_popover_visible_for(win_id) {
        return;
    }
    let Some(window) = app.get_window(win_id) else {
        return;
    };
    let Ok(phys) = window.inner_size() else {
        return;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let logical: LogicalSize<f64> = phys.to_logical(scale);
    let win_w = logical.width.max(480.0);
    let win_h = logical.height.max(360.0);
    let pop_w = 236.0_f64.min(win_w - 16.0);
    let pop_h = content_height.clamp(120.0, (win_h - TOP_BAR_H - 16.0).max(160.0));
    let x = (win_w - pop_w - 8.0).max(8.0);
    let y = TOP_BAR_H - 2.0;
    if let Some(pop) = app.get_webview(&win_wv_label(win_id, "menu-popover")) {
        set_webview_frame(&pop, x, y, pop_w, pop_h);
    }
}

pub(crate) fn show_menu_popover(app: &AppHandle, state: &AppState, win_id: &str) {
    hide_tab_popover_now(app, win_id);
    hide_tab_hover_card_now(app, win_id);
    hide_omnibox_popover_now(app, win_id);
    hide_download_toast_now(app, win_id);
    hide_tab_search_popover_now(app, win_id);
    hide_bookmark_popover_now(app, win_id);
    hide_site_info_popover_now(app, win_id);
    let Some(window) = app.get_window(win_id) else {
        return;
    };
    let Ok(phys) = window.inner_size() else {
        return;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let logical: LogicalSize<f64> = phys.to_logical(scale);
    let win_w = logical.width.max(480.0);
    let win_h = logical.height.max(360.0);

    let cached_exts = crate::webext::cached_menu_extensions();
    let pop_w = 236.0_f64.min(win_w - 16.0);
    let pop_h = menu_popover_desired_height(cached_exts.len(), win_h);
    let x = (win_w - pop_w - 8.0).max(8.0);
    let y = TOP_BAR_H - 2.0;

    let should_animate = {
        let mut map = menu_popover_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        let was_visible = st.visible;
        st.visible = true;
        !was_visible
    };

    let pop_label = win_wv_label(win_id, "menu-popover");
    if let Some(pop) = ensure_popover_webview(
        app,
        state,
        win_id,
        "menu-popover",
        "menu-popover.html",
        x,
        y,
        pop_w,
        pop_h,
        8.0,
        0.16,
        None,
        false,
    ) {
        set_webview_frame(&pop, x, y, pop_w, pop_h);
        crate::native::bring_webview_to_front(&pop);
        if should_animate {
            crate::native::animate_webview_layer(&pop, 0.0, 0.0, 0.12);
        }
        let _ = pop.set_focus();
    }
    let _ = app.emit_to(
        win_wv_label(win_id, "browser-bar"),
        "menu-popover-visibility",
        true,
    );
    let _ = app.emit_to(&pop_label, "chrome-state", state.snapshot_for_window(win_id));
    let _ = app.emit_to(
        &pop_label,
        "menu-extensions",
        json!({ "extensions": cached_exts }),
    );
}

pub(crate) fn toggle_menu_popover(app: &AppHandle, state: &AppState, win_id: &str) {
    let recently_hidden = {
        let mut map = menu_popover_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        if st.visible {
            false
        } else if let Some(ts) = st.last_hidden_at {
            if ts.elapsed() < std::time::Duration::from_millis(220) {
                st.last_hidden_at = None;
                true
            } else {
                false
            }
        } else {
            false
        }
    };
    if recently_hidden {
        return;
    }
    if is_menu_popover_visible_for(win_id) {
        hide_menu_popover_now(app, win_id);
    } else {
        show_menu_popover(app, state, win_id);
    }
}

#[derive(Default)]
pub(crate) struct FindBarState {
    pub(crate) visible: bool,
    pub(crate) tab_id: Option<String>,
    pub(crate) query: String,
}

pub(crate) fn find_bar_map() -> &'static std::sync::Mutex<HashMap<String, FindBarState>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<HashMap<String, FindBarState>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

pub(crate) fn position_find_bar(app: &AppHandle, win_id: &str, animate: bool) {
    let Some(window) = app.get_window(win_id) else {
        return;
    };
    let Ok(phys) = window.inner_size() else {
        return;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let logical: LogicalSize<f64> = phys.to_logical(scale);
    let win_w = logical.width.max(480.0);

    let bar_w = 332.0_f64.min((win_w - 24.0).max(240.0));
    let bar_h = 42.0;
    let x = (win_w - FRAME_INSET - bar_w - 10.0).max(12.0);
    let top_h = app
        .try_state::<Arc<AppState>>()
        .map(|s| top_chrome_height(s.inner()))
        .unwrap_or(TOP_BAR_H);
    let active_is_pdf = app
        .try_state::<Arc<AppState>>()
        .map(|s| {
            let guard = s.inner.read().unwrap();
            guard
                .window(win_id)
                .and_then(|w| w.active_tab())
                .filter(|t| t.is_web())
                .is_some_and(|t| is_tab_pdf_viewer_target(&t.id, &t.url))
        })
        .unwrap_or(false);
    let y = top_h + if active_is_pdf { PDF_VIEWER_BAR_H + 8.0 } else { 8.0 };

    let wv_opt = if let Some(state_arc) = app.try_state::<Arc<AppState>>() {
        ensure_popover_webview(
            app,
            state_arc.inner(),
            win_id,
            "find-bar",
            "find-bar.html",
            x,
            y,
            bar_w,
            bar_h,
            8.0,
            0.16,
            None,
            true,
        )
    } else {
        app.get_webview(&win_wv_label(win_id, "find-bar"))
    };
    if let Some(wv) = wv_opt {
        set_webview_frame(&wv, x, y, bar_w, bar_h);
        crate::native::bring_webview_to_front(&wv);
        if animate {
            crate::native::animate_webview_layer(&wv, 0.0, 0.0, 0.12);
        }
        let _ = wv.set_focus();
    }
}

pub(crate) fn reposition_find_bar_if_visible(app: &AppHandle, win_id: &str) {
    if find_bar_map()
        .lock()
        .unwrap()
        .get(win_id)
        .is_some_and(|s| s.visible)
    {
        position_find_bar(app, win_id, false);
    }
}

pub(crate) fn hide_find_bar_now(app: &AppHandle, state: &Arc<AppState>, win_id: &str) {
    let prev_tab = {
        let mut map = find_bar_map().lock().unwrap();
        let Some(st) = map.get_mut(win_id) else {
            return;
        };
        if !st.visible && st.tab_id.is_none() {
            return;
        }
        st.visible = false;
        st.query.clear();
        st.tab_id.take()
    };
    if let Some(wv) = app.get_webview(&win_wv_label(win_id, "find-bar")) {
        hide_webview_cached(&wv);
    }
    if let Some(tid) = prev_tab {
        commands::clear_pdf_find_state_for_window(win_id);
        let is_pdf = {
            let guard = state.inner.read().unwrap();
            guard
                .tab_by_id(&tid)
                .filter(|t| t.is_web())
                .is_some_and(|t| is_tab_pdf_viewer_target(&t.id, &t.url))
        };
        if is_pdf {
            if let Some(wv) = app.get_webview(&tid) {
                let _ = crate::native::find_in_pdf_webview_native(&wv, String::new(), false);
            }
        } else {
            let app_c = app.clone();
            let state_c = state.clone();
            tauri::async_runtime::spawn(async move {
                let _ = eval_tab_dispatch(
                    &app_c,
                    &state_c,
                    &tid,
                    json!({ "type": "FIND_CLEAR" }),
                    false,
                )
                .await;
            });
        }
    }
}

pub(crate) struct OmniboxPopoverState {
    pub(crate) visible: bool,
    pub(crate) anchor_x: f64,
    pub(crate) anchor_w: f64,
    pub(crate) row_count: usize,
    pub(crate) has_header: bool,
    pub(crate) popover_hovered: bool,
    pub(crate) hide_gen: u64,
}

impl Default for OmniboxPopoverState {
    fn default() -> Self {
        Self {
            visible: false,
            anchor_x: 120.0,
            anchor_w: 480.0,
            row_count: 0,
            has_header: false,
            popover_hovered: false,
            hide_gen: 0,
        }
    }
}

pub(crate) fn omnibox_popover_map() -> &'static std::sync::Mutex<HashMap<String, OmniboxPopoverState>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<HashMap<String, OmniboxPopoverState>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

pub(crate) fn omnibox_popover_height(row_count: usize, has_header: bool) -> f64 {
    let rows = row_count.clamp(1, crate::suggestions::MAX_SUGGESTIONS) as f64;
    let header_h = if has_header { 26.0 } else { 0.0 };
    (12.0 + header_h + rows * 36.0 + (rows - 1.0) * 1.0).clamp(48.0, 360.0)
}

pub(crate) fn hide_omnibox_popover_now(app: &AppHandle, win_id: &str) {
    let was_visible = {
        let mut map = omnibox_popover_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        let prev = st.visible;
        st.visible = false;
        st.popover_hovered = false;
        st.hide_gen = st.hide_gen.wrapping_add(1);
        prev
    };
    if was_visible {
        if let Some(pop) = app.get_webview(&win_wv_label(win_id, "omnibox-popover")) {
            hide_webview_cached(&pop);
        }
        let _ = app.emit_to(
            win_wv_label(win_id, "browser-bar"),
            "omnibox-visibility",
            false,
        );
    }
}

pub(crate) fn position_and_show_omnibox_popover(
    app: &AppHandle,
    win_id: &str,
    anchor_x: f64,
    anchor_w: f64,
    row_count: usize,
    has_header: bool,
    payload: Option<Value>,
) {
    if row_count == 0 {
        hide_omnibox_popover_now(app, win_id);
        return;
    }
    let Some(window) = app.get_window(win_id) else {
        return;
    };
    let Ok(phys) = window.inner_size() else {
        return;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let logical: LogicalSize<f64> = phys.to_logical(scale);
    let win_w = logical.width.max(480.0);
    let win_h = logical.height.max(360.0);

    let pop_w = anchor_w.max(380.0).min((win_w - 16.0).max(260.0));
    let pop_h = omnibox_popover_height(row_count, has_header)
        .min((win_h - TOP_BAR_H - 16.0).max(52.0));
    let x = anchor_x.clamp(8.0, (win_w - pop_w - 8.0).max(8.0));
    let y = TOP_BAR_H - 2.0;

    let should_animate = {
        let mut map = omnibox_popover_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        let was_visible = st.visible;
        st.visible = true;
        st.anchor_x = anchor_x;
        st.anchor_w = anchor_w;
        st.row_count = row_count;
        st.has_header = has_header;
        st.hide_gen = st.hide_gen.wrapping_add(1);
        !was_visible
    };

    hide_menu_popover_now(app, win_id);
    hide_tab_popover_now(app, win_id);
    hide_tab_search_popover_now(app, win_id);
    hide_site_info_popover_now(app, win_id);
    let pop_label = win_wv_label(win_id, "omnibox-popover");
    let existed = app.get_webview(&pop_label).is_some();
    let initial_js = if !existed {
        payload.as_ref().and_then(|p| {
            serde_json::to_string(p).ok().map(|s| {
                // Escape `</` so serialized JSON can never interfere with script parsing.
                let safe = s.replace("</", "<\\/");
                format!("window.__WB_INITIAL_OMNIBOX__ = {safe};")
            })
        })
    } else {
        None
    };
    let pop_opt = if let Some(state_arc) = app.try_state::<Arc<AppState>>() {
        ensure_popover_webview(
            app,
            state_arc.inner(),
            win_id,
            "omnibox-popover",
            "omnibox-popover.html",
            x,
            y,
            pop_w,
            pop_h,
            10.0,
            0.0,
            initial_js.as_deref(),
            false,
        )
    } else {
        app.get_webview(&pop_label)
    };
    if let Some(p) = payload {
        let _ = app.emit_to(&pop_label, "omnibox-update", p);
    }
    if let Some(pop) = pop_opt {
        // Deliberately do NOT call pop.set_focus() so #urlInput retains keyboard focus
        set_webview_frame(&pop, x, y, pop_w, pop_h);
        crate::native::bring_webview_to_front(&pop);
        if should_animate {
            crate::native::animate_webview_layer(&pop, 0.0, 0.0, 0.09);
        }
    }
    let _ = app.emit_to(
        win_wv_label(win_id, "browser-bar"),
        "omnibox-visibility",
        true,
    );
}

pub(crate) fn open_find_bar(app: &AppHandle, state: &Arc<AppState>, win_id: &str) {
    hide_menu_popover_now(app, win_id);
    hide_tab_popover_now(app, win_id);
    hide_tab_hover_card_now(app, win_id);
    hide_omnibox_popover_now(app, win_id);
    hide_tab_search_popover_now(app, win_id);
    hide_site_info_popover_now(app, win_id);
    let active_tab = state
        .inner
        .read()
        .unwrap()
        .window(win_id)
        .and_then(|w| w.active_tab().cloned());
    let Some(tab) = active_tab else {
        return;
    };
    if let Some(page) = tab.internal_page() {
        let label = win_wv_label(win_id, page.webview_label());
        if let Some(wv) = app.get_webview(&label) {
            let _ = wv.set_focus();
        }
        let _ = app.emit_to(&label, "focus-internal-search", ());
        return;
    }
    if !tab.is_web() {
        return;
    }
    if is_tab_pdf_viewer_target(&tab.id, &tab.url) {
        let bar_lbl = win_wv_label(win_id, "pdf-viewer-bar");
        if let Some(bar_wv) = app.get_webview(&bar_lbl) {
            let _ = bar_wv.set_focus();
        }
        let _ = app.emit_to(&bar_lbl, "pdf-viewer-open-search", ());
        return;
    }
    let was_visible = {
        let mut map = find_bar_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        let prev = st.visible;
        st.visible = true;
        st.tab_id = Some(tab.id.clone());
        prev
    };
    position_find_bar(app, win_id, !was_visible);
    let _ = app.emit_to(win_wv_label(win_id, "find-bar"), "find-bar-open", ());
}

pub(crate) fn last_visible_tab_map() -> &'static std::sync::Mutex<HashMap<String, Vec<String>>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<HashMap<String, Vec<String>>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

// ── Unified Hover-Popover Watchdog (Tab Hover Card + Home Tab Popover) ──────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HoverPopoverKind {
    TabHoverCard,
    TabPopover,
}

pub(crate) fn is_point_in_hover_region(
    mx: f64,
    my: f64,
    trigger: (f64, f64, f64, f64),
    popover: (f64, f64, f64, f64),
) -> bool {
    let (tx, ty, tw, th) = trigger;
    let (px, py, pw, ph) = popover;
    let in_trigger = mx >= tx - 4.0 && mx <= tx + tw + 4.0 && my >= ty && my <= ty + th + 4.0;
    let in_popover =
        mx >= px - 6.0 && mx <= px + pw + 6.0 && my >= py - 4.0 && my <= py + ph + 6.0;
    let bridge_left = tx.min(px) - 4.0;
    let bridge_right = (tx + tw).max(px + pw) + 4.0;
    let bridge_top = (ty + th - 10.0).max(0.0);
    let bridge_bottom = py + 6.0;
    let in_bridge = mx >= bridge_left
        && mx <= bridge_right
        && my >= bridge_top
        && my <= bridge_bottom;
    in_trigger || in_popover || in_bridge
}

pub(crate) fn ensure_hover_popover_watchdog(
    app: AppHandle,
    win_id: String,
    kind: HoverPopoverKind,
) {
    let expected_gen = match kind {
        HoverPopoverKind::TabHoverCard => {
            let mut map = tab_hover_card_map().lock().unwrap();
            let st = map.entry(win_id.clone()).or_default();
            if !st.visible {
                return;
            }
            st.watchdog_gen = st.watchdog_gen.wrapping_add(1);
            st.watchdog_gen
        }
        HoverPopoverKind::TabPopover => {
            let mut map = tab_popover_map().lock().unwrap();
            let st = map.entry(win_id.clone()).or_default();
            if !st.visible {
                return;
            }
            st.watchdog_gen = st.watchdog_gen.wrapping_add(1);
            st.watchdog_gen
        }
    };

    tauri::async_runtime::spawn(async move {
        let mut outside_since: Option<std::time::Instant> = None;
        loop {
            tokio::time::sleep(std::time::Duration::from_millis(65)).await;
            let state_opt = match kind {
                HoverPopoverKind::TabHoverCard => {
                    let map = tab_hover_card_map().lock().unwrap();
                    map.get(&win_id)
                        .filter(|st| st.visible && st.watchdog_gen == expected_gen)
                        .map(|st| (st.trigger_rect, st.popover_rect))
                }
                HoverPopoverKind::TabPopover => {
                    let map = tab_popover_map().lock().unwrap();
                    map.get(&win_id)
                        .filter(|st| st.visible && st.watchdog_gen == expected_gen)
                        .map(|st| (st.trigger_rect, st.popover_rect))
                }
            };
            let Some((trigger_rect, popover_rect)) = state_opt else {
                break;
            };
            let Some(window) = app.get_window(&win_id) else {
                break;
            };
            let pos = crate::native::window_mouse_logical_pos_native(&window)
                .await
                .ok()
                .flatten();
            let inside = pos.is_some_and(|(mx, my)| {
                is_point_in_hover_region(mx, my, trigger_rect, popover_rect)
            });
            if inside {
                outside_since = None;
                continue;
            }
            let start = *outside_since.get_or_insert_with(std::time::Instant::now);
            if start.elapsed() < std::time::Duration::from_millis(180) {
                continue;
            }
            let still_active = match kind {
                HoverPopoverKind::TabHoverCard => tab_hover_card_map()
                    .lock()
                    .unwrap()
                    .get(&win_id)
                    .is_some_and(|st| st.visible && st.watchdog_gen == expected_gen),
                HoverPopoverKind::TabPopover => tab_popover_map()
                    .lock()
                    .unwrap()
                    .get(&win_id)
                    .is_some_and(|st| st.visible && st.watchdog_gen == expected_gen),
            };
            if still_active {
                let app_main = app.clone();
                let wid_main = win_id.clone();
                let _ = app.run_on_main_thread(move || match kind {
                    HoverPopoverKind::TabHoverCard => {
                        hide_tab_hover_card_now(&app_main, &wid_main);
                    }
                    HoverPopoverKind::TabPopover => {
                        hide_tab_popover_now(&app_main, &wid_main);
                    }
                });
            }
            break;
        }
    });
}

// ── Dia-Style Tab Hover Preview Card ─────────────────────────────────────────

#[derive(Default)]
pub(crate) struct TabHoverCardState {
    pub(crate) visible: bool,
    pub(crate) tab_id: Option<String>,
    pub(crate) anchor_x: f64,
    pub(crate) anchor_w: f64,
    pub(crate) trigger_rect: (f64, f64, f64, f64),
    pub(crate) popover_rect: (f64, f64, f64, f64),
    pub(crate) pill_hovered: bool,
    pub(crate) card_hovered: bool,
    pub(crate) hide_gen: u64,
    pub(crate) watchdog_gen: u64,
}

pub(crate) fn tab_hover_card_map() -> &'static std::sync::Mutex<HashMap<String, TabHoverCardState>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<HashMap<String, TabHoverCardState>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

pub(crate) fn is_any_modal_popover_visible(win_id: &str) -> bool {
    let menu = menu_popover_map()
        .lock()
        .unwrap()
        .get(win_id)
        .is_some_and(|s| s.visible);
    let omni = omnibox_popover_map()
        .lock()
        .unwrap()
        .get(win_id)
        .is_some_and(|s| s.visible);
    let tab_pop = tab_popover_map()
        .lock()
        .unwrap()
        .get(win_id)
        .is_some_and(|s| s.visible);
    let site_info = site_info_popover_map()
        .lock()
        .unwrap()
        .get(win_id)
        .is_some_and(|s| s.visible);
    let tab_search = tab_search_map()
        .lock()
        .unwrap()
        .get(win_id)
        .is_some_and(|s| s.visible);
    menu || omni || tab_pop || site_info || tab_search
}

pub(crate) fn hide_tab_hover_card_now(app: &AppHandle, win_id: &str) {
    let was_visible = {
        let mut map = tab_hover_card_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        let prev = st.visible;
        st.visible = false;
        st.tab_id = None;
        st.pill_hovered = false;
        st.card_hovered = false;
        st.hide_gen = st.hide_gen.wrapping_add(1);
        st.watchdog_gen = st.watchdog_gen.wrapping_add(1);
        prev
    };
    if was_visible {
        if let Some(pop) = app.get_webview(&win_wv_label(win_id, "tab-hover-card")) {
            hide_webview_cached(&pop);
        }
        let _ = app.emit_to(
            win_wv_label(win_id, "browser-bar"),
            "tab-hover-card-visibility",
            false,
        );
    }
}

pub(crate) fn build_tab_hover_card_payload(
    state: &AppState,
    win_id: &str,
    tab_id: &str,
) -> Option<Value> {
    let guard = state.inner.read().unwrap();
    let win = guard.window(win_id)?;
    let tab = win.tab_by_id(tab_id)?;
    let is_bookmarked = tab.is_web() && state.bookmarks.is_bookmarked(&tab.url);
    let active_tab = win.active_tab();
    let active_pinned = active_tab.is_some_and(|t| t.pinned);
    let active_split = win.active_split_group();
    let active_split_count = active_split.map(|g| g.tab_ids.len()).unwrap_or(1);
    let in_active_split = active_split
        .is_some_and(|g| g.tab_ids.iter().any(|id| id == tab_id));
    let is_active = active_tab.is_some_and(|t| t.id == tab_id);
    let can_add_to_split = !is_active
        && !tab.pinned
        && !active_pinned
        && !in_active_split
        && active_split_count < crate::state::MAX_SPLIT_PANES;
    let can_close = !tab.pinned && (win.tabs.len() > 1 || !tab.is_home());
    let can_bookmark = tab.is_web()
        && (tab.url.starts_with("http://") || tab.url.starts_with("https://"));

    Some(json!({
        "tab": {
            "id": tab.id,
            "title": tab.title,
            "url": tab.url,
            "favicon": tab.favicon,
            "loading": tab.loading,
            "pinned": tab.pinned,
            "audible": tab.audible,
            "muted": tab.muted,
            "sleeping": win.is_tab_effectively_sleeping(tab),
        },
        "isPrivate": win.is_private,
        "isBookmarked": is_bookmarked,
        "canBookmark": can_bookmark,
        "inActiveSplit": in_active_split,
        "activeSplitCount": active_split_count,
        "maxSplitPanes": crate::state::MAX_SPLIT_PANES,
        "canAddToSplit": can_add_to_split,
        "canClose": can_close,
    }))
}

pub(crate) fn show_tab_hover_card(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    tab_id: &str,
    anchor_x: f64,
    anchor_w: f64,
) {
    if is_any_modal_popover_visible(win_id) {
        return;
    }
    let Some(payload) = build_tab_hover_card_payload(state, win_id, tab_id) else {
        hide_tab_hover_card_now(app, win_id);
        return;
    };
    let Some(window) = app.get_window(win_id) else {
        return;
    };
    let Ok(phys) = window.inner_size() else {
        return;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let logical: LogicalSize<f64> = phys.to_logical(scale);
    let win_w = logical.width.max(480.0);

    let pop_w = 276.0_f64.min((win_w - 16.0).max(220.0));
    let pop_h = 98.0;
    let x = anchor_x.clamp(8.0, (win_w - pop_w - 8.0).max(8.0));
    let y = TOP_BAR_H - 2.0;
    let trigger_rect = (anchor_x, 0.0, anchor_w.max(24.0), TOP_BAR_H);
    let popover_rect = (x, y, pop_w, pop_h);

    let (was_visible, prev_x) = {
        let mut map = tab_hover_card_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        let was_visible = st.visible;
        let prev_x = st.anchor_x.clamp(8.0, (win_w - pop_w - 8.0).max(8.0));
        st.visible = true;
        st.tab_id = Some(tab_id.to_string());
        st.anchor_x = x;
        st.anchor_w = anchor_w;
        st.trigger_rect = trigger_rect;
        st.popover_rect = popover_rect;
        st.pill_hovered = true;
        st.hide_gen = st.hide_gen.wrapping_add(1);
        (was_visible, prev_x)
    };

    let label = win_wv_label(win_id, "tab-hover-card");
    if let Some(pop) = ensure_popover_webview(
        app,
        state,
        win_id,
        "tab-hover-card",
        "tab-hover-card.html",
        x,
        y,
        pop_w,
        pop_h,
        10.0,
        0.16,
        None,
        true,
    ) {
        set_webview_frame(&pop, x, y, pop_w, pop_h);
        crate::native::bring_webview_to_front(&pop);
        if !was_visible {
            crate::native::animate_webview_layer(&pop, 0.0, 0.0, 0.14);
        } else if (prev_x - x).abs() > 2.0 {
            crate::native::animate_webview_frame_native(
                &pop, prev_x, y, pop_w, pop_h, x, y, pop_w, pop_h, 0.14,
            );
        }
    }
    let _ = app.emit_to(&label, "tab-hover-card-data", payload);
    let _ = app.emit_to(
        win_wv_label(win_id, "browser-bar"),
        "tab-hover-card-visibility",
        true,
    );
    if !was_visible {
        ensure_hover_popover_watchdog(
            app.clone(),
            win_id.to_string(),
            HoverPopoverKind::TabHoverCard,
        );
    }
}

pub(crate) fn set_tab_hover_card_hover(
    app: &AppHandle,
    win_id: &str,
    source: &str,
    hovered: bool,
) {
    let is_visible = {
        let mut map = tab_hover_card_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        if source == "card" {
            st.card_hovered = hovered;
        } else {
            st.pill_hovered = hovered;
        }
        st.hide_gen = st.hide_gen.wrapping_add(1);
        st.visible
    };
    if is_visible && !hovered {
        ensure_hover_popover_watchdog(
            app.clone(),
            win_id.to_string(),
            HoverPopoverKind::TabHoverCard,
        );
    }
}

pub(crate) struct TabPopoverState {
    pub(crate) visible: bool,
    pub(crate) anchor_x: f64,
    pub(crate) trigger_rect: (f64, f64, f64, f64),
    pub(crate) popover_rect: (f64, f64, f64, f64),
    pub(crate) home_hovered: bool,
    pub(crate) popover_hovered: bool,
    pub(crate) hide_gen: u64,
    pub(crate) watchdog_gen: u64,
}

impl Default for TabPopoverState {
    fn default() -> Self {
        Self {
            visible: false,
            anchor_x: 80.0,
            trigger_rect: (0.0, 0.0, 0.0, 0.0),
            popover_rect: (0.0, 0.0, 0.0, 0.0),
            home_hovered: false,
            popover_hovered: false,
            hide_gen: 0,
            watchdog_gen: 0,
        }
    }
}

pub(crate) fn tab_popover_map() -> &'static std::sync::Mutex<HashMap<String, TabPopoverState>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<HashMap<String, TabPopoverState>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

pub(crate) fn tab_popover_height(tab_count: usize) -> f64 {
    let rows = tab_count.max(1) as f64;
    (32.0 + 10.0 + rows * 40.0 + (rows - 1.0) * 2.0).clamp(84.0, 340.0)
}

pub(crate) fn hide_tab_popover_now(app: &AppHandle, win_id: &str) {
    let was_visible = {
        let mut map = tab_popover_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        let prev = st.visible;
        st.visible = false;
        st.home_hovered = false;
        st.popover_hovered = false;
        st.hide_gen = st.hide_gen.wrapping_add(1);
        st.watchdog_gen = st.watchdog_gen.wrapping_add(1);
        prev
    };
    if was_visible {
        if let Some(pop) = app.get_webview(&win_wv_label(win_id, "tab-popover")) {
            hide_webview_cached(&pop);
        }
        let _ = app.emit_to(
            win_wv_label(win_id, "browser-bar"),
            "tab-popover-visibility",
            false,
        );
    }
}

pub(crate) fn position_and_show_tab_popover(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    anchor_x: f64,
    animate: bool,
) {
    let tab_count = state
        .inner
        .read()
        .unwrap()
        .window(win_id)
        .map(|w| w.tabs.len())
        .unwrap_or(1);
    let Some(window) = app.get_window(win_id) else {
        return;
    };
    let Ok(phys) = window.inner_size() else {
        return;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let logical: LogicalSize<f64> = phys.to_logical(scale);
    let win_w = logical.width.max(480.0);
    let win_h = logical.height.max(360.0);

    let pop_w = 276.0_f64.min(win_w - 16.0);
    let pop_h = tab_popover_height(tab_count).min((win_h - TOP_BAR_H - 16.0).max(84.0));
    let x = anchor_x.clamp(8.0, (win_w - pop_w - 8.0).max(8.0));
    // Sit right beneath #homeBtn (y=6..34 inside TOP_BAR_H=40) so moving from Home to the
    // popover does not cross a dead gap.
    let y = TOP_BAR_H - 5.0;

    let (was_visible, should_animate) = {
        let mut map = tab_popover_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        let was_visible = st.visible;
        st.visible = true;
        st.anchor_x = anchor_x;
        st.trigger_rect = (anchor_x, 0.0, 32.0, TOP_BAR_H);
        st.popover_rect = (x, y, pop_w, pop_h);
        st.hide_gen = st.hide_gen.wrapping_add(1);
        (was_visible, animate && !was_visible)
    };

    hide_menu_popover_now(app, win_id);
    hide_tab_hover_card_now(app, win_id);
    hide_omnibox_popover_now(app, win_id);
    hide_site_info_popover_now(app, win_id);
    let pop_label = win_wv_label(win_id, "tab-popover");
    if let Some(pop) = ensure_popover_webview(
        app,
        state,
        win_id,
        "tab-popover",
        "tab-popover.html",
        x,
        y,
        pop_w,
        pop_h,
        8.0,
        0.16,
        None,
        false,
    ) {
        set_webview_frame(&pop, x, y, pop_w, pop_h);
        crate::native::bring_webview_to_front(&pop);
        if should_animate {
            crate::native::animate_webview_layer(&pop, 0.0, 0.0, 0.13);
        }
    }
    let _ = app.emit_to(
        win_wv_label(win_id, "browser-bar"),
        "tab-popover-visibility",
        true,
    );
    let _ = app.emit_to(&pop_label, "chrome-state", state.snapshot_for_window(win_id));
    if !was_visible {
        ensure_hover_popover_watchdog(
            app.clone(),
            win_id.to_string(),
            HoverPopoverKind::TabPopover,
        );
    }
}

pub(crate) fn refresh_tab_popover_size_if_visible(app: &AppHandle, state: &AppState, win_id: &str) {
    let anchor_opt = {
        let map = tab_popover_map().lock().unwrap();
        map.get(win_id)
            .filter(|st| st.visible)
            .map(|st| st.anchor_x)
    };
    if let Some(anchor_x) = anchor_opt {
        position_and_show_tab_popover(app, state, win_id, anchor_x, false);
    }
}

#[derive(Default)]
pub(crate) struct DownloadToastState {
    pub(crate) visible: bool,
    pub(crate) hovered: bool,
    pub(crate) hide_gen: u64,
    pub(crate) last_height: f64,
}

pub(crate) fn download_toast_map() -> &'static std::sync::Mutex<HashMap<String, DownloadToastState>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<HashMap<String, DownloadToastState>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

#[derive(Default)]
pub(crate) struct TabSearchState {
    pub(crate) visible: bool,
}

pub(crate) fn tab_search_map() -> &'static std::sync::Mutex<HashMap<String, TabSearchState>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<HashMap<String, TabSearchState>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

pub(crate) fn build_tab_search_payload(state: &AppState, current_win_id: &str) -> Value {
    let guard = state.inner.read().unwrap();
    let current_is_private = guard
        .window(current_win_id)
        .map(|w| w.is_private)
        .unwrap_or(false);
    // Like Chrome's Incognito tab search: only windows of the same privacy class are listed.
    let visible_windows: Vec<_> = guard
        .window_order
        .iter()
        .filter_map(|wid| guard.window(wid))
        .filter(|w| w.is_private == current_is_private)
        .collect();
    let window_count = visible_windows.len();
    let mut open_tabs = Vec::new();
    let mut closed_tabs = Vec::new();

    for (w_idx, win) in visible_windows.into_iter().enumerate() {
        let active_id = win.active_tab_id.as_deref();
        for tab in &win.tabs {
            open_tabs.push(json!({
                "id": tab.id,
                "windowId": win.id,
                "windowIndex": w_idx + 1,
                "isCurrentWindow": win.id == current_win_id,
                "isPrivate": win.is_private,
                "isActive": active_id == Some(tab.id.as_str()),
                "pinned": tab.pinned,
                "audible": tab.audible,
                "muted": tab.muted,
                "sleeping": win.is_tab_effectively_sleeping(tab),
                "title": tab.title,
                "url": tab.url,
                "favicon": tab.favicon,
            }));
        }
        if !win.is_private && !current_is_private {
            for (c_idx, ct) in win.closed_tabs.iter().enumerate().rev() {
                closed_tabs.push(json!({
                    "windowId": win.id,
                    "closedIndex": c_idx,
                    "title": ct.title,
                    "url": ct.url,
                    "favicon": ct.favicon,
                }));
            }
        }
    }

    let bookmarks: Vec<Value> = state
        .bookmarks
        .list(None)
        .into_iter()
        .take(60)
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

    let history: Vec<Value> = if current_is_private {
        Vec::new()
    } else {
        let (rows, _total) = state.history.query_page(None, None, 0, 60);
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

    json!({
        "currentWindowId": current_win_id,
        "windowCount": window_count,
        "isPrivate": current_is_private,
        "openTabs": open_tabs,
        "closedTabs": closed_tabs,
        "bookmarks": bookmarks,
        "history": history,
    })
}

pub(crate) fn hide_tab_search_popover_now(app: &AppHandle, win_id: &str) {
    let was_visible = {
        let mut map = tab_search_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        let prev = st.visible;
        st.visible = false;
        prev
    };
    if was_visible {
        if let Some(pop) = app.get_webview(&win_wv_label(win_id, "tab-search")) {
            hide_webview_cached(&pop);
        }
    }
}

pub(crate) fn position_tab_search_popover(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    animate: bool,
) -> Option<tauri::Webview> {
    let window = app.get_window(win_id)?;
    let phys = window.inner_size().ok()?;
    let scale = window.scale_factor().unwrap_or(1.0);
    let logical: LogicalSize<f64> = phys.to_logical(scale);
    let win_w = logical.width.max(480.0);
    let win_h = logical.height.max(360.0);
    let top_h = top_chrome_height(state);

    let pop_w = 516.0_f64.min((win_w - 32.0).max(300.0));
    let pop_h = 460.0_f64.min((win_h - top_h - 32.0).max(200.0));
    let x = ((win_w - pop_w) * 0.5).max(16.0);
    let y = top_h + 12.0;

    let label = win_wv_label(win_id, "tab-search");
    let wv = if let Some(existing) = app.get_webview(&label) {
        existing
    } else {
        let is_private = state.is_window_private(win_id);
        let is_light = resolve_effective_is_light(&state.inner.read().unwrap().browser_settings.theme);
        let (_, _, popover_bg) = theme_colors(is_private, is_light);
        let init = build_chrome_init_script(win_id, is_private, is_light);
        let created = window
            .add_child(
                WebviewBuilder::new(&label, WebviewUrl::App("tab-search.html".into()))
                    .background_color(popover_bg)
                    .initialization_script(&init),
                LogicalPosition::new(x, y),
                LogicalSize::new(pop_w, pop_h),
            )
            .ok()?;
        crate::native::style_webview_card(&created, 10.0, 0.18);
        created
    };

    set_webview_frame(&wv, x, y, pop_w, pop_h);
    crate::native::bring_webview_to_front(&wv);
    if animate {
        crate::native::animate_webview_layer(&wv, 0.0, 0.0, 0.11);
    }
    Some(wv)
}

pub(crate) fn show_tab_search_popover(app: &AppHandle, state: &AppState, win_id: &str) {
    hide_menu_popover_now(app, win_id);
    hide_tab_popover_now(app, win_id);
    hide_tab_hover_card_now(app, win_id);
    hide_omnibox_popover_now(app, win_id);
    hide_download_toast_now(app, win_id);
    hide_site_info_popover_now(app, win_id);

    let was_visible = {
        let mut map = tab_search_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        let prev = st.visible;
        st.visible = true;
        prev
    };
    if let Some(wv) = position_tab_search_popover(app, state, win_id, !was_visible) {
        let _ = wv.set_focus();
        let payload = build_tab_search_payload(state, win_id);
        let _ = app.emit_to(win_wv_label(win_id, "tab-search"), "tab-search-open", payload);
    }
}

pub(crate) fn reposition_tab_search_if_visible(app: &AppHandle, state: &AppState, win_id: &str) {
    if tab_search_map()
        .lock()
        .unwrap()
        .get(win_id)
        .is_some_and(|s| s.visible)
    {
        let _ = position_tab_search_popover(app, state, win_id, false);
    }
}

#[derive(Default)]
pub(crate) struct SiteInfoPopoverState {
    pub(crate) visible: bool,
    pub(crate) anchor_x: f64,
    pub(crate) content_height: Option<f64>,
    pub(crate) last_hidden_at: Option<std::time::Instant>,
}

pub(crate) fn site_info_popover_map() -> &'static std::sync::Mutex<HashMap<String, SiteInfoPopoverState>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<HashMap<String, SiteInfoPopoverState>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

pub(crate) fn hide_site_info_popover_now(app: &AppHandle, win_id: &str) {
    let was_visible = {
        let mut map = site_info_popover_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        let prev = st.visible;
        st.visible = false;
        if prev {
            st.last_hidden_at = Some(std::time::Instant::now());
        }
        prev
    };
    if was_visible {
        if let Some(pop) = app.get_webview(&win_wv_label(win_id, "site-info-popover")) {
            hide_webview_cached(&pop);
        }
        let _ = app.emit_to(
            win_wv_label(win_id, "browser-bar"),
            "site-info-popover-visibility",
            false,
        );
    }
}

pub(crate) fn resize_site_info_popover_to_height(app: &AppHandle, win_id: &str, content_height: f64) {
    let anchor_opt = {
        let mut map = site_info_popover_map().lock().unwrap();
        let Some(st) = map.get_mut(win_id) else {
            return;
        };
        if !st.visible {
            return;
        }
        st.content_height = Some(content_height);
        Some(st.anchor_x)
    };
    let Some(anchor_x) = anchor_opt else {
        return;
    };
    let Some(window) = app.get_window(win_id) else {
        return;
    };
    let Ok(phys) = window.inner_size() else {
        return;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let logical: LogicalSize<f64> = phys.to_logical(scale);
    let win_w = logical.width.max(480.0);
    let win_h = logical.height.max(360.0);

    let pop_w = 316.0_f64.min((win_w - 16.0).max(260.0));
    let pop_h = content_height.clamp(120.0, (win_h - TOP_BAR_H - 16.0).max(160.0));
    let x = anchor_x.clamp(8.0, (win_w - pop_w - 8.0).max(8.0));
    let y = TOP_BAR_H - 2.0;

    if let Some(pop) = app.get_webview(&win_wv_label(win_id, "site-info-popover")) {
        set_webview_frame(&pop, x, y, pop_w, pop_h);
    }
}

pub(crate) fn position_site_info_popover(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    anchor_x: f64,
    animate: bool,
) -> Option<tauri::Webview> {
    let window = app.get_window(win_id)?;
    let phys = window.inner_size().ok()?;
    let scale = window.scale_factor().unwrap_or(1.0);
    let logical: LogicalSize<f64> = phys.to_logical(scale);
    let win_w = logical.width.max(480.0);
    let win_h = logical.height.max(360.0);

    let desired_h = {
        let map = site_info_popover_map().lock().unwrap();
        map.get(win_id)
            .and_then(|s| s.content_height)
            .unwrap_or(456.0)
    };
    let pop_w = 316.0_f64.min((win_w - 16.0).max(260.0));
    let pop_h = desired_h.clamp(120.0, (win_h - TOP_BAR_H - 16.0).max(160.0));
    let x = anchor_x.clamp(8.0, (win_w - pop_w - 8.0).max(8.0));
    let y = TOP_BAR_H - 2.0;

    let label = win_wv_label(win_id, "site-info-popover");
    let wv = if let Some(existing) = app.get_webview(&label) {
        existing
    } else {
        let is_private = state.is_window_private(win_id);
        let is_light = resolve_effective_is_light(&state.inner.read().unwrap().browser_settings.theme);
        let (_, _, popover_bg) = theme_colors(is_private, is_light);
        let init = build_chrome_init_script(win_id, is_private, is_light);
        let created = window
            .add_child(
                WebviewBuilder::new(&label, WebviewUrl::App("site-info-popover.html".into()))
                    .background_color(popover_bg)
                    .initialization_script(&init),
                LogicalPosition::new(x, y),
                LogicalSize::new(pop_w, pop_h),
            )
            .ok()?;
        crate::native::style_webview_card(&created, 10.0, 0.18);
        created
    };

    set_webview_frame(&wv, x, y, pop_w, pop_h);
    crate::native::bring_webview_to_front(&wv);
    if animate {
        crate::native::animate_webview_layer(&wv, 0.0, 0.0, 0.11);
    }
    Some(wv)
}

pub(crate) fn show_site_info_popover(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    anchor_x: f64,
) {
    hide_menu_popover_now(app, win_id);
    hide_tab_popover_now(app, win_id);
    hide_tab_hover_card_now(app, win_id);
    hide_omnibox_popover_now(app, win_id);
    hide_download_toast_now(app, win_id);
    hide_tab_search_popover_now(app, win_id);
    hide_bookmark_popover_now(app, win_id);

    let was_visible = {
        let mut map = site_info_popover_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        let prev = st.visible;
        st.visible = true;
        st.anchor_x = anchor_x;
        prev
    };
    if let Some(wv) = position_site_info_popover(app, state, win_id, anchor_x, !was_visible) {
        let _ = wv.set_focus();
        let _ = app.emit_to(
            win_wv_label(win_id, "browser-bar"),
            "site-info-popover-visibility",
            true,
        );
        let _ = app.emit_to(
            win_wv_label(win_id, "site-info-popover"),
            "site-info-open",
            (),
        );
    }
}

pub(crate) fn toggle_site_info_popover(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    anchor_x: f64,
) {
    let (is_visible, recently_hidden) = {
        let mut map = site_info_popover_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        if st.visible {
            (true, false)
        } else if let Some(ts) = st.last_hidden_at {
            if ts.elapsed() < std::time::Duration::from_millis(220) {
                st.last_hidden_at = None;
                (false, true)
            } else {
                (false, false)
            }
        } else {
            (false, false)
        }
    };
    if recently_hidden {
        return;
    }
    if is_visible {
        hide_site_info_popover_now(app, win_id);
    } else {
        show_site_info_popover(app, state, win_id, anchor_x);
    }
}

pub(crate) fn reposition_site_info_popover_if_visible(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
) {
    let anchor_opt = {
        let map = site_info_popover_map().lock().unwrap();
        map.get(win_id)
            .filter(|s| s.visible)
            .map(|s| s.anchor_x)
    };
    if let Some(anchor_x) = anchor_opt {
        let _ = position_site_info_popover(app, state, win_id, anchor_x, false);
    }
}

pub(crate) const PDF_VIEWER_BAR_H: f64 = 40.0;
pub(crate) const PDF_VIEWER_EDIT_BAR_H: f64 = 36.0;
pub(crate) const PDF_VIEWER_SIDEBAR_W: f64 = 236.0;

#[derive(Default)]
pub(crate) struct BookmarkPopoverState {
    pub(crate) visible: bool,
    pub(crate) anchor_x: f64,
    pub(crate) height: f64,
}

pub(crate) fn bookmark_popover_map(
) -> &'static std::sync::Mutex<HashMap<String, BookmarkPopoverState>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<HashMap<String, BookmarkPopoverState>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

pub(crate) fn hide_bookmark_popover_now(app: &AppHandle, win_id: &str) {
    let was_visible = {
        let mut map = bookmark_popover_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        let prev = st.visible;
        st.visible = false;
        prev
    };
    if let Some(wv) = app.get_webview(&win_wv_label(win_id, "bookmark-popover")) {
        hide_webview_cached(&wv);
    }
    if was_visible {
        let _ = app.emit_to(
            win_wv_label(win_id, "browser-bar"),
            "bookmark-popover-visibility",
            false,
        );
    }
}

fn position_bookmark_popover(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    anchor_x: f64,
    height_hint: f64,
    animate: bool,
) -> Option<tauri::Webview> {
    let window = app.get_window(win_id)?;
    let phys = window.inner_size().ok()?;
    let scale = window.scale_factor().unwrap_or(1.0);
    let logical: LogicalSize<f64> = phys.to_logical(scale);
    let win_w = logical.width.max(480.0);
    let win_h = logical.height.max(360.0);

    let top_h = top_chrome_height(state);
    let pop_w = 322.0_f64.min((win_w - 24.0).max(260.0));
    let pop_h = height_hint.clamp(186.0, (win_h - top_h - 24.0).max(186.0));
    let x = (anchor_x - pop_w * 0.5).clamp(10.0, (win_w - pop_w - 10.0).max(10.0));
    let y = top_h + 5.0;

    let wv = ensure_popover_webview(
        app,
        state,
        win_id,
        "bookmark-popover",
        "bookmark-popover.html",
        x,
        y,
        pop_w,
        pop_h,
        12.0,
        0.18,
        None,
        true,
    )?;
    set_webview_frame(&wv, x, y, pop_w, pop_h);
    crate::native::bring_webview_to_front(&wv);
    if animate {
        crate::native::animate_webview_layer(&wv, 0.0, 0.0, 0.12);
    }
    Some(wv)
}

pub(crate) fn resize_bookmark_popover(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    height: f64,
) {
    let anchor_opt = {
        let mut map = bookmark_popover_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        st.height = height.clamp(186.0, 320.0);
        if st.visible {
            Some((st.anchor_x, st.height))
        } else {
            None
        }
    };
    if let Some((anchor_x, h)) = anchor_opt {
        let _ = position_bookmark_popover(app, state, win_id, anchor_x, h, false);
    }
}

pub(crate) fn reposition_bookmark_popover_if_visible(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
) {
    let info = {
        let map = bookmark_popover_map().lock().unwrap();
        map.get(win_id)
            .filter(|s| s.visible)
            .map(|s| (s.anchor_x, if s.height > 100.0 { s.height } else { 206.0 }))
    };
    if let Some((anchor_x, h)) = info {
        let _ = position_bookmark_popover(app, state, win_id, anchor_x, h, false);
    }
}

pub(crate) fn open_bookmark_popover_for_tab(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    tab_id: Option<&str>,
    anchor_x: Option<f64>,
) -> Result<Value, String> {
    let (target_tab, is_private) = {
        let guard = state.inner.read().unwrap();
        let Some(win) = guard.window(win_id) else {
            return Err("Window not found.".to_string());
        };
        let tab = match tab_id.filter(|s| !s.trim().is_empty()) {
            Some(tid) => win.tab_by_id(tid),
            None => win.active_tab(),
        }
        .filter(|t| t.is_web())
        .cloned();
        (tab, win.is_private)
    };
    let Some(tab) = target_tab else {
        return Ok(json!({ "ok": false }));
    };

    // Resolve anchor X from caller, hover card (if triggered from hovered tab), or toolbar default.
    let resolved_anchor_x = anchor_x
        .or_else(|| {
            let map = tab_hover_card_map().lock().unwrap();
            map.get(win_id)
                .filter(|s| s.tab_id.as_deref() == Some(tab.id.as_str()) && s.anchor_w > 0.0)
                .map(|s| s.anchor_x + s.anchor_w * 0.5)
        })
        .unwrap_or_else(|| {
            app.get_window(win_id)
                .and_then(|w| {
                    let scale = w.scale_factor().unwrap_or(1.0);
                    w.inner_size()
                        .ok()
                        .map(|sz| sz.to_logical::<f64>(scale).width * 0.62)
                })
                .unwrap_or(560.0)
        });

    let existing = state
        .bookmarks
        .list(None)
        .into_iter()
        .find(|b| b.url.eq_ignore_ascii_case(&tab.url) || b.url == tab.url);

    let (entry, just_added) = if let Some(found) = existing {
        (found, false)
    } else {
        let created = state
            .bookmarks
            .add(&tab.url, Some(&tab.title), tab.favicon.clone(), None)?;
        emit_bookmarks_updated(app, state.as_ref());
        emit_chrome_state_all_windows(app, state.as_ref());
        (created, true)
    };

    let folders = state.bookmarks.list_folders();
    let selected_folders = state.bookmarks.folders_for_url(&tab.url);

    hide_menu_popover_now(app, win_id);
    hide_tab_popover_now(app, win_id);
    hide_tab_hover_card_now(app, win_id);
    hide_omnibox_popover_now(app, win_id);
    hide_site_info_popover_now(app, win_id);
    hide_tab_search_popover_now(app, win_id);

    let was_visible = {
        let mut map = bookmark_popover_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        let prev = st.visible;
        st.visible = true;
        st.anchor_x = resolved_anchor_x;
        st.height = 206.0;
        prev
    };

    if let Some(wv) = position_bookmark_popover(
        app,
        state.as_ref(),
        win_id,
        resolved_anchor_x,
        206.0,
        !was_visible,
    ) {
        let _ = wv.set_focus();
        let _ = app.emit_to(
            win_wv_label(win_id, "browser-bar"),
            "bookmark-popover-visibility",
            true,
        );
        let payload = json!({
            "id": entry.id,
            "title": entry.title,
            "url": entry.url,
            "favicon": entry.favicon.clone().or(tab.favicon),
            "folder": entry.folder,
            "folders": folders,
            "selectedFolders": selected_folders,
            "justAdded": just_added,
            "isPrivate": is_private,
        });
        let _ = app.emit_to(
            win_wv_label(win_id, "bookmark-popover"),
            "bookmark-popover-data",
            payload.clone(),
        );
        return Ok(json!({ "ok": true, "justAdded": just_added, "entry": entry }));
    }

    Ok(json!({ "ok": true, "justAdded": just_added }))
}

// ── Docked In-Viewer PDF Toolbar & Collapsible Sidebar ───────────────────────

#[derive(Default, Clone)]
pub(crate) struct PdfViewerChromeState {
    pub(crate) sidebar_open: bool,
    pub(crate) editing: bool,
    pub(crate) section: Option<String>,
    pub(crate) last_tab_id: String,
    pub(crate) last_url: String,
    pub(crate) last_page: usize,
    pub(crate) last_zoom: f64,
    pub(crate) zoom_mode: String,
    pub(crate) last_content_rect: (f64, f64, f64, f64),
    pub(crate) native_mounted: bool,
}

pub(crate) fn pdf_viewer_chrome_map(
) -> &'static std::sync::Mutex<HashMap<String, PdfViewerChromeState>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<HashMap<String, PdfViewerChromeState>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

pub(crate) fn is_tab_pdf_viewer_target(tab_id: &str, url: &str) -> bool {
    if crate::native::is_tab_pdf_mime_native(tab_id) {
        return true;
    }
    let clean = url.trim().to_ascii_lowercase();
    if !(clean.starts_with("http://")
        || clean.starts_with("https://")
        || clean.starts_with("file://"))
    {
        return false;
    }
    let without_hash = clean.split('#').next().unwrap_or(&clean);
    let without_query = without_hash.split('?').next().unwrap_or(without_hash);
    without_query.ends_with(".pdf")
}

pub(crate) fn hide_docked_pdf_viewer_chrome(app: &AppHandle, win_id: &str) {
    if let Some(bar) = app.get_webview(&win_wv_label(win_id, "pdf-viewer-bar")) {
        hide_webview_cached(&bar);
    }
    if let Some(side) = app.get_webview(&win_wv_label(win_id, "pdf-viewer-sidebar")) {
        hide_webview_cached(&side);
    }
    crate::native::hide_native_pdf_view(app, win_id);
    if let Some(st) = pdf_viewer_chrome_map().lock().unwrap().get_mut(win_id) {
        st.native_mounted = false;
    }
}

pub(crate) fn set_pdf_viewer_editing(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    editing: bool,
) -> bool {
    {
        let mut map = pdf_viewer_chrome_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        st.editing = editing;
    }
    crate::native::native_pdf_set_editing_mode(app, win_id, editing);
    apply_layout_for_window(app, state, win_id);
    let is_private = state.is_window_private(win_id);
    let _ = app.emit_to(
        win_wv_label(win_id, "pdf-viewer-bar"),
        "pdf-viewer-sync",
        json!({ "editing": editing, "isPrivate": is_private }),
    );
    editing
}

pub(crate) fn toggle_pdf_viewer_sidebar(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    section: Option<String>,
) -> bool {
    let (now_open, active_section) = {
        let mut map = pdf_viewer_chrome_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        if let Some(sec) = section {
            if st.sidebar_open && st.section.as_deref() == Some(sec.as_str()) {
                st.sidebar_open = false;
                st.section = None;
            } else {
                st.sidebar_open = true;
                st.section = Some(sec);
            }
        } else {
            st.sidebar_open = !st.sidebar_open;
            if st.sidebar_open && st.section.is_none() {
                st.section = Some("pages".to_string());
            }
        }
        (st.sidebar_open, st.section.clone())
    };

    apply_layout_for_window(app, state, win_id);

    let is_private = state.is_window_private(win_id);
    let _ = app.emit_to(
        win_wv_label(win_id, "pdf-viewer-bar"),
        "pdf-viewer-sync",
        json!({ "sidebarOpen": now_open, "isPrivate": is_private }),
    );
    if now_open {
        let _ = app.emit_to(
            win_wv_label(win_id, "pdf-viewer-sidebar"),
            "pdf-viewer-sync",
            json!({
                "sidebarOpen": true,
                "section": active_section,
                "isPrivate": is_private,
                "reloadInfo": false,
            }),
        );
    }
    now_open
}

pub(crate) fn close_pdf_viewer_sidebar(app: &AppHandle, state: &AppState, win_id: &str) {
    {
        let mut map = pdf_viewer_chrome_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        st.sidebar_open = false;
    }
    apply_layout_for_window(app, state, win_id);
    let is_private = state.is_window_private(win_id);
    let _ = app.emit_to(
        win_wv_label(win_id, "pdf-viewer-bar"),
        "pdf-viewer-sync",
        json!({ "sidebarOpen": false, "isPrivate": is_private }),
    );
}

/// Position the integrated PDF Viewer top bar (40px, or 76px while editing), optional left
/// sidebar (236px), and native PDFKit view inside the PDF tab's pane rect.
/// Returns `((x, y, w, h), native_mounted)` where `native_mounted == true` means the native
/// PDFKit `PDFView` owns the content rect and the fallback `WKWebView` should stay hidden.
pub(crate) fn layout_docked_pdf_viewer_for_pane(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    tab_id: &str,
    tab_url: &str,
    zoom: f64,
    pane_x: f64,
    pane_y: f64,
    pane_w: f64,
    pane_h: f64,
) -> ((f64, f64, f64, f64), bool) {
    let base_url = tab_url.split('#').next().unwrap_or(tab_url).to_string();
    let (sidebar_open, editing, section, doc_changed, saved_zoom, saved_mode, saved_page) = {
        let mut map = pdf_viewer_chrome_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        let changed = st.last_tab_id != tab_id || st.last_url != base_url;
        if changed {
            st.last_tab_id = tab_id.to_string();
            st.last_url = base_url.clone();
            st.editing = false;
            st.last_page = 1;
            st.last_zoom = zoom;
            st.zoom_mode = "fit-width".to_string();
        }
        (
            st.sidebar_open,
            st.editing,
            st.section.clone(),
            changed,
            if st.last_zoom > 0.1 { st.last_zoom } else { zoom },
            if st.zoom_mode.is_empty() {
                "fit-width".to_string()
            } else {
                st.zoom_mode.clone()
            },
            st.last_page.max(1),
        )
    };

    let target_bar_h = PDF_VIEWER_BAR_H + if editing { PDF_VIEWER_EDIT_BAR_H } else { 0.0 };
    let bar_h = target_bar_h.min((pane_h - 80.0).max(32.0));
    let show_sidebar = sidebar_open && pane_w >= 420.0;
    let side_w = if show_sidebar {
        PDF_VIEWER_SIDEBAR_W.min((pane_w * 0.42).max(200.0))
    } else {
        0.0
    };
    let body_y = pane_y + bar_h;
    let body_h = (pane_h - bar_h).max(80.0);
    let content_rect = (pane_x + side_w, body_y, (pane_w - side_w).max(160.0), body_h);

    if let Some(bar_wv) = ensure_popover_webview(
        app,
        state,
        win_id,
        "pdf-viewer-bar",
        "pdf-viewer-bar.html",
        pane_x,
        pane_y,
        pane_w,
        bar_h,
        0.0,
        0.0,
        None,
        true,
    ) {
        set_webview_frame(&bar_wv, pane_x, pane_y, pane_w, bar_h);
        crate::native::style_webview_card(&bar_wv, 0.0, 0.0);
    }

    if show_sidebar {
        if let Some(side_wv) = ensure_popover_webview(
            app,
            state,
            win_id,
            "pdf-viewer-sidebar",
            "pdf-viewer-sidebar.html",
            pane_x,
            body_y,
            side_w,
            body_h,
            0.0,
            0.0,
            None,
            true,
        ) {
            set_webview_frame(&side_wv, pane_x, body_y, side_w, body_h);
            crate::native::style_webview_card(&side_wv, 0.0, 0.0);
        }
    } else if let Some(side_wv) = app.get_webview(&win_wv_label(win_id, "pdf-viewer-sidebar")) {
        hide_webview_cached(&side_wv);
    }

    let (is_private, is_light) = {
        let guard = state.inner.read().unwrap();
        let is_priv = guard.window(win_id).map(|w| w.is_private).unwrap_or(false);
        let light = resolve_effective_is_light(&guard.browser_settings.theme) && !is_priv;
        (is_priv, light)
    };

    // Mount native PDFKit view whenever we have a local/cached file path (instant for file://,
    // and triggered automatically after async fetch for remote http(s):// PDFs).
    let mut native_mounted = false;
    if let Some((pref_key, local_path)) = crate::commands::cached_pdf_path_for_tab(tab_id, tab_url) {
        if let Some(window) = app.get_window(win_id) {
            let saved_pref = if !is_private {
                state.pdf_prefs.get(&pref_key)
            } else {
                None
            };
            let restore_page = saved_pref.as_ref().map(|p| p.page);
            let restore_zoom = saved_pref
                .as_ref()
                .map(|p| (crate::native::zoom_mode_from_str(&p.zoom_mode), p.zoom));
            crate::native::sync_native_pdf_view(
                &window,
                win_id,
                tab_id,
                Some(local_path),
                content_rect,
                is_light,
                restore_page,
                restore_zoom,
                false,
            );
            native_mounted = true;
        }
    } else {
        crate::native::hide_native_pdf_view(app, win_id);
        // Kick off background download for remote http(s) PDFs so native PDFKit takes over
        if base_url.starts_with("http://") || base_url.starts_with("https://") {
            if let Some(state_arc) = app.try_state::<Arc<AppState>>() {
                crate::commands::ensure_remote_pdf_cached_async(
                    app.clone(),
                    state_arc.inner().clone(),
                    win_id.to_string(),
                    tab_id.to_string(),
                    base_url.clone(),
                );
            }
        }
    }

    {
        let mut map = pdf_viewer_chrome_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        st.last_content_rect = content_rect;
        st.native_mounted = native_mounted;
    }

    let sync_payload = json!({
        "reloadInfo": doc_changed,
        "sidebarOpen": show_sidebar,
        "editing": editing,
        "section": section,
        "zoom": saved_zoom,
        "zoomMode": saved_mode,
        "page": saved_page,
        "isPrivate": is_private,
    });
    let _ = app.emit_to(
        win_wv_label(win_id, "pdf-viewer-bar"),
        "pdf-viewer-sync",
        sync_payload.clone(),
    );
    if show_sidebar {
        let _ = app.emit_to(
            win_wv_label(win_id, "pdf-viewer-sidebar"),
            "pdf-viewer-sync",
            sync_payload,
        );
    }

    (content_rect, native_mounted)
}

pub(crate) fn pdf_tools_popover_map(
) -> &'static std::sync::Mutex<HashMap<String, bool>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<HashMap<String, bool>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

pub(crate) fn hide_pdf_tools_popover_now(app: &AppHandle, win_id: &str) {
    let was_visible = pdf_tools_popover_map()
        .lock()
        .unwrap()
        .insert(win_id.to_string(), false)
        .unwrap_or(false);
    if let Some(wv) = app.get_webview(&win_wv_label(win_id, "pdf-tools-popover")) {
        hide_webview_cached(&wv);
    }
    if was_visible {
        let _ = app.emit_to(
            win_wv_label(win_id, "browser-bar"),
            "pdf-tools-popover-visibility",
            false,
        );
    }
}

pub(crate) fn position_pdf_tools_popover(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    animate: bool,
) -> Result<(), String> {
    let Some(window) = app.get_window(win_id) else {
        return Ok(());
    };
    let Ok(phys) = window.inner_size() else {
        return Ok(());
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let logical: LogicalSize<f64> = phys.to_logical(scale);
    let win_w = logical.width.max(480.0);
    let win_h = logical.height.max(360.0);

    let top_h = top_chrome_height(state);
    let pop_w = 336.0_f64.min((win_w - 24.0).max(260.0));
    let pop_h = 468.0_f64.min((win_h - top_h - 24.0).max(240.0));
    let x = (win_w - FRAME_INSET - pop_w - 6.0).max(8.0);
    let y = top_h + 6.0;

    let Some(wv) = ensure_popover_webview(
        app,
        state,
        win_id,
        "pdf-tools-popover",
        "pdf-tools-popover.html",
        x,
        y,
        pop_w,
        pop_h,
        10.0,
        0.18,
        None,
        true,
    ) else {
        return Ok(());
    };
    set_webview_frame(&wv, x, y, pop_w, pop_h);
    crate::native::bring_webview_to_front(&wv);
    if animate {
        crate::native::animate_webview_layer(&wv, 0.0, 0.0, 0.14);
    }
    let _ = wv.set_focus();
    pdf_tools_popover_map()
        .lock()
        .unwrap()
        .insert(win_id.to_string(), true);
    let _ = app.emit_to(
        win_wv_label(win_id, "browser-bar"),
        "pdf-tools-popover-visibility",
        true,
    );
    let _ = app.emit_to(
        win_wv_label(win_id, "pdf-tools-popover"),
        "pdf-tools-refresh",
        (),
    );
    Ok(())
}

pub(crate) fn toggle_pdf_tools_popover(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
) -> Result<bool, String> {
    let currently_visible = pdf_tools_popover_map()
        .lock()
        .unwrap()
        .get(win_id)
        .copied()
        .unwrap_or(false);
    if currently_visible {
        hide_pdf_tools_popover_now(app, win_id);
        return Ok(false);
    }
    hide_menu_popover_now(app, win_id);
    hide_tab_popover_now(app, win_id);
    hide_tab_hover_card_now(app, win_id);
    hide_omnibox_popover_now(app, win_id);
    hide_site_info_popover_now(app, win_id);
    position_pdf_tools_popover(app, state, win_id, true)?;
    Ok(true)
}

pub(crate) fn reposition_pdf_tools_popover_if_visible(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
) {
    let visible = pdf_tools_popover_map()
        .lock()
        .unwrap()
        .get(win_id)
        .copied()
        .unwrap_or(false);
    if visible {
        let _ = position_pdf_tools_popover(app, state, win_id, false);
    }
}

pub(crate) fn cleanup_window_overlay_states(win_id: &str) {
    menu_popover_map().lock().unwrap().remove(win_id);
    find_bar_map().lock().unwrap().remove(win_id);
    omnibox_popover_map().lock().unwrap().remove(win_id);
    tab_popover_map().lock().unwrap().remove(win_id);
    tab_hover_card_map().lock().unwrap().remove(win_id);
    download_toast_map().lock().unwrap().remove(win_id);
    tab_search_map().lock().unwrap().remove(win_id);
    site_info_popover_map().lock().unwrap().remove(win_id);
    bookmark_popover_map().lock().unwrap().remove(win_id);
    if let Some(mut st) = permission_popover_map().lock().unwrap().remove(win_id) {
        if let Some(responder) = st.pending_responder.take() {
            responder(false, false);
        }
    }
    tab_anchor_map().lock().unwrap().remove(win_id);
    pdf_viewer_chrome_map().lock().unwrap().remove(win_id);
    pdf_tools_popover_map().lock().unwrap().remove(win_id);
    last_visible_tab_map().lock().unwrap().remove(win_id);
    for base in [
        "browser-bar",
        "browser-home",
        "browser-home-2",
        "browser-home-3",
        "tab-popover",
        "tab-hover-card",
        "menu-popover",
        "omnibox-popover",
        "find-bar",
        "download-toast",
        "tab-search",
        "site-info-popover",
        "permission-popover",
        "browser-history",
        "browser-bookmarks",
        "browser-passwords",
        "browser-extensions",
        "browser-settings",
    ] {
        clear_webview_frame_cache(&win_wv_label(win_id, base));
    }
}

pub(crate) fn emit_downloads_state(app: &AppHandle, state: &AppState) {
    let snap = state.downloads_snapshot();
    emit_to_all_windows_chrome(app, state, "browser-bar", "downloads-state", snap.clone());
    if app.get_webview_window("downloads").is_some() {
        let _ = app.emit_to("downloads", "downloads-state", snap.clone());
    }
    for wid in state.all_window_ids() {
        let toast_lbl = win_wv_label(&wid, "download-toast");
        if app.get_webview(&toast_lbl).is_some() {
            let _ = app.emit_to(&toast_lbl, "downloads-state", snap.clone());
        }
    }
    let desired_h = download_toast_height(&snap);
    let visible_wins: Vec<String> = {
        let map = download_toast_map().lock().unwrap();
        map.iter()
            .filter(|(_, st)| st.visible && (st.last_height - desired_h).abs() > 2.0)
            .map(|(wid, _)| wid.clone())
            .collect()
    };
    if !visible_wins.is_empty() {
        let app_c = app.clone();
        let state_arc = app.state::<Arc<AppState>>().inner().clone();
        let _ = app.run_on_main_thread(move || {
            for wid in visible_wins {
                if download_toast_map()
                    .lock()
                    .unwrap()
                    .get(&wid)
                    .is_some_and(|st| st.visible)
                {
                    position_download_toast(&app_c, &state_arc, &wid, false);
                }
            }
        });
    }
}

pub(crate) fn download_toast_height(snap: &DownloadsSnapshot) -> f64 {
    let active_count = snap
        .items
        .iter()
        .filter(|i| i.state == DownloadState::Downloading)
        .count();
    let visible_rows = if active_count > 0 {
        active_count.min(3)
    } else if !snap.items.is_empty() {
        1
    } else {
        0
    };
    (36.0 + (visible_rows.max(1) as f64) * 74.0).clamp(112.0, 290.0)
}

pub(crate) fn hide_download_toast_now(app: &AppHandle, win_id: &str) {
    {
        let mut map = download_toast_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        st.visible = false;
        st.hovered = false;
        st.hide_gen = st.hide_gen.wrapping_add(1);
    }
    if let Some(wv) = app.get_webview(&win_wv_label(win_id, "download-toast")) {
        hide_webview_cached(&wv);
    }
}

pub(crate) fn position_download_toast(app: &AppHandle, state: &AppState, win_id: &str, animate: bool) {
    let Some(window) = app.get_window(win_id) else {
        return;
    };
    let Ok(phys) = window.inner_size() else {
        return;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let logical: LogicalSize<f64> = phys.to_logical(scale);
    let win_w = logical.width.max(480.0);
    let win_h = logical.height.max(360.0);

    let top_h = top_chrome_height(state);
    let snap = state.downloads_snapshot();
    let toast_w = 324.0_f64.min((win_w - 24.0).max(240.0));
    let toast_h = download_toast_height(&snap).min((win_h - top_h - 24.0).max(96.0));
    let x = (win_w - FRAME_INSET - toast_w - 6.0).max(8.0);
    let y = top_h + 8.0;

    let should_animate = {
        let mut map = download_toast_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        let was_visible = st.visible;
        st.visible = true;
        st.last_height = toast_h;
        if snap.active_count > 0 || !was_visible {
            st.hide_gen = st.hide_gen.wrapping_add(1);
        }
        animate && !was_visible
    };

    let toast_label = win_wv_label(win_id, "download-toast");
    if let Some(wv) = ensure_popover_webview(
        app,
        state,
        win_id,
        "download-toast",
        "download-toast.html",
        x,
        y,
        toast_w,
        toast_h,
        8.0,
        0.16,
        None,
        false,
    ) {
        set_webview_frame(&wv, x, y, toast_w, toast_h);
        crate::native::bring_webview_to_front(&wv);
        if should_animate {
            crate::native::animate_webview_layer(&wv, 14.0, 0.0, 0.16);
        }
    }
    let _ = app.emit_to(&toast_label, "downloads-state", snap.clone());
    if snap.active_count == 0 {
        schedule_download_toast_auto_hide_for(app, state, win_id);
    }
}

pub(crate) fn reposition_download_toast_if_visible(app: &AppHandle, _state: &AppState, win_id: &str) {
    if !download_toast_map()
        .lock()
        .unwrap()
        .get(win_id)
        .is_some_and(|st| st.visible)
    {
        return;
    }
    let app_c = app.clone();
    let state_arc = app.state::<Arc<AppState>>().inner().clone();
    let wid = win_id.to_string();
    let _ = app.run_on_main_thread(move || {
        if download_toast_map()
            .lock()
            .unwrap()
            .get(&wid)
            .is_some_and(|st| st.visible)
        {
            position_download_toast(&app_c, &state_arc, &wid, false);
        }
    });
}

pub(crate) fn show_download_toast_if_enabled(app: &AppHandle, state: &AppState) {
    let show = state
        .inner
        .read()
        .unwrap()
        .browser_settings
        .downloads
        .show_download_toast;
    if !show {
        return;
    }
    let wid = state.focused_window_id();
    let app_c = app.clone();
    let state_arc = app.state::<Arc<AppState>>().inner().clone();
    let _ = app.run_on_main_thread(move || {
        position_download_toast(&app_c, &state_arc, &wid, true);
    });
}

pub(crate) fn schedule_download_toast_auto_hide_for(app: &AppHandle, state: &AppState, win_id: &str) {
    let (active_count, auto_hide_secs) = {
        let snap = state.downloads_snapshot();
        (snap.active_count, snap.toast_auto_hide_secs)
    };
    if active_count > 0 || auto_hide_secs == 0 {
        return;
    }
    let expected_gen = {
        let mut map = download_toast_map().lock().unwrap();
        let Some(st) = map.get_mut(win_id) else {
            return;
        };
        if !st.visible || st.hovered {
            return;
        }
        st.hide_gen = st.hide_gen.wrapping_add(1);
        st.hide_gen
    };
    let app_c = app.clone();
    let wid = win_id.to_string();
    let delay = std::time::Duration::from_secs(auto_hide_secs as u64);
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(delay).await;
        let should_hide = {
            let map = download_toast_map().lock().unwrap();
            map.get(&wid)
                .is_some_and(|st| st.hide_gen == expected_gen && st.visible && !st.hovered)
        };
        if should_hide {
            let app_main = app_c.clone();
            let wid_main = wid.clone();
            let _ = app_c.run_on_main_thread(move || {
                hide_download_toast_now(&app_main, &wid_main);
            });
        }
    });
}

pub(crate) fn schedule_download_toast_auto_hide(app: &AppHandle, state: &AppState) {
    let visible_wins: Vec<String> = download_toast_map()
        .lock()
        .unwrap()
        .iter()
        .filter(|(_, st)| st.visible)
        .map(|(wid, _)| wid.clone())
        .collect();
    for wid in visible_wins {
        schedule_download_toast_auto_hide_for(app, state, &wid);
    }
}

// ── Navigator-Styled Confirmation Dialog (Close Tabs / Quit) ─────────────────

#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfirmDialogPayload {
    pub title: String,
    pub message: String,
    pub badge: String,
    pub confirm_label: String,
    pub cancel_label: String,
    pub is_app_quit: bool,
}

#[derive(Default, Clone)]
pub(crate) struct ConfirmDialogState {
    pub(crate) visible: bool,
    pub(crate) payload: Option<ConfirmDialogPayload>,
    pub(crate) is_app_quit: bool,
}

pub(crate) fn confirm_dialog_map() -> &'static std::sync::Mutex<HashMap<String, ConfirmDialogState>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<HashMap<String, ConfirmDialogState>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

fn bypass_window_close_set() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static SET: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    SET.get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()))
}

pub(crate) fn mark_bypass_window_close_confirm(win_id: &str) {
    bypass_window_close_set()
        .lock()
        .unwrap()
        .insert(win_id.to_string());
}

pub(crate) fn take_bypass_window_close_confirm(win_id: &str) -> bool {
    bypass_window_close_set().lock().unwrap().remove(win_id)
}

pub(crate) fn build_confirm_dialog_payload(
    tab_count: usize,
    window_count: usize,
    is_app_quit: bool,
) -> ConfirmDialogPayload {
    if is_app_quit {
        let badge = if window_count > 1 {
            format!("{tab_count} tabs · {window_count} windows")
        } else {
            format!("{tab_count} tabs")
        };
        let message = if window_count > 1 {
            format!(
                "You have {tab_count} open tabs across {window_count} windows. Are you sure you want to quit Navigator?"
            )
        } else {
            format!("You have {tab_count} open tabs. Are you sure you want to quit Navigator?")
        };
        ConfirmDialogPayload {
            title: "Quit Navigator?".to_string(),
            message,
            badge,
            confirm_label: "Quit Navigator".to_string(),
            cancel_label: "Cancel".to_string(),
            is_app_quit: true,
        }
    } else {
        ConfirmDialogPayload {
            title: format!("Close {tab_count} tabs?"),
            message: format!(
                "You are about to close {tab_count} open tabs in this window. Are you sure you want to continue?"
            ),
            badge: format!("{tab_count} tabs"),
            confirm_label: "Close Tabs".to_string(),
            cancel_label: "Cancel".to_string(),
            is_app_quit: false,
        }
    }
}

pub(crate) fn hide_confirm_dialog_now(app: &AppHandle, win_id: &str) {
    let was_visible = {
        let mut map = confirm_dialog_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        let prev = st.visible;
        st.visible = false;
        st.payload = None;
        st.is_app_quit = false;
        prev
    };
    if was_visible {
        if let Some(pop) = app.get_webview(&win_wv_label(win_id, "confirm-dialog")) {
            hide_webview_cached(&pop);
        }
    }
}

pub(crate) fn get_confirm_dialog_payload(win_id: &str) -> Option<ConfirmDialogPayload> {
    confirm_dialog_map()
        .lock()
        .unwrap()
        .get(win_id)
        .filter(|st| st.visible)
        .and_then(|st| st.payload.clone())
}

fn position_confirm_dialog(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    animate: bool,
) -> Option<tauri::Webview> {
    let window = app.get_window(win_id)?;
    let phys = window.inner_size().ok()?;
    let scale = window.scale_factor().unwrap_or(1.0);
    let logical: LogicalSize<f64> = phys.to_logical(scale);
    let win_w = logical.width.max(420.0);
    let win_h = logical.height.max(280.0);
    let top_h = top_chrome_height(state);

    let pop_w = 352.0_f64.min((win_w - 32.0).max(280.0));
    let pop_h = 166.0_f64.min((win_h - top_h - 24.0).max(140.0));
    let x = ((win_w - pop_w) * 0.5).max(16.0);
    let avail_h = (win_h - top_h - pop_h).max(24.0);
    let y = top_h + (avail_h * 0.34).clamp(18.0, 130.0);

    let wv = ensure_popover_webview(
        app,
        state,
        win_id,
        "confirm-dialog",
        "confirm-dialog.html",
        x,
        y,
        pop_w,
        pop_h,
        14.0,
        0.16,
        None,
        true,
    )?;
    set_webview_frame(&wv, x, y, pop_w, pop_h);
    crate::native::bring_webview_to_front(&wv);
    if animate {
        crate::native::animate_webview_layer(&wv, 0.0, -6.0, 0.13);
    }
    Some(wv)
}

pub(crate) fn reposition_confirm_dialog_if_visible(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
) {
    let is_vis = confirm_dialog_map()
        .lock()
        .unwrap()
        .get(win_id)
        .is_some_and(|st| st.visible);
    if is_vis {
        position_confirm_dialog(app, state, win_id, false);
    }
}

pub(crate) fn show_close_tabs_confirm_dialog(
    app: &AppHandle,
    state: &AppState,
    preferred_win_id: Option<&str>,
    tab_count: usize,
    window_count: usize,
    is_app_quit: bool,
) -> bool {
    let target_wid = preferred_win_id
        .filter(|wid| app.get_window(wid).is_some())
        .map(|s| s.to_string())
        .or_else(|| {
            let focused = state.focused_window_id();
            if app.get_window(&focused).is_some() {
                Some(focused)
            } else {
                None
            }
        })
        .or_else(|| {
            state
                .all_window_ids()
                .into_iter()
                .find(|wid| app.get_window(wid).is_some())
        });
    let Some(win_id) = target_wid else {
        return false;
    };

    if let Some(win) = app.get_window(&win_id) {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }

    hide_menu_popover_now(app, &win_id);
    hide_tab_popover_now(app, &win_id);
    hide_tab_hover_card_now(app, &win_id);
    hide_omnibox_popover_now(app, &win_id);
    hide_tab_search_popover_now(app, &win_id);
    hide_site_info_popover_now(app, &win_id);
    hide_bookmark_popover_now(app, &win_id);
    hide_permission_popover_now(app, &win_id);
    hide_pdf_tools_popover_now(app, &win_id);

    let payload = build_confirm_dialog_payload(tab_count, window_count, is_app_quit);
    let was_visible = {
        let mut map = confirm_dialog_map().lock().unwrap();
        let st = map.entry(win_id.clone()).or_default();
        let prev = st.visible;
        st.visible = true;
        st.payload = Some(payload.clone());
        st.is_app_quit = is_app_quit;
        prev
    };

    let Some(wv) = position_confirm_dialog(app, state, &win_id, !was_visible) else {
        hide_confirm_dialog_now(app, &win_id);
        return false;
    };
    let _ = app.emit_to(win_wv_label(&win_id, "confirm-dialog"), "confirm-dialog-data", payload);
    let _ = wv.set_focus();
    true
}

pub(crate) fn resolve_confirm_dialog(
    app: &AppHandle,
    state: &Arc<AppState>,
    win_id: &str,
    confirmed: bool,
) {
    let was_app_quit = {
        let mut map = confirm_dialog_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        let quit = st.is_app_quit;
        st.visible = false;
        st.payload = None;
        st.is_app_quit = false;
        quit
    };
    if let Some(pop) = app.get_webview(&win_wv_label(win_id, "confirm-dialog")) {
        hide_webview_cached(&pop);
    }
    if !confirmed {
        return;
    }
    if was_app_quit {
        if state.inner.read().unwrap().window(win_id).is_some() {
            state.persist_session_for_window(win_id);
        }
        #[cfg(target_os = "macos")]
        set_suppress_auto_exit_on_last_window_close(false);
        set_bypass_quit_confirm(true);
        app.exit(0);
    } else {
        mark_bypass_window_close_confirm(win_id);
        if let Some(win) = app.get_window(win_id) {
            if win.close().is_err() {
                crate::window_ops::cleanup_closing_browser_window(app, state, win_id);
                let _ = win.destroy();
            }
        }
    }
}

// ── Tab-Anchored Site Permission Prompt Popover ──────────────────────────────

#[derive(Debug, Clone, Copy)]
pub(crate) struct TabAnchorRect {
    pub(crate) x: f64,
    pub(crate) width: f64,
}

/// Per-window map of `tab_id -> (left_x, width)` reported by `browser-bar.js`.
pub(crate) fn tab_anchor_map() -> &'static std::sync::Mutex<HashMap<String, HashMap<String, TabAnchorRect>>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<HashMap<String, HashMap<String, TabAnchorRect>>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

pub(crate) fn update_tab_anchors_for_window(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    anchors: Vec<(String, f64, f64)>,
) {
    {
        let mut map = tab_anchor_map().lock().unwrap();
        let entry = map.entry(win_id.to_string()).or_default();
        entry.clear();
        for (tid, x, w) in anchors {
            if !tid.is_empty() && x.is_finite() && w.is_finite() && w > 0.0 {
                entry.insert(tid, TabAnchorRect { x, width: w });
            }
        }
    }
    reposition_permission_popover_if_visible(app, state, win_id);
}

pub(crate) fn compute_tab_anchored_popover_x(
    tab_x: f64,
    tab_w: f64,
    pop_w: f64,
    win_w: f64,
) -> (f64, f64) {
    let min_x = 8.0_f64;
    let max_x = (win_w - pop_w - 8.0).max(min_x);
    let raw_x = if tab_w > pop_w + 48.0 {
        // Wide active tab: align left edge under the tab's favicon/URL start
        tab_x
    } else {
        // Compact/medium tab: center directly underneath the tab
        tab_x + tab_w * 0.5 - pop_w * 0.5
    };
    let x = raw_x.clamp(min_x, max_x);
    let tab_center = tab_x + tab_w * 0.5;
    let pointer_x = (tab_center - x).clamp(22.0, (pop_w - 22.0).max(22.0));
    (x, pointer_x)
}

#[derive(Default)]
pub(crate) struct PermissionPopoverState {
    pub(crate) visible: bool,
    pub(crate) tab_id: Option<String>,
    pub(crate) anchor_x: f64,
    pub(crate) anchor_w: f64,
    pub(crate) content_height: Option<f64>,
    pub(crate) pending_request_id: Option<String>,
    pub(crate) pending_payload: Option<serde_json::Value>,
    pub(crate) pending_responder: Option<Box<dyn FnOnce(bool, bool) + Send + 'static>>,
}

pub(crate) fn permission_popover_map() -> &'static std::sync::Mutex<HashMap<String, PermissionPopoverState>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<HashMap<String, PermissionPopoverState>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

fn resolve_tab_anchor(
    state: &AppState,
    win_id: &str,
    tab_id: Option<&str>,
    win_w: f64,
    pop_w: f64,
) -> (f64, f64) {
    let map = tab_anchor_map().lock().unwrap();
    if let Some(win_anchors) = map.get(win_id) {
        if let Some(tid) = tab_id {
            if let Some(rect) = win_anchors.get(tid) {
                return (rect.x, rect.width);
            }
        }
        let active_id = state
            .inner
            .read()
            .unwrap()
            .window(win_id)
            .and_then(|w| w.active_tab_id.clone());
        if let Some(aid) = active_id {
            if let Some(rect) = win_anchors.get(&aid) {
                return (rect.x, rect.width);
            }
        }
        if let Some(rect) = win_anchors.values().next() {
            return (rect.x, rect.width);
        }
    }
    (((win_w - pop_w) * 0.5).max(8.0), pop_w)
}

pub(crate) fn hide_permission_popover_now(app: &AppHandle, win_id: &str) {
    let (was_visible, responder) = {
        let mut map = permission_popover_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        let prev = st.visible;
        st.visible = false;
        st.tab_id = None;
        st.pending_request_id = None;
        st.pending_payload = None;
        (prev, st.pending_responder.take())
    };
    if was_visible {
        if let Some(pop) = app.get_webview(&win_wv_label(win_id, "permission-popover")) {
            hide_webview_cached(&pop);
        }
    }
    if let Some(cb) = responder {
        cb(false, false);
    }
}

pub(crate) fn hide_permission_popover_if_tab_hidden(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
) {
    let tab_opt = {
        let map = permission_popover_map().lock().unwrap();
        map.get(win_id)
            .filter(|s| s.visible)
            .and_then(|s| s.tab_id.clone())
    };
    let Some(tid) = tab_opt else {
        return;
    };
    let still_visible = {
        let guard = state.inner.read().unwrap();
        guard
            .window(win_id)
            .map(|w| w.visible_tab_ids().iter().any(|id| id == &tid))
            .unwrap_or(false)
    };
    if !still_visible {
        hide_permission_popover_now(app, win_id);
    }
}

fn position_permission_popover(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
    tab_x: f64,
    tab_w: f64,
    animate: bool,
) -> Option<(tauri::Webview, f64)> {
    let window = app.get_window(win_id)?;
    let phys = window.inner_size().ok()?;
    let scale = window.scale_factor().unwrap_or(1.0);
    let logical: LogicalSize<f64> = phys.to_logical(scale);
    let win_w = logical.width.max(480.0);
    let win_h = logical.height.max(360.0);

    let desired_h = {
        let map = permission_popover_map().lock().unwrap();
        map.get(win_id)
            .and_then(|s| s.content_height)
            .unwrap_or(156.0)
    };
    let pop_w = 316.0_f64.min((win_w - 16.0).max(264.0));
    let pop_h = desired_h.clamp(112.0, (win_h - TOP_BAR_H - 20.0).max(150.0));
    let (x, pointer_x) = compute_tab_anchored_popover_x(tab_x, tab_w, pop_w, win_w);
    let y = TOP_BAR_H + 6.0;

    let label = win_wv_label(win_id, "permission-popover");
    let wv = if let Some(existing) = app.get_webview(&label) {
        existing
    } else {
        let is_private = state.is_window_private(win_id);
        let is_light = resolve_effective_is_light(&state.inner.read().unwrap().browser_settings.theme);
        let (_, _, popover_bg) = theme_colors(is_private, is_light);
        let init = build_chrome_init_script(win_id, is_private, is_light);
        let created = window
            .add_child(
                WebviewBuilder::new(&label, WebviewUrl::App("permission-popover.html".into()))
                    .background_color(popover_bg)
                    .initialization_script(&init),
                LogicalPosition::new(x, y),
                LogicalSize::new(pop_w, pop_h),
            )
            .ok()?;
        crate::native::style_webview_card(&created, 10.0, 0.18);
        created
    };

    set_webview_frame(&wv, x, y, pop_w, pop_h);
    crate::native::bring_webview_to_front(&wv);
    if animate {
        crate::native::animate_webview_layer(&wv, 0.0, -6.0, 0.13);
    }
    Some((wv, pointer_x))
}

pub(crate) fn show_permission_popover(
    app: &AppHandle,
    state: &AppState,
    req: crate::native::SitePermissionPromptRequest,
    responder: Box<dyn FnOnce(bool, bool) + Send + 'static>,
) {
    let win_id = req
        .tab_id
        .as_deref()
        .and_then(|tid| state.inner.read().unwrap().window_id_for_tab(tid))
        .unwrap_or_else(|| state.focused_window_id());

    hide_menu_popover_now(app, &win_id);
    hide_tab_popover_now(app, &win_id);
    hide_tab_hover_card_now(app, &win_id);
    hide_omnibox_popover_now(app, &win_id);
    hide_download_toast_now(app, &win_id);
    hide_tab_search_popover_now(app, &win_id);
    hide_bookmark_popover_now(app, &win_id);
    hide_site_info_popover_now(app, &win_id);

    let win_w = app
        .get_window(&win_id)
        .and_then(|w| {
            let phys = w.inner_size().ok()?;
            let scale = w.scale_factor().unwrap_or(1.0);
            let logical: LogicalSize<f64> = phys.to_logical(scale);
            Some(logical.width.max(480.0))
        })
        .unwrap_or(1100.0);
    let pop_w = 316.0_f64.min((win_w - 16.0).max(264.0));
    let (tab_x, tab_w) = resolve_tab_anchor(state, &win_id, req.tab_id.as_deref(), win_w, pop_w);
    let (_, pointer_x) = compute_tab_anchored_popover_x(tab_x, tab_w, pop_w, win_w);
    let is_private = state.is_window_private(&win_id);
    let (tab_favicon, tab_url) = {
        let guard = state.inner.read().unwrap();
        let tab_opt = req
            .tab_id
            .as_deref()
            .and_then(|tid| guard.tab_by_id(tid))
            .or_else(|| guard.window(&win_id).and_then(|w| w.active_tab()));
        (
            tab_opt.and_then(|t| t.favicon.clone()),
            tab_opt.map(|t| t.url.clone()).unwrap_or_default(),
        )
    };

    let payload = json!({
        "requestId": req.request_id,
        "origin": req.origin,
        "host": req.host,
        "url": tab_url,
        "favicon": tab_favicon,
        "permissionKey": req.permission_key,
        "permissionLabel": req.permission_label,
        "isPrivate": is_private,
        "pointerX": pointer_x,
    });

    let (was_visible, prev_responder) = {
        let mut map = permission_popover_map().lock().unwrap();
        let st = map.entry(win_id.clone()).or_default();
        let prev_vis = st.visible;
        let prev_cb = st.pending_responder.take();
        st.visible = true;
        st.tab_id = req.tab_id.clone();
        st.anchor_x = tab_x;
        st.anchor_w = tab_w;
        st.pending_request_id = Some(req.request_id.clone());
        st.pending_payload = Some(payload.clone());
        st.pending_responder = Some(responder);
        (prev_vis, prev_cb)
    };
    if let Some(cb) = prev_responder {
        cb(false, false);
    }

    if let Some((wv, _)) = position_permission_popover(app, state, &win_id, tab_x, tab_w, !was_visible) {
        let _ = wv.set_focus();
        let _ = app.emit_to(
            win_wv_label(&win_id, "permission-popover"),
            "permission-prompt-open",
            payload,
        );
    } else {
        hide_permission_popover_now(app, &win_id);
    }
}

pub(crate) fn get_pending_permission_prompt(win_id: &str) -> Option<serde_json::Value> {
    let map = permission_popover_map().lock().unwrap();
    map.get(win_id)
        .filter(|s| s.visible)
        .and_then(|s| s.pending_payload.clone())
}

pub(crate) fn resolve_permission_popover(
    app: &AppHandle,
    win_id: &str,
    request_id: &str,
    allowed: bool,
    remember: bool,
) {
    let responder = {
        let mut map = permission_popover_map().lock().unwrap();
        let Some(st) = map.get_mut(win_id) else {
            return;
        };
        if let Some(ref cur_id) = st.pending_request_id {
            if !request_id.is_empty() && cur_id != request_id {
                return;
            }
        }
        st.visible = false;
        st.tab_id = None;
        st.pending_request_id = None;
        st.pending_payload = None;
        st.pending_responder.take()
    };
    if let Some(pop) = app.get_webview(&win_wv_label(win_id, "permission-popover")) {
        hide_webview_cached(&pop);
    }
    if let Some(cb) = responder {
        cb(allowed, remember);
    }
}

pub(crate) fn resize_permission_popover_to_height(
    app: &AppHandle,
    win_id: &str,
    content_height: f64,
) {
    let anchor_opt = {
        let mut map = permission_popover_map().lock().unwrap();
        let Some(st) = map.get_mut(win_id) else {
            return;
        };
        if !st.visible {
            return;
        }
        st.content_height = Some(content_height);
        Some((st.anchor_x, st.anchor_w))
    };
    let Some((tab_x, tab_w)) = anchor_opt else {
        return;
    };
    let Some(window) = app.get_window(win_id) else {
        return;
    };
    let Ok(phys) = window.inner_size() else {
        return;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let logical: LogicalSize<f64> = phys.to_logical(scale);
    let win_w = logical.width.max(480.0);
    let win_h = logical.height.max(360.0);

    let pop_w = 316.0_f64.min((win_w - 16.0).max(264.0));
    let pop_h = content_height.clamp(112.0, (win_h - TOP_BAR_H - 20.0).max(150.0));
    let (x, _) = compute_tab_anchored_popover_x(tab_x, tab_w, pop_w, win_w);
    let y = TOP_BAR_H + 6.0;

    if let Some(pop) = app.get_webview(&win_wv_label(win_id, "permission-popover")) {
        set_webview_frame(&pop, x, y, pop_w, pop_h);
    }
}

pub(crate) fn reposition_permission_popover_if_visible(
    app: &AppHandle,
    state: &AppState,
    win_id: &str,
) {
    let tab_opt = {
        let map = permission_popover_map().lock().unwrap();
        let Some(st) = map.get(win_id) else {
            return;
        };
        if !st.visible {
            return;
        }
        Some(st.tab_id.clone())
    };
    let Some(tab_id) = tab_opt else {
        return;
    };
    let Some(window) = app.get_window(win_id) else {
        return;
    };
    let Ok(phys) = window.inner_size() else {
        return;
    };
    let scale = window.scale_factor().unwrap_or(1.0);
    let logical: LogicalSize<f64> = phys.to_logical(scale);
    let win_w = logical.width.max(480.0);
    let pop_w = 316.0_f64.min((win_w - 16.0).max(264.0));
    let (tab_x, tab_w) = resolve_tab_anchor(state, win_id, tab_id.as_deref(), win_w, pop_w);
    {
        let mut map = permission_popover_map().lock().unwrap();
        if let Some(st) = map.get_mut(win_id) {
            st.anchor_x = tab_x;
            st.anchor_w = tab_w;
        }
    }
    if let Some((_, pointer_x)) = position_permission_popover(app, state, win_id, tab_x, tab_w, false) {
        let _ = app.emit_to(
            win_wv_label(win_id, "permission-popover"),
            "permission-prompt-anchor",
            json!({ "pointerX": pointer_x }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{AppState, BrowserTab, WindowTabState};
    use std::collections::HashSet;

    #[test]
    fn tab_search_respects_privacy_boundary() {
        let dir = std::env::temp_dir().join(format!("wb-tabsearch-{}", uuid::Uuid::new_v4()));
        let state = AppState::new(dir.clone());
        let priv_win_id = {
            let mut guard = state.inner.write().unwrap();
            let wid = guard.allocate_window_id();
            let tid = guard.allocate_tab_id();
            guard.insert_window(WindowTabState {
                id: wid.clone(),
                is_private: true,
                persist_session: false,
                tabs: vec![BrowserTab::for_url(tid.clone(), "https://private.example/")],
                active_tab_id: Some(tid),
                split_groups: Vec::new(),
                created_tab_webviews: HashSet::new(),
                tab_lru: Vec::new(),
                closed_tabs: Vec::new(),
                window_focused: false,
            });
            wid
        };

        let normal = build_tab_search_payload(&state, "main");
        let normal_tabs = normal["openTabs"].as_array().unwrap();
        assert!(normal_tabs.iter().all(|t| t["windowId"] == "main"));
        assert!(!normal.to_string().contains("private.example"));

        let private = build_tab_search_payload(&state, &priv_win_id);
        let private_tabs = private["openTabs"].as_array().unwrap();
        assert!(!private_tabs.is_empty());
        assert!(private_tabs.iter().all(|t| t["windowId"] == priv_win_id));
        assert!(!private.to_string().contains("\"tab-1\""));
        assert_eq!(private["windowCount"], 1);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn hover_region_covers_trigger_bridge_and_popover_but_rejects_outside() {
        let trigger = (100.0, 0.0, 140.0, 40.0);
        let popover = (100.0, 36.0, 248.0, 122.0);
        // Inside trigger pill
        assert!(is_point_in_hover_region(150.0, 20.0, trigger, popover));
        // Diagonal corridor between trigger and popover
        assert!(is_point_in_hover_region(240.0, 34.0, trigger, popover));
        // Inside popover action buttons
        assert!(is_point_in_hover_region(220.0, 130.0, trigger, popover));
        // Outside left / right / below
        assert!(!is_point_in_hover_region(40.0, 80.0, trigger, popover));
        assert!(!is_point_in_hover_region(370.0, 80.0, trigger, popover));
        assert!(!is_point_in_hover_region(200.0, 180.0, trigger, popover));
    }

    #[test]
    fn confirm_dialog_payload_formats_window_and_quit_copy() {
        let close = build_confirm_dialog_payload(5, 1, false);
        assert_eq!(close.title, "Close 5 tabs?");
        assert_eq!(close.badge, "5 tabs");
        assert_eq!(close.confirm_label, "Close Tabs");
        assert!(!close.is_app_quit);

        let quit_multi = build_confirm_dialog_payload(7, 2, true);
        assert_eq!(quit_multi.title, "Quit Navigator?");
        assert_eq!(quit_multi.badge, "7 tabs · 2 windows");
        assert_eq!(quit_multi.confirm_label, "Quit Navigator");
        assert!(quit_multi.message.contains("across 2 windows"));
        assert!(quit_multi.is_app_quit);
    }

    #[test]
    fn tab_anchored_permission_popover_tracks_narrow_wide_and_edge_tabs() {
        // Medium tab in the middle: centers under the tab
        let (x, px) = compute_tab_anchored_popover_x(500.0, 140.0, 316.0, 1280.0);
        assert!((x - 412.0).abs() < 0.5, "expected centered x=412, got {x}");
        assert!((px - 158.0).abs() < 0.5, "pointer should point to center of popover");

        // Tab near right edge: clamps cleanly inside window while pointer shifts toward right tab
        let (x_r, px_r) = compute_tab_anchored_popover_x(1080.0, 140.0, 316.0, 1280.0);
        assert!((x_r - 956.0).abs() < 0.5, "expected right-clamped x=956, got {x_r}");
        assert!(px_r > 180.0 && px_r <= 294.0, "pointer should track tab center near right edge, got {px_r}");

        // Wide active tab: left-aligns under the tab's leading edge (favicon/URL)
        let (x_w, _) = compute_tab_anchored_popover_x(140.0, 620.0, 316.0, 1280.0);
        assert!((x_w - 140.0).abs() < 0.5, "wide tab should left-align under favicon/URL");
    }
}
