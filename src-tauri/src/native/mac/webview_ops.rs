use super::*;

pub fn prewarm_webkit_networking_native() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    PREWARM_WEBVIEW.with(|cell| {
        if cell.borrow().is_some() {
            return;
        }
        unsafe {
            let config = WKWebViewConfiguration::new(mtm);
            let ua_app_name = NSString::from_str(safari_application_name_for_ua());
            config.setApplicationNameForUserAgent(Some(&ua_app_name));
            let store = WKWebsiteDataStore::defaultDataStore(mtm);
            config.setWebsiteDataStore(&store);
            let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(1.0, 1.0));
            let wk = WKWebView::initWithFrame_configuration(
                mtm.alloc::<WKWebView>(),
                frame,
                &config,
            );
            let empty_html = NSString::from_str("");
            let _ = wk.loadHTMLString_baseURL(&empty_html, None);
            *cell.borrow_mut() = Some(wk);
        }
    });
}

pub fn release_prewarm_webkit_webview_native() {
    PREWARM_WEBVIEW.with(|cell| {
        cell.borrow_mut().take();
    });
}

pub(super) static WK_LABELS: OnceLock<Mutex<HashMap<usize, String>>> = OnceLock::new();
static HOOKED_KEY_EQUIV_CLASSES: OnceLock<Mutex<HashMap<usize, usize>>> = OnceLock::new();


pub unsafe fn install_navigation_delegate_on_wk(
    wk: &WKWebView,
    label: &str,
    initial_url: Option<String>,
) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let original = wk.navigationDelegate();
    let delegate = WbWebViewNavigationDelegate::new(mtm, label.to_string(), original, initial_url);
    wk.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    NAV_DELEGATES.with(|map| {
        map.borrow_mut().insert(label.to_string(), delegate);
    });
}

pub unsafe fn install_ui_delegate_on_wk(wk: &WKWebView, label: &str) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let original = wk.UIDelegate();
    let delegate = WbWebViewUIDelegate::new(mtm, label.to_string(), original);
    wk.setUIDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    UI_DELEGATES.with(|map| {
        map.borrow_mut().insert(label.to_string(), delegate);
    });
}

pub fn install_webview_ui_delegate(webview: &tauri::Webview) {
    let label = webview.label().to_string();
    let _ = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        if !wk.is_null() {
            let wk_ref = &*wk;
            install_ui_delegate_on_wk(wk_ref, &label);
            install_context_menu_hook_on_wk(wk_ref, &label);
        }
    });
}

pub fn cleanup_webview_native(webview: &tauri::Webview) {
    let label = webview.label().to_string();
    let _ = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        if !wk.is_null() {
            let wk_ref = &*wk;
            wk_ref.setUIDelegate(None);
            wk_ref.setNavigationDelegate(None);
            if let Some(map) = WK_LABELS.get() {
                map.lock().unwrap().remove(&(wk as usize));
            }
        }
        UI_DELEGATES.with(|map| {
            map.borrow_mut().remove(&label);
        });
        NAV_DELEGATES.with(|map| {
            map.borrow_mut().remove(&label);
        });
        BACK_NAV_GUARD.with(|map| {
            map.borrow_mut().remove(&label);
        });
    });
}

unsafe fn apply_smooth_rendering_prefs_on_main(prefs: &objc2_web_kit::WKPreferences) {
    // Unlock native display refresh rate (120Hz ProMotion) and smooth wheel/keyboard
    // scroll animation in WKWebView, matching Safari's smooth browsing pipeline.
    let Some(wk_prefs_cls) = AnyClass::get(c"WKPreferences") else {
        return;
    };
    let has_features: bool = msg_send![wk_prefs_cls, respondsToSelector: sel!(_features)];
    let has_set_enabled: bool =
        msg_send![prefs, respondsToSelector: sel!(_setEnabled:forFeature:)];
    if !has_features || !has_set_enabled {
        return;
    }
    let features: Option<Retained<NSArray<AnyObject>>> = msg_send![wk_prefs_cls, _features];
    let Some(features) = features else {
        return;
    };
    let key_60fps = NSString::from_str("PreferPageRenderingUpdatesNear60FPSEnabled");
    let key_scroll_anim = NSString::from_str("ScrollAnimatorEnabled");
    let key_kbd_scroll = NSString::from_str("EventHandlerDrivenSmoothKeyboardScrollingEnabled");
    let mut matched = 0u8;
    let count = features.count();
    for i in 0..count {
        let feat = features.objectAtIndex(i);
        let key_opt: Option<Retained<NSString>> = msg_send![&*feat, key];
        let Some(key_ns) = key_opt else {
            continue;
        };
        if key_ns.isEqualToString(&key_60fps) {
            let _: () = msg_send![prefs, _setEnabled: Bool::NO, forFeature: &*feat];
            matched += 1;
        } else if key_ns.isEqualToString(&key_scroll_anim)
            || key_ns.isEqualToString(&key_kbd_scroll)
        {
            let _: () = msg_send![prefs, _setEnabled: Bool::YES, forFeature: &*feat];
            matched += 1;
        }
        if matched == 3 {
            break;
        }
    }
}

pub unsafe fn apply_pip_and_fullscreen_to_config_on_main(
    config: &WKWebViewConfiguration,
    allow_pip_and_fullscreen: bool,
) {
    let prefs = config.preferences();
    apply_smooth_rendering_prefs_on_main(&prefs);
    webkit_private::enable_web_permission_preferences(&prefs);
    prefs.setElementFullscreenEnabled(allow_pip_and_fullscreen);
    if prefs.respondsToSelector(sel!(_setFullScreenEnabled:)) {
        let _: () = msg_send![&*prefs, _setFullScreenEnabled: Bool::new(allow_pip_and_fullscreen)];
    }
    if prefs.respondsToSelector(sel!(_setAllowsPictureInPictureMediaPlayback:)) {
        let _: () = msg_send![
            &*prefs,
            _setAllowsPictureInPictureMediaPlayback: Bool::new(allow_pip_and_fullscreen)
        ];
    } else {
        let pip = NSNumber::numberWithBool(allow_pip_and_fullscreen);
        prefs.setValue_forKey(
            Some(&pip),
            &NSString::from_str("allowsPictureInPictureMediaPlayback"),
        );
    }
    if prefs.respondsToSelector(sel!(_setAllowsInlineMediaPlayback:)) {
        let _: () = msg_send![&*prefs, _setAllowsInlineMediaPlayback: Bool::YES];
    }
    if config.respondsToSelector(sel!(setAllowsAirPlayForMediaPlayback:)) {
        config.setAllowsAirPlayForMediaPlayback(true);
    }
    if config.respondsToSelector(sel!(setMediaTypesRequiringUserActionForPlayback:)) {
        let mask: usize = match autoplay_policy_mode() {
            1 => 1,          // WKAudiovisualMediaTypeAudio (allow muted autoplay)
            2 => usize::MAX, // WKAudiovisualMediaTypeAll (block autoplay)
            _ => 0,          // WKAudiovisualMediaTypeNone (allow autoplay)
        };
        let _: () = msg_send![config, setMediaTypesRequiringUserActionForPlayback: mask];
    }
}

pub fn configure_tab_webview_native(
    webview: &tauri::Webview,
    page_zoom: f64,
    allow_pip_and_fullscreen: bool,
    suspend_hidden: bool,
    allow_back_forward_swipe: bool,
    corner_radius: f64,
    border_alpha: f64,
    initial_url: Option<String>,
) {
    let zoom = page_zoom.clamp(0.50, 3.00);
    let label = webview.label().to_string();
    let _ = webview.with_webview(move |pv| unsafe {
        let ns_view = pv.inner() as *const NSView;
        if !ns_view.is_null() {
            let view_ref = &*ns_view;
            view_ref.setAutoresizingMask(
                NSAutoresizingMaskOptions::ViewWidthSizable
                    | NSAutoresizingMaskOptions::ViewHeightSizable,
            );
            style_ns_view_card_on_main(view_ref, corner_radius, border_alpha);
        }
        let wk = pv.inner() as *const WKWebView;
        if !wk.is_null() {
            let wk_ref = &*wk;
            install_child_webview_key_routing_on_wk(wk_ref);
            let config = wk_ref.configuration();
            apply_pip_and_fullscreen_to_config_on_main(&config, allow_pip_and_fullscreen);
            let prefs = config.preferences();
            // Enable Safari Web Inspector & "Inspect Element" context menu item
            let dev_extras = NSNumber::numberWithBool(true);
            prefs.setValue_forKey(
                Some(&dev_extras),
                &NSString::from_str("developerExtrasEnabled"),
            );
            if wk_ref.respondsToSelector(sel!(setInspectable:)) {
                let _: () = msg_send![wk_ref, setInspectable: Bool::YES];
            }
            // Never use WKInactiveSchedulingPolicy::Suspend on interactive browser tabs:
            // Suspend freezes JS microtasks and live HTTP/2 streaming readers (such as Gemini,
            // ChatGPT, Claude, WebSockets) whenever a tab is backgrounded or occluded.
            // Throttle matches Safari's native background tab behavior.
            prefs.setInactiveSchedulingPolicy(if suspend_hidden {
                WKInactiveSchedulingPolicy::Throttle
            } else {
                WKInactiveSchedulingPolicy::None
            });
            let _: () = msg_send![wk_ref, setPageZoom: zoom];
            let _: () = msg_send![wk_ref, setAllowsMagnification: Bool::YES];
            wk_ref.setAllowsBackForwardNavigationGestures(allow_back_forward_swipe);
            attach_cached_content_blocker_on_main(&config.userContentController());
            install_navigation_delegate_on_wk(wk_ref, &label, initial_url);
            install_ui_delegate_on_wk(wk_ref, &label);
            install_context_menu_hook_on_wk(wk_ref, &label);
            install_drag_drop_hook_on_wk(wk_ref, &label);
        }
    });
}

pub fn set_webview_page_zoom_native(webview: &tauri::Webview, page_zoom: f64) {
    let zoom = page_zoom.clamp(0.50, 3.00);
    let _ = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        if !wk.is_null() {
            let wk_ref = &*wk;
            let _: () = msg_send![wk_ref, setPageZoom: zoom];
        }
    });
}

pub fn open_web_inspector_native(webview: &tauri::Webview) {
    let _ = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        if wk.is_null() {
            return;
        }
        let wk_ref = &*wk;
        let prefs = wk_ref.configuration().preferences();
        let yes = NSNumber::numberWithBool(true);
        prefs.setValue_forKey(Some(&yes), &NSString::from_str("developerExtrasEnabled"));
        if wk_ref.respondsToSelector(sel!(setInspectable:)) {
            let _: () = msg_send![wk_ref, setInspectable: Bool::YES];
        }
        if wk_ref.respondsToSelector(sel!(_inspector)) {
            let inspector: *mut AnyObject = msg_send![wk_ref, _inspector];
            if !inspector.is_null() {
                if msg_send![inspector, respondsToSelector: sel!(show)] {
                    let _: () = msg_send![inspector, show];
                } else if msg_send![inspector, respondsToSelector: sel!(attach)] {
                    let _: () = msg_send![inspector, attach];
                }
            }
        }
    });
}

pub fn apply_webview_browser_settings(
    webview: &tauri::Webview,
    page_zoom: f64,
    allow_pip_and_fullscreen: bool,
    suspend_hidden: bool,
    allow_back_forward_swipe: bool,
) {
    let zoom = page_zoom.clamp(0.50, 3.00);
    let _ = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        if !wk.is_null() {
            let wk_ref = &*wk;
            let config = wk_ref.configuration();
            apply_pip_and_fullscreen_to_config_on_main(&config, allow_pip_and_fullscreen);
            let prefs = config.preferences();
            let in_pip: bool = if wk_ref.respondsToSelector(sel!(_isPictureInPictureActive)) {
                msg_send![wk_ref, _isPictureInPictureActive]
            } else {
                false
            };
            prefs.setInactiveSchedulingPolicy(if in_pip || !suspend_hidden {
                WKInactiveSchedulingPolicy::None
            } else {
                WKInactiveSchedulingPolicy::Throttle
            });
            let _: () = msg_send![wk_ref, setPageZoom: zoom];
            let _: () = msg_send![wk_ref, setAllowsMagnification: Bool::YES];
            wk_ref.setAllowsBackForwardNavigationGestures(allow_back_forward_swipe);
        }
    });
}

unsafe fn menu_matches_key_event(
    menu: *mut AnyObject,
    mods: usize,
    chars_no_mod: &str,
    chars: &str,
) -> bool {
    if menu.is_null() {
        return false;
    }
    const SHIFT_MASK: usize = 1 << 17;
    const MOD_MASK: usize = (1 << 17) | (1 << 18) | (1 << 19) | (1 << 20);
    let count: isize = msg_send![menu, numberOfItems];
    for i in 0..count {
        let item: *mut AnyObject = msg_send![menu, itemAtIndex: i];
        if item.is_null() {
            continue;
        }
        let hidden: Bool = msg_send![item, isHidden];
        if hidden.as_bool() {
            continue;
        }
        let sep: Bool = msg_send![item, isSeparatorItem];
        if sep.as_bool() {
            continue;
        }
        let sub: *mut AnyObject = msg_send![item, submenu];
        if !sub.is_null() && menu_matches_key_event(sub, mods, chars_no_mod, chars) {
            return true;
        }
        let enabled: Bool = msg_send![item, isEnabled];
        if !enabled.as_bool() {
            continue;
        }
        let ke_opt: Option<Retained<NSString>> = msg_send![item, keyEquivalent];
        let Some(ke_ns) = ke_opt else {
            continue;
        };
        let ke = ke_ns.to_string();
        if ke.is_empty() {
            continue;
        }
        let raw_mask: usize = msg_send![item, keyEquivalentModifierMask];
        let mut item_mods = raw_mask & MOD_MASK;
        let has_upper_ascii = ke.bytes().any(|b| b.is_ascii_uppercase());
        if has_upper_ascii {
            item_mods |= SHIFT_MASK;
        }
        let ke_lower = ke.to_ascii_lowercase();
        if mods == item_mods && (chars_no_mod == ke_lower || chars == ke_lower) {
            return true;
        }
    }
    false
}

unsafe fn is_first_responder_within_view(view: *mut AnyObject) -> bool {
    if view.is_null() {
        return false;
    }
    let win: *mut AnyObject = msg_send![view, window];
    if win.is_null() {
        return false;
    }
    let fr: *mut AnyObject = msg_send![win, firstResponder];
    if fr.is_null() {
        return false;
    }
    if fr == view {
        return true;
    }
    let Some(ns_view_cls) = AnyClass::get(c"NSView") else {
        return false;
    };
    let is_view: Bool = msg_send![fr, isKindOfClass: ns_view_cls];
    if !is_view.as_bool() {
        return false;
    }
    let mut cur = fr;
    for _ in 0..32 {
        let sup: *mut AnyObject = msg_send![cur, superview];
        if sup.is_null() {
            return false;
        }
        if sup == view {
            return true;
        }
        cur = sup;
    }
    false
}

unsafe extern "C-unwind" fn wb_perform_key_equivalent(
    this: *mut AnyObject,
    cmd: Sel,
    event: *mut AnyObject,
) -> Bool {
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if this.is_null() || event.is_null() {
            return Bool::NO;
        }
        // Only the focused child WKWebView may handle key equivalents.
        if !is_first_responder_within_view(this) {
            return Bool::NO;
        }
        // Defer to AppKit's mainMenu if a registered menu shortcut matches this event
        // (e.g. Cmd+L, Cmd+T, Cmd+W, Cmd+R, Cmd+C/V/X/A/Z, Cmd+1..9, Cmd+=/-/0, etc.).
        const MOD_MASK: usize = (1 << 17) | (1 << 18) | (1 << 19) | (1 << 20);
        let raw_flags: usize = msg_send![event, modifierFlags];
        let mods = raw_flags & MOD_MASK;
        let chars_no_mod = {
            let s: Option<Retained<NSString>> = msg_send![event, charactersIgnoringModifiers];
            s.map(|ns| ns.to_string().to_ascii_lowercase())
                .unwrap_or_default()
        };
        let chars = {
            let s: Option<Retained<NSString>> = msg_send![event, characters];
            s.map(|ns| ns.to_string().to_ascii_lowercase())
                .unwrap_or_default()
        };
        if mods != 0 {
            if let Some(app_cls) = AnyClass::get(c"NSApplication") {
                let ns_app: *mut AnyObject = msg_send![app_cls, sharedApplication];
                if !ns_app.is_null() {
                    let main_menu: *mut AnyObject = msg_send![ns_app, mainMenu];
                    if menu_matches_key_event(main_menu, mods, &chars_no_mod, &chars) {
                        return Bool::NO;
                    }
                }
            }
        }
        // Forward non-menu key equivalents (Cmd+Left/Right, Cmd+Backspace, Ctrl+A/E,
        // Option+Left/Right, web-app Cmd+K, function/arrow keys) to WKWebView's
        // superclass implementation instead of wry's blanket `Bool::NO`.
        let cls = objc2::ffi::object_getClass(this.cast());
        let super_imp = HOOKED_KEY_EQUIV_CLASSES
            .get()
            .and_then(|m| m.lock().unwrap().get(&(cls as usize)).copied())
            .unwrap_or(0);
        if super_imp != 0 {
            let f: unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> Bool =
                std::mem::transmute(super_imp);
            return f(this, cmd, event);
        }
        Bool::NO
    }));
    res.unwrap_or(Bool::NO)
}

pub unsafe fn install_child_webview_key_routing_on_wk(wk: &WKWebView) {
    let obj_ptr = (wk as *const WKWebView as *mut WKWebView).cast();
    let cls = objc2::ffi::object_getClass(obj_ptr);
    if cls.is_null() {
        return;
    }
    let cls_key = cls as usize;
    let hooked = HOOKED_KEY_EQUIV_CLASSES.get_or_init(|| Mutex::new(HashMap::new()));
    if hooked.lock().unwrap().contains_key(&cls_key) {
        return;
    }
    let super_cls = objc2::ffi::class_getSuperclass(cls);
    if super_cls.is_null() {
        return;
    }
    let sel_pke = sel!(performKeyEquivalent:);
    let super_method = objc2::ffi::class_getInstanceMethod(super_cls, sel_pke);
    if super_method.is_null() {
        return;
    }
    let super_imp = objc2::ffi::method_getImplementation(super_method);
    let super_addr = super_imp.map(|f| f as usize).unwrap_or(0);
    if super_addr == 0 {
        return;
    }
    let method = objc2::ffi::class_getInstanceMethod(cls.cast(), sel_pke);
    if method.is_null() {
        return;
    }
    let types = objc2::ffi::method_getTypeEncoding(method);
    let new_imp: Imp = std::mem::transmute(
        wb_perform_key_equivalent
            as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> Bool,
    );
    let added = objc2::ffi::class_addMethod(
        cls as *mut AnyClass as *mut _,
        sel_pke,
        new_imp,
        types,
    );
    if !added.as_bool() {
        let _ = objc2::ffi::method_setImplementation(method as *mut _, new_imp);
    }
    hooked.lock().unwrap().insert(cls_key, super_addr);
}

pub fn configure_child_webview_autoresizing(
    webview: &tauri::Webview,
    mode: ChildWebviewResizeMode,
) {
    let _ = webview.with_webview(move |pv| unsafe {
        let ns_view = pv.inner() as *const NSView;
        if ns_view.is_null() {
            return;
        }
        let wk = pv.inner() as *const WKWebView;
        if !wk.is_null() {
            install_child_webview_key_routing_on_wk(&*wk);
        }
        let view_ref = &*ns_view;
        let mask = match mode {
            ChildWebviewResizeMode::TopBar => {
                NSAutoresizingMaskOptions::ViewWidthSizable
                    | NSAutoresizingMaskOptions::ViewMinYMargin
            }
            ChildWebviewResizeMode::ContentFill => {
                NSAutoresizingMaskOptions::ViewWidthSizable
                    | NSAutoresizingMaskOptions::ViewHeightSizable
            }
            ChildWebviewResizeMode::Manual => NSAutoresizingMaskOptions::empty(),
        };
        view_ref.setAutoresizingMask(mask);
    });
}

pub fn stop_loading_webview_native(webview: &tauri::Webview) {
    let _ = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        if !wk.is_null() {
            (&*wk).stopLoading();
        }
    });
}

#[derive(Default, Clone)]
struct BackNavGuardState {
    last_back_from: String,
    last_back_target: String,
    last_back_at: Option<std::time::Instant>,
    last_forward_at: Option<std::time::Instant>,
    last_escape_at: Option<std::time::Instant>,
}

thread_local! {
    static BACK_NAV_GUARD: RefCell<HashMap<String, BackNavGuardState>> =
        RefCell::new(HashMap::new());
}

pub(crate) fn strip_url_fragment(raw: &str) -> &str {
    raw.split('#').next().unwrap_or(raw)
}

pub(crate) fn pick_escape_back_index(
    current_url: &str,
    back_urls: &[String],
    skip_url: Option<&str>,
) -> Option<usize> {
    let cur_base = strip_url_fragment(current_url);
    let skip_base = skip_url.map(strip_url_fragment);
    for (idx, u) in back_urls.iter().enumerate().rev() {
        let base = strip_url_fragment(u);
        if base.is_empty() || base == cur_base {
            continue;
        }
        if let Some(sb) = skip_base {
            if sb != cur_base && base == sb {
                continue;
            }
        }
        return Some(idx);
    }
    None
}

unsafe fn read_back_list_urls_on_main(wk_ref: &WKWebView) -> (Vec<String>, *mut AnyObject) {
    let bf_list: *mut AnyObject = msg_send![wk_ref, backForwardList];
    if bf_list.is_null() {
        return (Vec::new(), std::ptr::null_mut());
    }
    let back_arr: *mut AnyObject = msg_send![bf_list, backList];
    if back_arr.is_null() {
        return (Vec::new(), std::ptr::null_mut());
    }
    let count: usize = msg_send![back_arr, count];
    let mut urls = Vec::with_capacity(count);
    for i in 0..count {
        let item: *mut AnyObject = msg_send![back_arr, objectAtIndex: i];
        let u_str = if !item.is_null() {
            let url_opt: Option<Retained<NSURL>> = msg_send![item, URL];
            url_opt
                .and_then(|u| u.absoluteString())
                .map(|s| s.to_string())
                .unwrap_or_default()
        } else {
            String::new()
        };
        urls.push(u_str);
    }
    (urls, back_arr)
}

unsafe fn escape_back_trap_on_wk(
    wk_ref: &WKWebView,
    current_url: &str,
    skip_url: Option<&str>,
) -> bool {
    let (back_urls, back_arr) = read_back_list_urls_on_main(wk_ref);
    if back_arr.is_null() || back_urls.is_empty() {
        return false;
    }
    if let Some(idx) = pick_escape_back_index(current_url, &back_urls, skip_url) {
        let item: *mut AnyObject = msg_send![back_arr, objectAtIndex: idx];
        if !item.is_null() {
            let _: *mut AnyObject = msg_send![wk_ref, goToBackForwardListItem: item];
            return true;
        }
    }
    // No earlier different-document entry exists (e.g. a hash-trapping SPA like
    // Speedometer 3.1 was opened as the very first page in this tab). Reload the
    // oldest non-matching URL cleanly so the trapped JS state resets.
    if let Some(oldest) = back_urls.first() {
        if !oldest.is_empty() && oldest != current_url {
            if let Some(ns_url) = NSURL::URLWithString(&NSString::from_str(oldest)) {
                let req = NSURLRequest::requestWithURL(&ns_url);
                let _ = wk_ref.loadRequest(&req);
                return true;
            }
        }
    }
    false
}

pub fn go_back_webview_native(webview: &tauri::Webview) {
    let label = webview.label().to_string();
    let _ = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        if wk.is_null() {
            return;
        }
        let wk_ref = &*wk;
        if wk_ref.isLoading() {
            wk_ref.stopLoading();
        }
        if !wk_ref.canGoBack() {
            return;
        }
        let current_url = wk_ref
            .URL()
            .and_then(|u| u.absoluteString())
            .map(|s| s.to_string())
            .unwrap_or_default();
        let (back_urls, _) = read_back_list_urls_on_main(wk_ref);
        let immediate_target = back_urls.last().cloned().unwrap_or_default();

        let now = std::time::Instant::now();
        let prev_trap_target: Option<String> = BACK_NAV_GUARD.with(|map| {
            let guard = map.borrow();
            guard.get(&label).and_then(|st| {
                let recent = st
                    .last_back_at
                    .is_some_and(|t| now.duration_since(t) <= std::time::Duration::from_millis(3500));
                if recent && !current_url.is_empty() && st.last_back_from == current_url {
                    Some(st.last_back_target.clone())
                } else {
                    None
                }
            })
        });

        if let Some(skip) = prev_trap_target {
            if escape_back_trap_on_wk(wk_ref, &current_url, Some(skip.as_str())) {
                BACK_NAV_GUARD.with(|map| {
                    let mut m = map.borrow_mut();
                    let st = m.entry(label.clone()).or_default();
                    st.last_back_from.clear();
                    st.last_back_target.clear();
                    st.last_back_at = None;
                    st.last_escape_at = Some(now);
                });
                return;
            }
        }

        BACK_NAV_GUARD.with(|map| {
            let mut m = map.borrow_mut();
            let st = m.entry(label.clone()).or_default();
            st.last_back_from = current_url;
            st.last_back_target = immediate_target;
            st.last_back_at = Some(now);
        });
        let _ = wk_ref.goBack();
        notify_nav_history_state(&label, wk_ref.canGoBack(), wk_ref.canGoForward());
    });
}

pub fn escape_back_trap_webview_native(
    webview: &tauri::Webview,
    trapped_url: String,
    via_url: Option<String>,
) {
    let label = webview.label().to_string();
    let _ = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        if wk.is_null() {
            return;
        }
        let wk_ref = &*wk;
        if !wk_ref.canGoBack() {
            return;
        }
        let now = std::time::Instant::now();
        let should_skip = BACK_NAV_GUARD.with(|map| {
            let m = map.borrow();
            m.get(&label).is_some_and(|st| {
                st.last_escape_at
                    .is_some_and(|t| now.duration_since(t) < std::time::Duration::from_millis(650))
                    || st.last_forward_at.is_some_and(|t| {
                        now.duration_since(t) < std::time::Duration::from_millis(1200)
                    })
            })
        });
        if should_skip {
            return;
        }
        let current_url = wk_ref
            .URL()
            .and_then(|u| u.absoluteString())
            .map(|s| s.to_string())
            .unwrap_or(trapped_url);
        if escape_back_trap_on_wk(wk_ref, &current_url, via_url.as_deref()) {
            BACK_NAV_GUARD.with(|map| {
                let mut m = map.borrow_mut();
                let st = m.entry(label.clone()).or_default();
                st.last_back_from.clear();
                st.last_back_target.clear();
                st.last_back_at = None;
                st.last_escape_at = Some(now);
            });
        }
    });
}

pub fn go_forward_webview_native(webview: &tauri::Webview) {
    let label = webview.label().to_string();
    let _ = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        if wk.is_null() {
            return;
        }
        let wk_ref = &*wk;
        if wk_ref.isLoading() {
            wk_ref.stopLoading();
        }
        if wk_ref.canGoForward() {
            BACK_NAV_GUARD.with(|map| {
                let mut m = map.borrow_mut();
                let st = m.entry(label.clone()).or_default();
                st.last_forward_at = Some(std::time::Instant::now());
            });
            let _ = wk_ref.goForward();
            notify_nav_history_state(&label, wk_ref.canGoBack(), wk_ref.canGoForward());
        }
    });
}

pub fn hard_reload_webview_native(webview: &tauri::Webview, fallback_url: Option<String>) {
    let _ = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        if wk.is_null() {
            return;
        }
        let wk_ref = &*wk;
        if wk_ref.isLoading() {
            wk_ref.stopLoading();
        }
        let current_url = wk_ref
            .URL()
            .and_then(|u| u.absoluteString())
            .map(|s| s.to_string())
            .unwrap_or_default();
        let target = if current_url.is_empty()
            || current_url == "about:blank"
            || current_url.starts_with("data:")
        {
            fallback_url.as_deref().unwrap_or("")
        } else {
            &current_url
        };
        if target.starts_with("http://") || target.starts_with("https://") {
            if let (Some(ns_url), Some(cls)) = (
                ns_url_from_str(target),
                AnyClass::get(c"NSMutableURLRequest"),
            ) {
                let req: Option<Retained<NSURLRequest>> = msg_send![
                    cls,
                    requestWithURL: &*ns_url,
                    cachePolicy: 4usize,
                    timeoutInterval: 60.0f64
                ];
                if let Some(req) = req {
                    let _ = wk_ref.loadRequest(&req);
                    return;
                }
            }
        }
        let _ = wk_ref.reloadFromOrigin();
    });
}

pub(super) unsafe fn ns_url_from_str(url_str: &str) -> Option<Retained<NSURL>> {
    if let Some(u) = NSURL::URLWithString(&NSString::from_str(url_str)) {
        return Some(u);
    }
    Url::parse(url_str)
        .ok()
        .and_then(|parsed| NSURL::URLWithString(&NSString::from_str(parsed.as_str())))
}

unsafe fn load_fresh_url_on_wk(wk_ref: &WKWebView, url_str: &str) -> bool {
    let trimmed = url_str.trim();
    if trimmed.is_empty() || trimmed == "about:blank" || trimmed.starts_with("data:") {
        return false;
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        if let (Some(ns_url), Some(cls)) =
            (ns_url_from_str(trimmed), AnyClass::get(c"NSMutableURLRequest"))
        {
            // NSURLRequestReloadIgnoringLocalCacheData = 1
            let req: Option<Retained<NSURLRequest>> = msg_send![
                cls,
                requestWithURL: &*ns_url,
                cachePolicy: 1usize,
                timeoutInterval: 60.0f64
            ];
            if let Some(req) = req {
                let _ = wk_ref.loadRequest(&req);
                return true;
            }
        }
    }
    if trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("webkit-extension://")
        || trimmed.starts_with("safari-web-extension://")
        || trimmed.starts_with("file://")
    {
        if let Some(ns_url) = ns_url_from_str(trimmed) {
            let req = NSURLRequest::requestWithURL(&ns_url);
            let _ = wk_ref.loadRequest(&req);
            return true;
        }
    }
    false
}

pub(super) unsafe fn reload_wk_webview_on_main(wk_ref: &WKWebView, fallback_url: Option<&str>) {
    let was_loading = wk_ref.isLoading();

    // Check whether WebKit actually has a committed page in its back/forward list.
    // Calling `reloadFromOrigin()` on a WKWebView whose initial provisional navigation
    // never committed (e.g. cancelled on startup or failed before commit) can silently
    // no-op and leave the tab stuck on a blank white canvas.
    let committed_url: String = {
        let bfl: *mut AnyObject = msg_send![wk_ref, backForwardList];
        if bfl.is_null() {
            String::new()
        } else {
            let cur: *mut AnyObject = msg_send![bfl, currentItem];
            if cur.is_null() {
                String::new()
            } else {
                let item_url: Option<Retained<NSURL>> = msg_send![cur, URL];
                item_url
                    .and_then(|u| u.absoluteString())
                    .map(|s| s.to_string())
                    .unwrap_or_default()
            }
        }
    };
    let has_committed_item = !committed_url.is_empty()
        && committed_url != "about:blank"
        && !committed_url.starts_with("data:");

    let current_url = wk_ref
        .URL()
        .and_then(|u| u.absoluteString())
        .map(|s| s.to_string())
        .unwrap_or_default();

    let is_usable = |s: &str| !s.is_empty() && s != "about:blank" && !s.starts_with("data:");
    let target_url: Option<&str> = if is_usable(&current_url) {
        Some(current_url.as_str())
    } else if is_usable(&committed_url) {
        Some(committed_url.as_str())
    } else {
        fallback_url.filter(|s| is_usable(s))
    };

    if was_loading {
        wk_ref.stopLoading();
    }

    // If no document has committed yet (blank/uncommitted webview) or we just aborted an
    // in-flight load, always issue a fresh `loadRequest:` instead of `reloadFromOrigin()`.
    if !has_committed_item || was_loading {
        if let Some(target) = target_url {
            if load_fresh_url_on_wk(wk_ref, target) {
                return;
            }
        }
        let _ = wk_ref.reloadFromOrigin();
        return;
    }

    // Committed document: try native `reloadFromOrigin()`, and immediately verify it
    // actually started a navigation (WebKit sets `isLoading` synchronously on start).
    let nav = wk_ref.reloadFromOrigin();
    if nav.is_none() || !wk_ref.isLoading() {
        if let Some(target) = target_url {
            let _ = load_fresh_url_on_wk(wk_ref, target);
        }
    }
}

pub fn reload_webview_native(webview: &tauri::Webview, fallback_url: Option<String>) {
    let _ = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        if wk.is_null() {
            return;
        }
        reload_wk_webview_on_main(&*wk, fallback_url.as_deref());
    });
}

pub fn read_webview_progress_native(
    webview: &tauri::Webview,
) -> tokio::sync::oneshot::Receiver<(bool, f64)> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        let res = if !wk.is_null() {
            let wk_ref = &*wk;
            (wk_ref.isLoading(), wk_ref.estimatedProgress().clamp(0.0, 1.0))
        } else {
            (false, 0.0)
        };
        if let Some(sender) = tx_cell.lock().unwrap().take() {
            let _ = sender.send(res);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send((false, 0.0));
        }
    }
    rx
}
