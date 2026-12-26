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
    hide_omnibox_popover_now(app, win_id);
    hide_download_toast_now(app, win_id);
    hide_tab_search_popover_now(app, win_id);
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
    let y = top_h + 8.0;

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
        let app_c = app.clone();
        let state_c = state.clone();
        tauri::async_runtime::spawn(async move {
            let _ = eval_tab_dispatch(&app_c, &state_c, &tid, json!({ "type": "FIND_CLEAR" }), false).await;
        });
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

pub(crate) fn last_visible_tab_map() -> &'static std::sync::Mutex<HashMap<String, Option<String>>> {
    static MAP: std::sync::OnceLock<std::sync::Mutex<HashMap<String, Option<String>>>> =
        std::sync::OnceLock::new();
    MAP.get_or_init(|| std::sync::Mutex::new(HashMap::new()))
}

pub(crate) struct TabPopoverState {
    pub(crate) visible: bool,
    pub(crate) anchor_x: f64,
    pub(crate) home_hovered: bool,
    pub(crate) popover_hovered: bool,
    pub(crate) hide_gen: u64,
}

impl Default for TabPopoverState {
    fn default() -> Self {
        Self {
            visible: false,
            anchor_x: 80.0,
            home_hovered: false,
            popover_hovered: false,
            hide_gen: 0,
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

    let should_animate = {
        let mut map = tab_popover_map().lock().unwrap();
        let st = map.entry(win_id.to_string()).or_default();
        let was_visible = st.visible;
        st.visible = true;
        st.anchor_x = anchor_x;
        st.hide_gen = st.hide_gen.wrapping_add(1);
        animate && !was_visible
    };

    hide_menu_popover_now(app, win_id);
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
                "sleeping": tab.sleeping,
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

    json!({
        "currentWindowId": current_win_id,
        "windowCount": window_count,
        "openTabs": open_tabs,
        "closedTabs": closed_tabs,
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

    let pop_w = 488.0_f64.min((win_w - 32.0).max(300.0));
    let pop_h = 420.0_f64.min((win_h - top_h - 32.0).max(200.0));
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
    hide_omnibox_popover_now(app, win_id);
    hide_download_toast_now(app, win_id);
    hide_tab_search_popover_now(app, win_id);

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

pub(crate) fn cleanup_window_overlay_states(win_id: &str) {
    menu_popover_map().lock().unwrap().remove(win_id);
    find_bar_map().lock().unwrap().remove(win_id);
    omnibox_popover_map().lock().unwrap().remove(win_id);
    tab_popover_map().lock().unwrap().remove(win_id);
    download_toast_map().lock().unwrap().remove(win_id);
    tab_search_map().lock().unwrap().remove(win_id);
    site_info_popover_map().lock().unwrap().remove(win_id);
    last_visible_tab_map().lock().unwrap().remove(win_id);
    for base in [
        "browser-bar",
        "browser-home",
        "tab-popover",
        "menu-popover",
        "omnibox-popover",
        "find-bar",
        "download-toast",
        "tab-search",
        "site-info-popover",
        "browser-history",
        "browser-bookmarks",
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
}
