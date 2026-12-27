mod content_blocker;
mod context_menu;
mod drag_drop;
mod keychain;
mod media_pip;
mod pdf_tools;
mod pdf_view;
mod perf;
mod permissions;
mod screenshots;
mod security;
mod webkit_private;
mod window_chrome;

pub use content_blocker::{
    attach_cached_content_blocker_on_main, sync_content_blocker_native,
};
pub use pdf_tools::{
    add_pdf_note_native, find_in_pdf_webview_native, highlight_pdf_text_native,
    inspect_pdf_file_native, read_pdf_webview_current_page_native, remove_pdf_highlights_native,
    render_pdf_thumbnails_native, rotate_pdf_pages_native, scroll_pdf_webview_to_page_native,
    search_pdf_text_native, PdfDocumentSummary, PdfOutlineNode, PdfSearchMatch,
};
pub use pdf_view::{
    cleanup_native_pdf_view, hide_native_pdf_view, native_pdf_find, native_pdf_find_step,
    native_pdf_get_state, native_pdf_go_to_page, native_pdf_highlight_selection, native_pdf_print,
    native_pdf_set_draw_mode, native_pdf_set_editing_mode, native_pdf_set_zoom,
    native_pdf_step_zoom, register_pdf_view_callback, show_pdf_zoom_menu_native,
    sync_native_pdf_view, zoom_mode_from_str, zoom_mode_to_str,
};
pub use drag_drop::{
    install_drag_drop_hook_on_wk, install_webview_drag_drop_hook, load_file_url_native,
    register_file_drop_callback,
};
pub use keychain::{
    keychain_delete_credential_native, keychain_find_credentials_native,
    keychain_get_credential_password_native, keychain_list_all_credentials_native,
    keychain_list_credentials_for_host_native, keychain_save_credential_native,
};
pub use screenshots::{
    capture_webview_screenshot_native, capture_webview_viewport_slice_native,
    decode_png_rgba_native, render_file_thumbnail_data_url_native,
    stitch_vertical_png_tiles_native,
};
pub use security::{
    count_cookies_for_host_native, inspect_webview_certificate_native,
    show_webview_certificate_panel_native,
};

pub use perf::{
    collect_webview_pids_native, list_direct_child_pids_native, nettop_monitor_pid_native,
    sample_process_network_native, sample_process_rusage_native, sample_tab_page_metrics_native,
    stop_process_network_monitor_native, system_hardware_info_native, terminate_process_pid_native,
};
pub use permissions::{
    clear_all_session_permissions, clear_session_permission, clear_session_permissions_for_origin,
    ensure_os_permission_native, is_session_permission_allowed, mark_session_permission_allowed,
    show_site_notification_native,
};

pub use context_menu::{
    copy_text_to_clipboard_native, install_context_menu_hook_on_wk,
    register_context_menu_action_handler, register_context_menu_download_handler,
    register_context_menu_info_provider, show_back_forward_menu_native,
    show_bookmark_folder_menu_native, show_bookmark_folder_picker_native,
    show_closed_tabs_menu_native, show_tab_context_menu_native,
};
pub use media_pip::{
    exit_pip_for_tab_native, is_webview_in_pip_native_sync, keep_webview_awake_for_media_native,
    pause_webview_media_if_not_pip_native, pause_webview_media_native,
    register_shift_escape_monitor, toggle_picture_in_picture_native,
};
pub use window_chrome::{
    animate_webview_border_alpha_native, animate_webview_card_appearance,
    animate_webview_frame_native, animate_webview_layer, bring_webview_to_front,
    cleanup_ns_window_fullscreen_state, cleanup_split_dividers_native, configure_macos_traffic_lights,
    configure_macos_window_chrome_and_fullscreen, confirm_close_tabs_native,
    detect_system_dark_mode_native,
    is_cursor_inside_webview_native,
    is_ns_window_fullscreen, is_ns_window_fullscreen_transitioning, pick_download_folder_native,
    pick_export_bookmarks_html_native, pick_home_background_image_native,
    pick_import_bookmarks_html_native, pick_save_path_native, register_split_divider_callback,
    register_system_theme_observer,
    reposition_macos_traffic_lights,
    send_webview_to_back, set_macos_traffic_lights_hidden, set_webview_border_alpha,
    set_window_appearance_native, show_share_sheet_native,
    style_webview_card, sync_split_dividers_native, window_mouse_logical_pos_native,
};

use window_chrome::{
    build_https_only_warning_html, build_navigation_error_html, style_ns_view_card_on_main,
};

use super::{ChildWebviewResizeMode, DefaultBrowserStatus, SitePermissionPromptRequest};
use block2::{DynBlock, RcBlock};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, NSObject, ProtocolObject, Sel};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertSecondButtonReturn, NSAlertStyle,
    NSApplicationDidHideNotification, NSAutoresizingMaskOptions, NSResponder, NSTextField, NSView,
    NSWindowDidMiniaturizeNotification, NSWorkspace,
};
use objc2_foundation::{
    NSArray, NSBundle, NSDate, NSError, NSHTTPCookie, NSHTTPURLResponse, NSNotification,
    NSNotificationCenter, NSNumber, NSObjectNSKeyValueCoding, NSObjectProtocol,
    NSOperationQueue, NSPoint, NSRect, NSSet, NSSize, NSString, NSURL, NSURLRequest, NSURLResponse,
};
use objc2_web_kit::{
    WKDownload, WKFrameInfo, WKInactiveSchedulingPolicy, WKMediaCaptureType, WKNavigation,
    WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate, WKNavigationResponse,
    WKNavigationResponsePolicy, WKNavigationType, WKOpenPanelParameters, WKPermissionDecision,
    WKSecurityOrigin, WKUIDelegate, WKWebView, WKWebViewConfiguration, WKWebsiteDataRecord,
    WKWebsiteDataStore, WKWebsiteDataTypeDiskCache, WKWebsiteDataTypeMemoryCache,
    WKWebsiteDataTypeServiceWorkerRegistrations, WKWindowFeatures,
};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use url::Url;

static ALLOW_CAMERA_PROMPT: AtomicBool = AtomicBool::new(true);
static ALLOW_MIC_PROMPT: AtomicBool = AtomicBool::new(true);
static ALLOW_LOCATION_PROMPT: AtomicBool = AtomicBool::new(true);
static ALLOW_NOTIFICATIONS_PROMPT: AtomicBool = AtomicBool::new(true);

type PermLookupCb = Arc<dyn Fn(&str, &str) -> Option<String> + Send + Sync>;
type PermSaveCb = Arc<dyn Fn(&str, &str, &str) + Send + Sync>;
type PermPromptCb = Arc<
    dyn Fn(SitePermissionPromptRequest, Box<dyn FnOnce(bool, bool) + Send + 'static>)
        + Send
        + Sync,
>;
type NavIdleCb = Arc<dyn Fn(&str) + Send + Sync>;
type NavHistoryStateCb = Arc<dyn Fn(&str, bool, bool) + Send + Sync>;
type HttpDownloadCb =
    Arc<dyn Fn(&str, &str, Option<String>, Option<String>, bool) + Send + Sync>;

static SITE_PERM_LOOKUP_CB: Mutex<Option<PermLookupCb>> = Mutex::new(None);
static SITE_PERM_SAVE_CB: Mutex<Option<PermSaveCb>> = Mutex::new(None);
static SITE_PERM_PROMPT_CB: Mutex<Option<PermPromptCb>> = Mutex::new(None);
static NAV_IDLE_CB: Mutex<Option<NavIdleCb>> = Mutex::new(None);
static NAV_HISTORY_STATE_CB: Mutex<Option<NavHistoryStateCb>> = Mutex::new(None);
static HTTP_DOWNLOAD_CB: Mutex<Option<HttpDownloadCb>> = Mutex::new(None);

pub fn register_http_download_callback<F>(cb: F)
where
    F: Fn(&str, &str, Option<String>, Option<String>, bool) + Send + Sync + 'static,
{
    *HTTP_DOWNLOAD_CB.lock().unwrap() = Some(Arc::new(cb));
}

fn notify_http_download(
    label: &str,
    url: &str,
    suggested_name: Option<String>,
    referer: Option<String>,
    is_main_frame: bool,
) -> bool {
    let Some(cb) = HTTP_DOWNLOAD_CB.lock().unwrap().clone() else {
        return false;
    };
    cb(label, url, suggested_name, referer, is_main_frame);
    true
}

pub fn register_navigation_idle_callback<F>(cb: F)
where
    F: Fn(&str) + Send + Sync + 'static,
{
    *NAV_IDLE_CB.lock().unwrap() = Some(Arc::new(cb));
}

fn intentionally_terminated_tabs(
) -> &'static Mutex<std::collections::HashMap<String, std::time::Instant>> {
    static MAP: OnceLock<Mutex<std::collections::HashMap<String, std::time::Instant>>> =
        OnceLock::new();
    MAP.get_or_init(|| Mutex::new(std::collections::HashMap::new()))
}

pub fn mark_tab_intentionally_terminated_native(tab_id: &str) {
    let mut map = intentionally_terminated_tabs().lock().unwrap();
    map.retain(|_, ts| ts.elapsed() < std::time::Duration::from_secs(10));
    map.insert(tab_id.to_string(), std::time::Instant::now());
}

fn consume_intentionally_terminated_tab(tab_id: &str) -> bool {
    let mut map = intentionally_terminated_tabs().lock().unwrap();
    map.retain(|_, ts| ts.elapsed() < std::time::Duration::from_secs(10));
    map.remove(tab_id).is_some()
}

fn notify_navigation_idle(label: &str) {
    if let Some(cb) = NAV_IDLE_CB.lock().unwrap().clone() {
        cb(label);
    }
}

pub fn register_nav_history_state_callback<F>(cb: F)
where
    F: Fn(&str, bool, bool) + Send + Sync + 'static,
{
    *NAV_HISTORY_STATE_CB.lock().unwrap() = Some(Arc::new(cb));
}

pub(crate) fn notify_nav_history_state(label: &str, can_go_back: bool, can_go_forward: bool) {
    if let Some(cb) = NAV_HISTORY_STATE_CB.lock().unwrap().clone() {
        cb(label, can_go_back, can_go_forward);
    }
}

pub fn sync_webview_nav_state_native(webview: &tauri::Webview) {
    let label = webview.label().to_string();
    let _ = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        if wk.is_null() {
            return;
        }
        let wk_ref = &*wk;
        notify_nav_history_state(&label, wk_ref.canGoBack(), wk_ref.canGoForward());
    });
}

pub fn set_media_capture_permissions(camera_ask: bool, mic_ask: bool) {
    ALLOW_CAMERA_PROMPT.store(camera_ask, Ordering::SeqCst);
    ALLOW_MIC_PROMPT.store(mic_ask, Ordering::SeqCst);
}

pub fn set_site_permission_defaults(
    camera_ask: bool,
    mic_ask: bool,
    location_ask: bool,
    notifications_ask: bool,
) {
    ALLOW_CAMERA_PROMPT.store(camera_ask, Ordering::SeqCst);
    ALLOW_MIC_PROMPT.store(mic_ask, Ordering::SeqCst);
    ALLOW_LOCATION_PROMPT.store(location_ask, Ordering::SeqCst);
    ALLOW_NOTIFICATIONS_PROMPT.store(notifications_ask, Ordering::SeqCst);
}

static HTTPS_ONLY_ENABLED: AtomicBool = AtomicBool::new(false);
static HTTPS_HTTP_EXCEPTIONS: std::sync::OnceLock<Mutex<std::collections::HashSet<String>>> =
    std::sync::OnceLock::new();
static HTTPS_UPGRADE_ATTEMPTS: std::sync::OnceLock<Mutex<HashMap<String, String>>> =
    std::sync::OnceLock::new();
static ACCEPTED_CERT_HOSTS: std::sync::OnceLock<Mutex<std::collections::HashSet<String>>> =
    std::sync::OnceLock::new();
static PDF_MIME_TABS: std::sync::OnceLock<Mutex<std::collections::HashSet<String>>> =
    std::sync::OnceLock::new();
static PDF_MIME_CHANGED_CALLBACK: std::sync::OnceLock<
    Mutex<Option<Box<dyn Fn(&str, bool) + Send + Sync>>>,
> = std::sync::OnceLock::new();

pub fn register_pdf_mime_changed_callback<F>(cb: F)
where
    F: Fn(&str, bool) + Send + Sync + 'static,
{
    let mut slot = PDF_MIME_CHANGED_CALLBACK
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap();
    *slot = Some(Box::new(cb));
}

fn set_tab_pdf_mime(label: &str, is_pdf: bool) {
    let changed = {
        let mut set = PDF_MIME_TABS
            .get_or_init(|| Mutex::new(std::collections::HashSet::new()))
            .lock()
            .unwrap();
        if is_pdf {
            set.insert(label.to_string())
        } else {
            set.remove(label)
        }
    };
    if changed {
        if let Some(cb) = PDF_MIME_CHANGED_CALLBACK
            .get_or_init(|| Mutex::new(None))
            .lock()
            .unwrap()
            .as_ref()
        {
            cb(label, is_pdf);
        }
    }
}

pub fn is_tab_pdf_mime_native(label: &str) -> bool {
    PDF_MIME_TABS
        .get_or_init(|| Mutex::new(std::collections::HashSet::new()))
        .lock()
        .unwrap()
        .contains(label)
}

pub fn clear_tab_pdf_mime_native(label: &str) {
    PDF_MIME_TABS
        .get_or_init(|| Mutex::new(std::collections::HashSet::new()))
        .lock()
        .unwrap()
        .remove(label);
}

fn https_http_exceptions() -> &'static Mutex<std::collections::HashSet<String>> {
    HTTPS_HTTP_EXCEPTIONS.get_or_init(|| Mutex::new(std::collections::HashSet::new()))
}

fn https_upgrade_attempts() -> &'static Mutex<HashMap<String, String>> {
    HTTPS_UPGRADE_ATTEMPTS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn accepted_cert_hosts() -> &'static Mutex<std::collections::HashSet<String>> {
    ACCEPTED_CERT_HOSTS.get_or_init(|| Mutex::new(std::collections::HashSet::new()))
}

pub fn set_https_only_mode_native(enabled: bool) {
    HTTPS_ONLY_ENABLED.store(enabled, Ordering::SeqCst);
}

fn is_local_or_private_host(host: &str) -> bool {
    let h = host.trim().to_ascii_lowercase();
    let h_no_bracket = h.trim_start_matches('[').trim_end_matches(']');
    if h_no_bracket == "localhost"
        || h_no_bracket == "::1"
        || h_no_bracket.ends_with(".localhost")
        || h_no_bracket.ends_with(".local")
    {
        return true;
    }
    if let Ok(ip) = h_no_bracket.parse::<std::net::Ipv4Addr>() {
        return ip.is_loopback() || ip.is_private() || ip.is_link_local();
    }
    if let Ok(ip6) = h_no_bracket.parse::<std::net::Ipv6Addr>() {
        return ip6.is_loopback();
    }
    false
}

#[link(name = "Security", kind = "framework")]
extern "C" {
    fn SecTrustEvaluateWithError(trust: *mut std::ffi::c_void, error: *mut *mut std::ffi::c_void) -> bool;
}

unsafe fn show_ssl_warning_nsalert(mtm: MainThreadMarker, host: &str) -> bool {
    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Warning);
    alert.setMessageText(&NSString::from_str("Connection Is Not Private"));
    let info = format!(
        "The security certificate for “{host}” is not trusted (it may be self-signed, expired, or for a different domain). Only continue if you trust this server."
    );
    alert.setInformativeText(&NSString::from_str(&info));
    alert.addButtonWithTitle(&NSString::from_str("Cancel"));
    alert.addButtonWithTitle(&NSString::from_str("Continue Anyway"));
    let resp = alert.runModal();
    resp == NSAlertSecondButtonReturn
}

unsafe fn show_http_auth_nsalert(
    mtm: MainThreadMarker,
    host: &str,
    realm: &str,
    is_retry: bool,
) -> Option<(String, String)> {
    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Informational);
    alert.setMessageText(&NSString::from_str("Sign In Required"));
    let mut info = if realm.trim().is_empty() {
        format!("The server “{host}” requires a username and password.")
    } else {
        format!("The server “{host}” ({realm}) requires a username and password.")
    };
    if is_retry {
        info.push_str("\nThe previous username or password was rejected.");
    }
    alert.setInformativeText(&NSString::from_str(&info));

    let container = NSView::initWithFrame(
        mtm.alloc::<NSView>(),
        NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(280.0, 62.0)),
    );

    let user_field = NSTextField::initWithFrame(
        mtm.alloc::<NSTextField>(),
        NSRect::new(NSPoint::new(0.0, 34.0), NSSize::new(280.0, 24.0)),
    );
    user_field.setPlaceholderString(Some(&NSString::from_str("Username")));
    container.addSubview(&user_field);

    let pass_field: Option<Retained<NSTextField>> = AnyClass::get(c"NSSecureTextField").and_then(|cls| {
        let obj: *mut AnyObject = msg_send![cls, alloc];
        let rect = NSRect::new(NSPoint::new(0.0, 2.0), NSSize::new(280.0, 24.0));
        let obj: *mut AnyObject = msg_send![obj, initWithFrame: rect];
        if obj.is_null() {
            None
        } else {
            Retained::from_raw(obj as *mut NSTextField)
        }
    });
    if let Some(ref pf) = pass_field {
        pf.setPlaceholderString(Some(&NSString::from_str("Password")));
        container.addSubview(pf);
    }

    alert.setAccessoryView(Some(&container));
    alert.addButtonWithTitle(&NSString::from_str("Sign In"));
    alert.addButtonWithTitle(&NSString::from_str("Cancel"));
    let _ = alert.window().makeFirstResponder(Some(&user_field));

    let resp = alert.runModal();
    if resp == NSAlertFirstButtonReturn {
        let user = user_field.stringValue().to_string();
        let pass = pass_field
            .as_ref()
            .map(|pf| pf.stringValue().to_string())
            .unwrap_or_default();
        Some((user, pass))
    } else {
        None
    }
}

pub fn register_site_permission_callbacks<L, S>(lookup: L, save: S)
where
    L: Fn(&str, &str) -> Option<String> + Send + Sync + 'static,
    S: Fn(&str, &str, &str) + Send + Sync + 'static,
{
    *SITE_PERM_LOOKUP_CB.lock().unwrap() = Some(Arc::new(lookup));
    *SITE_PERM_SAVE_CB.lock().unwrap() = Some(Arc::new(save));
}

fn lookup_saved_site_permission(origin: &str, perm: &str) -> Option<String> {
    let cb = SITE_PERM_LOOKUP_CB.lock().unwrap().clone();
    cb.and_then(|f| f(origin, perm))
}

fn save_site_permission(origin: &str, perm: &str, decision: &str) {
    let cb = SITE_PERM_SAVE_CB.lock().unwrap().clone();
    if let Some(f) = cb {
        f(origin, perm, decision);
    }
}

pub fn register_site_permission_prompt_callback<F>(cb: F)
where
    F: Fn(SitePermissionPromptRequest, Box<dyn FnOnce(bool, bool) + Send + 'static>)
        + Send
        + Sync
        + 'static,
{
    *SITE_PERM_PROMPT_CB.lock().unwrap() = Some(Arc::new(cb));
}

thread_local! {
    /// Holds main-thread-only completions (wrapping WebKit decisionHandler RcBlocks)
    /// while the non-blocking in-app permission popover awaits the user's choice.
    static PENDING_PERM_COMPLETIONS: RefCell<HashMap<String, Box<dyn FnOnce(bool, bool) + 'static>>> =
        RefCell::new(HashMap::new());
}

/// Ensures a WebKit `WKPermissionDecision` block is always invoked (defaulting
/// to `Deny` if dropped early), preventing WebKit unhandled-completion assertions.
struct WkDecisionGuard {
    block: Option<RcBlock<dyn Fn(WKPermissionDecision)>>,
}

impl WkDecisionGuard {
    fn new(block: RcBlock<dyn Fn(WKPermissionDecision)>) -> Self {
        Self { block: Some(block) }
    }

    fn finish(mut self, decision: WKPermissionDecision) {
        if let Some(b) = self.block.take() {
            b.call((decision,));
        }
    }
}

impl Drop for WkDecisionGuard {
    fn drop(&mut self) {
        if let Some(b) = self.block.take() {
            b.call((WKPermissionDecision::Deny,));
        }
    }
}

/// Ensures a WebKit `BOOL` decision block is always invoked (defaulting to `NO`).
struct BoolDecisionGuard {
    block: Option<RcBlock<dyn Fn(Bool)>>,
}

impl BoolDecisionGuard {
    fn new(block: RcBlock<dyn Fn(Bool)>) -> Self {
        Self { block: Some(block) }
    }

    fn finish(mut self, granted: bool) {
        if let Some(b) = self.block.take() {
            b.call((Bool::new(granted),));
        }
    }
}

impl Drop for BoolDecisionGuard {
    fn drop(&mut self) {
        if let Some(b) = self.block.take() {
            b.call((Bool::NO,));
        }
    }
}

/// Dispatches an async in-app permission popover request anchored to `tab_id`,
/// invoking `on_result(allowed, remember)` on the main thread when the user responds.
unsafe fn request_site_permission_popover_on_main(
    tab_id: Option<String>,
    origin_key: String,
    display_host: String,
    permission_key: String,
    permission_label: String,
    on_result: Box<dyn FnOnce(bool, bool) + 'static>,
) {
    let Some(prompt_cb) = SITE_PERM_PROMPT_CB.lock().unwrap().clone() else {
        on_result(false, false);
        return;
    };
    let req_id = format!("perm-{}", uuid::Uuid::new_v4());
    PENDING_PERM_COMPLETIONS.with(|slot| {
        slot.borrow_mut().insert(req_id.clone(), on_result);
    });
    let req_id_for_cb = req_id.clone();
    let responder: Box<dyn FnOnce(bool, bool) + Send + 'static> =
        Box::new(move |allowed: bool, remember: bool| {
            let rid = req_id_for_cb;
            let main_block = RcBlock::new(move || {
                let completion = PENDING_PERM_COMPLETIONS.with(|slot| slot.borrow_mut().remove(&rid));
                if let Some(cb) = completion {
                    cb(allowed, remember);
                }
            });
            let queue = NSOperationQueue::mainQueue();
            let _: () = msg_send![&queue, addOperationWithBlock: &*main_block];
        });
    prompt_cb(
        SitePermissionPromptRequest {
            request_id: req_id,
            tab_id,
            origin: origin_key,
            host: display_host,
            permission_key,
            permission_label,
        },
        responder,
    );
}

fn format_wk_origin(origin: &WKSecurityOrigin) -> (String, String) {
    unsafe {
        let proto = origin.protocol().to_string().to_ascii_lowercase();
        let host = origin.host().to_string().to_ascii_lowercase();
        let port = origin.port();
        let scheme = if proto.is_empty() {
            "https".to_string()
        } else {
            proto
        };
        let is_default_port = port <= 0
            || (scheme == "https" && port == 443)
            || (scheme == "http" && port == 80);
        let origin_str = if host.is_empty() {
            String::new()
        } else if is_default_port {
            format!("{scheme}://{host}")
        } else {
            format!("{scheme}://{host}:{port}")
        };
        let display = if host.is_empty() {
            "This website".to_string()
        } else {
            host
        };
        (origin_str, display)
    }
}

fn registrable_site(host: &str) -> String {
    let clean = host.trim().trim_end_matches('.').to_ascii_lowercase();
    let parts: Vec<&str> = clean.split('.').collect();
    if parts.len() <= 2 {
        return clean;
    }
    let last = parts[parts.len() - 1];
    let second_last = parts[parts.len() - 2];
    let is_compound_tld = matches!(
        (second_last, last),
        ("co" | "com" | "org" | "net" | "gov" | "edu" | "ac", _) if last.len() == 2
    );
    let take = if is_compound_tld && parts.len() >= 3 { 3 } else { 2 };
    parts[parts.len() - take..].join(".")
}

fn is_same_site_url(a: &Url, b: &Url) -> bool {
    match (a.host_str(), b.host_str()) {
        (Some(ha), Some(hb)) => registrable_site(ha) == registrable_site(hb),
        _ => false,
    }
}

fn evaluate_site_permission_decision(
    origin_key: &str,
    perm_name: &str,
    global_ask: bool,
) -> WKPermissionDecision {
    if let Some(saved) = lookup_saved_site_permission(origin_key, perm_name) {
        if saved == "allow" {
            return WKPermissionDecision::Grant;
        }
        if saved == "deny" {
            return WKPermissionDecision::Deny;
        }
    }
    if permissions::is_session_permission_allowed(origin_key, perm_name) {
        return WKPermissionDecision::Grant;
    }
    if global_ask {
        WKPermissionDecision::Prompt
    } else {
        WKPermissionDecision::Deny
    }
}

/// Evaluates saved / session / global policy for a set of permissions without showing UI.
/// Returns `Some(true)` if already granted, `Some(false)` if denied, or `None` if a user prompt is required.
fn check_site_permissions_without_prompt(
    origin_key: &str,
    perms: &[(&str, bool)],
) -> Option<bool> {
    let mut all_granted = true;
    for (perm_name, global_ask) in perms {
        match evaluate_site_permission_decision(origin_key, perm_name, *global_ask) {
            WKPermissionDecision::Deny => return Some(false),
            WKPermissionDecision::Prompt => {
                all_granted = false;
            }
            WKPermissionDecision::Grant => {}
            _ => {
                all_granted = false;
            }
        }
    }
    if all_granted {
        Some(true)
    } else {
        None
    }
}

fn record_site_permission_grant(origin_key: &str, perms: &[&str], remember: bool) {
    if origin_key.is_empty() {
        return;
    }
    for perm_name in perms {
        permissions::mark_session_permission_allowed(origin_key, perm_name);
        if remember {
            save_site_permission(origin_key, perm_name, "allow");
        }
    }
}

struct WbWebViewUIDelegateIvars {
    tab_id: String,
    original: Option<Retained<ProtocolObject<dyn WKUIDelegate>>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = WbWebViewUIDelegateIvars]
    struct WbWebViewUIDelegate;

    unsafe impl NSObjectProtocol for WbWebViewUIDelegate {}

    #[allow(non_snake_case)]
    unsafe impl WKUIDelegate for WbWebViewUIDelegate {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        unsafe fn webView_createWebViewWithConfiguration_forNavigationAction_windowFeatures(
            &self,
            web_view: &WKWebView,
            configuration: &WKWebViewConfiguration,
            navigation_action: &WKNavigationAction,
            window_features: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            let nav_type = navigation_action.navigationType();
            let target_url_str = navigation_action
                .request()
                .URL()
                .and_then(|u| u.absoluteString())
                .map(|s| s.to_string())
                .unwrap_or_default();
            let has_popup_size =
                window_features.width().is_some() || window_features.height().is_some();

            let mut block_popup = false;

            // Block script-initiated blank popunders (window.open("", "_blank")) without popup size.
            if target_url_str.is_empty() || target_url_str.starts_with("about:") {
                if !has_popup_size {
                    block_popup = true;
                }
            } else if let Ok(parsed_target) = Url::parse(&target_url_str) {
                let is_http = matches!(parsed_target.scheme(), "http" | "https");
                if is_http && !crate::should_allow_popup_window(&parsed_target, has_popup_size) {
                    let main_url = web_view
                        .URL()
                        .and_then(|u| u.absoluteString())
                        .and_then(|s| Url::parse(&s.to_string()).ok());
                    let source_frame = navigation_action.sourceFrame();
                    let (source_is_main, frame_url) = if let Some(f) = source_frame.as_deref() {
                        let url = f
                            .request()
                            .URL()
                            .and_then(|u| u.absoluteString())
                            .and_then(|s| Url::parse(&s.to_string()).ok());
                        (f.isMainFrame(), url)
                    } else {
                        (true, None)
                    };

                    let same_as_main = main_url
                        .as_ref()
                        .map(|m| is_same_site_url(m, &parsed_target))
                        .unwrap_or(false);
                    let same_as_frame = frame_url
                        .as_ref()
                        .map(|f| is_same_site_url(f, &parsed_target))
                        .unwrap_or(false);

                    // Block cross-site script-triggered popunders (e.g. window.open on video click)
                    // and cross-site popups spawned from third-party subframes (e.g. embedded players).
                    if (!same_as_main && !same_as_frame)
                        && (nav_type != WKNavigationType::LinkActivated || !source_is_main)
                    {
                        block_popup = true;
                    }
                }
            }

            if block_popup {
                None
            } else if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:)) {
                    WKUIDelegate::webView_createWebViewWithConfiguration_forNavigationAction_windowFeatures(
                        &**orig,
                        web_view,
                        configuration,
                        navigation_action,
                        window_features,
                    )
                } else {
                    None
                }
            } else {
                None
            }
        }

        #[unsafe(method(webViewDidClose:))]
        unsafe fn webViewDidClose(&self, web_view: &WKWebView) {
            if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webViewDidClose:)) {
                    WKUIDelegate::webViewDidClose(&**orig, web_view);
                }
            }
        }

        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        unsafe fn webView_runOpenPanelWithParameters_initiatedByFrame_completionHandler(
            &self,
            web_view: &WKWebView,
            parameters: &WKOpenPanelParameters,
            frame: &WKFrameInfo,
            completion_handler: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
        ) {
            if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:)) {
                    WKUIDelegate::webView_runOpenPanelWithParameters_initiatedByFrame_completionHandler(
                        &**orig,
                        web_view,
                        parameters,
                        frame,
                        completion_handler,
                    );
                    return;
                }
            }
            completion_handler.call((std::ptr::null_mut(),));
        }

        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        unsafe fn webView_runJavaScriptAlertPanelWithMessage_initiatedByFrame_completionHandler(
            &self,
            _web_view: &WKWebView,
            message: &NSString,
            frame: &WKFrameInfo,
            completion_handler: &DynBlock<dyn Fn()>,
        ) {
            if let Some(mtm) = MainThreadMarker::new() {
                let alert = make_js_alert(mtm, frame, message);
                alert.addButtonWithTitle(&NSString::from_str("OK"));
                let _ = alert.runModal();
            }
            completion_handler.call(());
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        unsafe fn webView_runJavaScriptConfirmPanelWithMessage_initiatedByFrame_completionHandler(
            &self,
            _web_view: &WKWebView,
            message: &NSString,
            frame: &WKFrameInfo,
            completion_handler: &DynBlock<dyn Fn(Bool)>,
        ) {
            let confirmed = if let Some(mtm) = MainThreadMarker::new() {
                let alert = make_js_alert(mtm, frame, message);
                alert.addButtonWithTitle(&NSString::from_str("OK"));
                alert.addButtonWithTitle(&NSString::from_str("Cancel"));
                alert.runModal() == NSAlertFirstButtonReturn
            } else {
                false
            };
            completion_handler.call((Bool::new(confirmed),));
        }

        #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
        unsafe fn webView_runJavaScriptTextInputPanelWithPrompt_defaultText_initiatedByFrame_completionHandler(
            &self,
            _web_view: &WKWebView,
            prompt: &NSString,
            default_text: Option<&NSString>,
            frame: &WKFrameInfo,
            completion_handler: &DynBlock<dyn Fn(*mut NSString)>,
        ) {
            if let Some(mtm) = MainThreadMarker::new() {
                let alert = make_js_alert(mtm, frame, prompt);
                alert.addButtonWithTitle(&NSString::from_str("OK"));
                alert.addButtonWithTitle(&NSString::from_str("Cancel"));
                let input = NSTextField::initWithFrame(
                    mtm.alloc(),
                    NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(280.0, 24.0)),
                );
                if let Some(default_val) = default_text {
                    input.setStringValue(default_val);
                }
                let input_view: &NSView = input.as_ref();
                alert.setAccessoryView(Some(input_view));
                alert.layout();
                let input_responder: &NSResponder = input.as_ref();
                let _ = alert.window().makeFirstResponder(Some(input_responder));
                if alert.runModal() == NSAlertFirstButtonReturn {
                    let val = input.stringValue();
                    completion_handler.call((Retained::as_ptr(&val) as *mut NSString,));
                    return;
                }
            }
            completion_handler.call((std::ptr::null_mut(),));
        }

        #[unsafe(method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))]
        unsafe fn webView_requestMediaCapturePermissionForOrigin_initiatedByFrame_type_decisionHandler(
            &self,
            _web_view: &WKWebView,
            origin: &WKSecurityOrigin,
            _frame: &WKFrameInfo,
            capture_type: WKMediaCaptureType,
            decision_handler: &DynBlock<dyn Fn(WKPermissionDecision)>,
        ) {
            let cam_ask = ALLOW_CAMERA_PROMPT.load(Ordering::SeqCst);
            let mic_ask = ALLOW_MIC_PROMPT.load(Ordering::SeqCst);
            let (origin_key, display_host) = format_wk_origin(origin);

            let (perms, perm_key, label, wants_cam, wants_mic): (
                Vec<(&str, bool)>,
                &str,
                &str,
                bool,
                bool,
            ) = if capture_type == WKMediaCaptureType::Camera {
                (vec![("camera", cam_ask)], "camera", "camera", true, false)
            } else if capture_type == WKMediaCaptureType::Microphone {
                (
                    vec![("microphone", mic_ask)],
                    "microphone",
                    "microphone",
                    false,
                    true,
                )
            } else {
                (
                    vec![("camera", cam_ask), ("microphone", mic_ask)],
                    "camera+microphone",
                    "camera and microphone",
                    true,
                    true,
                )
            };

            let Some(mtm) = MainThreadMarker::new() else {
                decision_handler.call((WKPermissionDecision::Deny,));
                return;
            };
            let guard = WkDecisionGuard::new(decision_handler.copy());
            match check_site_permissions_without_prompt(&origin_key, &perms) {
                Some(false) => {
                    guard.finish(WKPermissionDecision::Deny);
                }
                Some(true) => {
                    permissions::ensure_os_media_access_on_main(
                        mtm,
                        wants_cam,
                        wants_mic,
                        Box::new(move |os_ok| {
                            guard.finish(if os_ok {
                                WKPermissionDecision::Grant
                            } else {
                                WKPermissionDecision::Deny
                            });
                        }),
                    );
                }
                None => {
                    let tab_id = Some(self.ivars().tab_id.clone());
                    let perm_names: Vec<&'static str> = perms.iter().map(|(p, _)| *p).collect();
                    let origin_for_cb = origin_key.clone();
                    request_site_permission_popover_on_main(
                        tab_id,
                        origin_key,
                        display_host,
                        perm_key.to_string(),
                        label.to_string(),
                        Box::new(move |allowed, remember| {
                            if !allowed {
                                guard.finish(WKPermissionDecision::Deny);
                                return;
                            }
                            record_site_permission_grant(&origin_for_cb, &perm_names, remember);
                            if let Some(mtm_now) = MainThreadMarker::new() {
                                permissions::ensure_os_media_access_on_main(
                                    mtm_now,
                                    wants_cam,
                                    wants_mic,
                                    Box::new(move |os_ok| {
                                        guard.finish(if os_ok {
                                            WKPermissionDecision::Grant
                                        } else {
                                            WKPermissionDecision::Deny
                                        });
                                    }),
                                );
                            } else {
                                guard.finish(WKPermissionDecision::Deny);
                            }
                        }),
                    );
                }
            }
        }

        #[unsafe(method(webView:requestDeviceOrientationAndMotionPermissionForOrigin:initiatedByFrame:decisionHandler:))]
        unsafe fn webView_requestDeviceOrientationAndMotionPermissionForOrigin_initiatedByFrame_decisionHandler(
            &self,
            _web_view: &WKWebView,
            _origin: &WKSecurityOrigin,
            _frame: &WKFrameInfo,
            decision_handler: &DynBlock<dyn Fn(WKPermissionDecision)>,
        ) {
            decision_handler.call((WKPermissionDecision::Deny,));
        }
    }

    impl WbWebViewUIDelegate {
        #[allow(non_snake_case)]
        #[unsafe(method(webView:requestGeolocationPermissionForOrigin:initiatedByFrame:decisionHandler:))]
        unsafe fn webView_requestGeolocationPermissionForOrigin_initiatedByFrame_decisionHandler(
            &self,
            _web_view: &WKWebView,
            origin: &WKSecurityOrigin,
            _frame: &WKFrameInfo,
            decision_handler: &DynBlock<dyn Fn(WKPermissionDecision)>,
        ) {
            let loc_ask = ALLOW_LOCATION_PROMPT.load(Ordering::SeqCst);
            let (origin_key, display_host) = format_wk_origin(origin);
            let Some(mtm) = MainThreadMarker::new() else {
                decision_handler.call((WKPermissionDecision::Deny,));
                return;
            };
            let guard = WkDecisionGuard::new(decision_handler.copy());
            match check_site_permissions_without_prompt(&origin_key, &[("location", loc_ask)]) {
                Some(false) => guard.finish(WKPermissionDecision::Deny),
                Some(true) => {
                    let ok = permissions::ensure_os_location_access_on_main(mtm);
                    guard.finish(if ok {
                        WKPermissionDecision::Grant
                    } else {
                        WKPermissionDecision::Deny
                    });
                }
                None => {
                    let tab_id = Some(self.ivars().tab_id.clone());
                    let origin_for_cb = origin_key.clone();
                    request_site_permission_popover_on_main(
                        tab_id,
                        origin_key,
                        display_host,
                        "location".to_string(),
                        "location".to_string(),
                        Box::new(move |allowed, remember| {
                            if !allowed {
                                guard.finish(WKPermissionDecision::Deny);
                                return;
                            }
                            record_site_permission_grant(&origin_for_cb, &["location"], remember);
                            let ok = MainThreadMarker::new()
                                .map(|m| permissions::ensure_os_location_access_on_main(m))
                                .unwrap_or(false);
                            guard.finish(if ok {
                                WKPermissionDecision::Grant
                            } else {
                                WKPermissionDecision::Deny
                            });
                        }),
                    );
                }
            }
        }

        #[allow(non_snake_case)]
        #[unsafe(method(_webView:requestGeolocationPermissionForOrigin:initiatedByFrame:decisionHandler:))]
        unsafe fn _webView_requestGeolocationPermissionForOrigin_initiatedByFrame_decisionHandler(
            &self,
            _web_view: &WKWebView,
            origin: &WKSecurityOrigin,
            _frame: &WKFrameInfo,
            decision_handler: &DynBlock<dyn Fn(WKPermissionDecision)>,
        ) {
            let loc_ask = ALLOW_LOCATION_PROMPT.load(Ordering::SeqCst);
            let (origin_key, display_host) = format_wk_origin(origin);
            let Some(mtm) = MainThreadMarker::new() else {
                decision_handler.call((WKPermissionDecision::Deny,));
                return;
            };
            let guard = WkDecisionGuard::new(decision_handler.copy());
            match check_site_permissions_without_prompt(&origin_key, &[("location", loc_ask)]) {
                Some(false) => guard.finish(WKPermissionDecision::Deny),
                Some(true) => {
                    let ok = permissions::ensure_os_location_access_on_main(mtm);
                    guard.finish(if ok {
                        WKPermissionDecision::Grant
                    } else {
                        WKPermissionDecision::Deny
                    });
                }
                None => {
                    let tab_id = Some(self.ivars().tab_id.clone());
                    let origin_for_cb = origin_key.clone();
                    request_site_permission_popover_on_main(
                        tab_id,
                        origin_key,
                        display_host,
                        "location".to_string(),
                        "location".to_string(),
                        Box::new(move |allowed, remember| {
                            if !allowed {
                                guard.finish(WKPermissionDecision::Deny);
                                return;
                            }
                            record_site_permission_grant(&origin_for_cb, &["location"], remember);
                            let ok = MainThreadMarker::new()
                                .map(|m| permissions::ensure_os_location_access_on_main(m))
                                .unwrap_or(false);
                            guard.finish(if ok {
                                WKPermissionDecision::Grant
                            } else {
                                WKPermissionDecision::Deny
                            });
                        }),
                    );
                }
            }
        }

        #[allow(non_snake_case)]
        #[unsafe(method(_webView:requestGeolocationPermissionForFrame:decisionHandler:))]
        unsafe fn _webView_requestGeolocationPermissionForFrame_decisionHandler(
            &self,
            _web_view: &WKWebView,
            frame: &WKFrameInfo,
            decision_handler: &DynBlock<dyn Fn(Bool)>,
        ) {
            let loc_ask = ALLOW_LOCATION_PROMPT.load(Ordering::SeqCst);
            let origin = frame.securityOrigin();
            let (origin_key, display_host) = format_wk_origin(&origin);
            let Some(mtm) = MainThreadMarker::new() else {
                decision_handler.call((Bool::NO,));
                return;
            };
            let guard = BoolDecisionGuard::new(decision_handler.copy());
            match check_site_permissions_without_prompt(&origin_key, &[("location", loc_ask)]) {
                Some(false) => guard.finish(false),
                Some(true) => {
                    guard.finish(permissions::ensure_os_location_access_on_main(mtm));
                }
                None => {
                    let tab_id = Some(self.ivars().tab_id.clone());
                    let origin_for_cb = origin_key.clone();
                    request_site_permission_popover_on_main(
                        tab_id,
                        origin_key,
                        display_host,
                        "location".to_string(),
                        "location".to_string(),
                        Box::new(move |allowed, remember| {
                            if !allowed {
                                guard.finish(false);
                                return;
                            }
                            record_site_permission_grant(&origin_for_cb, &["location"], remember);
                            let ok = MainThreadMarker::new()
                                .map(|m| permissions::ensure_os_location_access_on_main(m))
                                .unwrap_or(false);
                            guard.finish(ok);
                        }),
                    );
                }
            }
        }

        #[allow(non_snake_case)]
        #[unsafe(method(_webView:requestNotificationPermissionForSecurityOrigin:decisionHandler:))]
        unsafe fn _webView_requestNotificationPermissionForSecurityOrigin_decisionHandler(
            &self,
            _web_view: &WKWebView,
            origin: &WKSecurityOrigin,
            decision_handler: &DynBlock<dyn Fn(Bool)>,
        ) {
            let notif_ask = ALLOW_NOTIFICATIONS_PROMPT.load(Ordering::SeqCst);
            let (origin_key, display_host) = format_wk_origin(origin);
            let Some(mtm) = MainThreadMarker::new() else {
                decision_handler.call((Bool::NO,));
                return;
            };
            let guard = BoolDecisionGuard::new(decision_handler.copy());
            match check_site_permissions_without_prompt(&origin_key, &[("notifications", notif_ask)]) {
                Some(false) => guard.finish(false),
                Some(true) => {
                    permissions::ensure_os_notification_access_on_main(
                        mtm,
                        Box::new(move |os_ok| {
                            guard.finish(os_ok);
                        }),
                    );
                }
                None => {
                    let tab_id = Some(self.ivars().tab_id.clone());
                    let origin_for_cb = origin_key.clone();
                    request_site_permission_popover_on_main(
                        tab_id,
                        origin_key,
                        display_host,
                        "notifications".to_string(),
                        "notifications".to_string(),
                        Box::new(move |allowed, remember| {
                            if !allowed {
                                guard.finish(false);
                                return;
                            }
                            record_site_permission_grant(&origin_for_cb, &["notifications"], remember);
                            if let Some(mtm_now) = MainThreadMarker::new() {
                                permissions::ensure_os_notification_access_on_main(
                                    mtm_now,
                                    Box::new(move |os_ok| {
                                        guard.finish(os_ok);
                                    }),
                                );
                            } else {
                                guard.finish(false);
                            }
                        }),
                    );
                }
            }
        }

        #[allow(non_snake_case)]
        #[unsafe(method(_webView:queryPermission:forOrigin:completionHandler:))]
        unsafe fn _webView_queryPermission_forOrigin_completionHandler(
            &self,
            _web_view: &WKWebView,
            name: &NSString,
            origin: &WKSecurityOrigin,
            completion_handler: &DynBlock<dyn Fn(WKPermissionDecision)>,
        ) {
            let (origin_key, _) = format_wk_origin(origin);
            let norm = permissions::normalize_perm_key(&name.to_string());
            let decision = match norm {
                "camera" => evaluate_site_permission_decision(
                    &origin_key,
                    "camera",
                    ALLOW_CAMERA_PROMPT.load(Ordering::SeqCst),
                ),
                "microphone" => evaluate_site_permission_decision(
                    &origin_key,
                    "microphone",
                    ALLOW_MIC_PROMPT.load(Ordering::SeqCst),
                ),
                "location" => evaluate_site_permission_decision(
                    &origin_key,
                    "location",
                    ALLOW_LOCATION_PROMPT.load(Ordering::SeqCst),
                ),
                "notifications" => evaluate_site_permission_decision(
                    &origin_key,
                    "notifications",
                    ALLOW_NOTIFICATIONS_PROMPT.load(Ordering::SeqCst),
                ),
                _ => WKPermissionDecision::Prompt,
            };
            completion_handler.call((decision,));
        }
    }
);

impl WbWebViewUIDelegate {
    fn new(
        mtm: MainThreadMarker,
        tab_id: String,
        original: Option<Retained<ProtocolObject<dyn WKUIDelegate>>>,
    ) -> Retained<Self> {
        let alloc = mtm
            .alloc::<WbWebViewUIDelegate>()
            .set_ivars(WbWebViewUIDelegateIvars { tab_id, original });
        unsafe { msg_send![super(alloc), init] }
    }
}

unsafe fn make_js_alert(
    mtm: MainThreadMarker,
    frame: &WKFrameInfo,
    body: &NSString,
) -> Retained<NSAlert> {
    let host = frame
        .securityOrigin()
        .host()
        .to_string();
    let clean_host = host.trim();
    let title = if clean_host.is_empty()
        || clean_host == "127.0.0.1"
        || clean_host == "localhost"
    {
        "Navigator".to_string()
    } else {
        format!("{clean_host} says")
    };
    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Informational);
    alert.setMessageText(&NSString::from_str(&title));
    alert.setInformativeText(body);
    alert
}

struct WbWebViewNavigationDelegateIvars {
    label: String,
    original: Option<Retained<ProtocolObject<dyn WKNavigationDelegate>>>,
    crash_recoveries: RefCell<(u32, std::time::Instant)>,
    sw_recoveries: RefCell<(u32, std::time::Instant)>,
    last_main_url: RefCell<Option<String>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = WbWebViewNavigationDelegateIvars]
    struct WbWebViewNavigationDelegate;

    unsafe impl NSObjectProtocol for WbWebViewNavigationDelegate {}

    #[allow(non_snake_case)]
    unsafe impl WKNavigationDelegate for WbWebViewNavigationDelegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        unsafe fn webView_decidePolicyForNavigationAction_decisionHandler(
            &self,
            web_view: &WKWebView,
            navigation_action: &WKNavigationAction,
            decision_handler: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            let should_download = navigation_action
                .respondsToSelector(sel!(shouldPerformDownload))
                && navigation_action.shouldPerformDownload();
            let nav_type = navigation_action.navigationType();

            let is_main_frame = navigation_action
                .targetFrame()
                .map(|f| f.isMainFrame())
                .unwrap_or(false);
            let action_url = navigation_action
                .request()
                .URL()
                .and_then(|u| u.absoluteString())
                .map(|s| s.to_string())
                .unwrap_or_default();

            if is_main_frame
                && (action_url.starts_with("http://")
                    || action_url.starts_with("https://")
                    || action_url.starts_with("webkit-extension://")
                    || action_url.starts_with("safari-web-extension://"))
            {
                *self.ivars().last_main_url.borrow_mut() = Some(action_url.clone());
            }

            // Handle Safe Browsing warning "Go Back to Safety" button.
            if action_url.starts_with("navigator-sb-back://") {
                if web_view.canGoBack() {
                    let _ = web_view.goBack();
                } else if let Some(ns_blank) = NSURL::URLWithString(&NSString::from_str("about:blank")) {
                    let req = NSURLRequest::requestWithURL(&ns_blank);
                    let _ = web_view.loadRequest(&req);
                }
                decision_handler.call((WKNavigationActionPolicy::Cancel,));
                return;
            }

            // Handle Safe Browsing warning "Visit anyway (unsafe)" override link.
            if let Some(encoded_target) = action_url.strip_prefix("navigator-sb-allow://") {
                let decoded = percent_encoding::percent_decode_str(encoded_target)
                    .decode_utf8_lossy()
                    .to_string();
                if let Ok(parsed) = Url::parse(&decoded) {
                    if matches!(parsed.scheme(), "http" | "https") {
                        if let Some(host) = parsed.host_str() {
                            crate::safebrowsing::allow_host_for_session(host);
                        }
                        if let Some(ns_url) =
                            NSURL::URLWithString(&NSString::from_str(parsed.as_str()))
                        {
                            let req = NSURLRequest::requestWithURL(&ns_url);
                            let _ = web_view.loadRequest(&req);
                        }
                    }
                }
                decision_handler.call((WKNavigationActionPolicy::Cancel,));
                return;
            }

            // Handle HTTPS-Only Mode "Continue to HTTP Site" opt-in link.
            if let Some(encoded_http) = action_url.strip_prefix("navigator-https-allow://") {
                let decoded = percent_encoding::percent_decode_str(encoded_http)
                    .decode_utf8_lossy()
                    .to_string();
                if let Ok(parsed) = Url::parse(&decoded) {
                    if parsed.scheme() == "http" {
                        if let Some(host) = parsed.host_str() {
                            https_http_exceptions()
                                .lock()
                                .unwrap()
                                .insert(host.to_ascii_lowercase());
                        }
                        https_upgrade_attempts()
                            .lock()
                            .unwrap()
                            .remove(&self.ivars().label);
                        if let Some(ns_url) = NSURL::URLWithString(&NSString::from_str(parsed.as_str())) {
                            let req = NSURLRequest::requestWithURL(&ns_url);
                            let _ = web_view.loadRequest(&req);
                        }
                    }
                }
                decision_handler.call((WKNavigationActionPolicy::Cancel,));
                return;
            }

            // Always allow WebKit extension scheme and local file:// navigations (e.g.
            // built-in PDF viewer tabs) directly so wry/Tauri's default navigation
            // delegate never rejects them.
            if action_url.starts_with("webkit-extension://")
                || action_url.starts_with("safari-web-extension://")
                || action_url.starts_with("file://")
            {
                decision_handler.call((WKNavigationActionPolicy::Allow,));
                return;
            }

            // Phishing / Malware Safe Browsing: check top-level navigations locally before loading.
            if is_main_frame
                && (action_url.starts_with("http://") || action_url.starts_with("https://"))
            {
                if let Some(verdict) = crate::safebrowsing::check_navigation_url(&action_url) {
                    let html =
                        crate::safebrowsing::build_safe_browsing_warning_html(&action_url, &verdict);
                    let ns_html = NSString::from_str(&html);
                    let base = NSURL::URLWithString(&NSString::from_str(&action_url));
                    let _ = web_view.loadHTMLString_baseURL(&ns_html, base.as_deref());
                    decision_handler.call((WKNavigationActionPolicy::Cancel,));
                    return;
                }
            }

            // HTTPS-Only Mode: automatically upgrade top-level HTTP navigations for non-local hosts.
            if is_main_frame
                && HTTPS_ONLY_ENABLED.load(Ordering::SeqCst)
                && action_url.starts_with("http://")
            {
                if let Ok(mut parsed) = Url::parse(&action_url) {
                    if let Some(host) = parsed.host_str() {
                        let host_lower = host.to_ascii_lowercase();
                        let allowed = is_local_or_private_host(&host_lower)
                            || https_http_exceptions().lock().unwrap().contains(&host_lower);
                        if !allowed {
                            let orig_http = action_url.clone();
                            let _ = parsed.set_scheme("https");
                            if let Some(ns_url) =
                                NSURL::URLWithString(&NSString::from_str(parsed.as_str()))
                            {
                                https_upgrade_attempts()
                                    .lock()
                                    .unwrap()
                                    .insert(self.ivars().label.clone(), orig_http);
                                let req = NSURLRequest::requestWithURL(&ns_url);
                                let _ = web_view.loadRequest(&req);
                                decision_handler.call((WKNavigationActionPolicy::Cancel,));
                                return;
                            }
                        }
                    }
                }
            }

            // Only honor shouldPerformDownload on explicit user link clicks (<a download>).
            // Programmatic loads (URL bar), reloads, and redirects should never silently
            // hijack a webpage into an HTML download.
            if should_download {
                if nav_type != WKNavigationType::LinkActivated {
                    decision_handler.call((WKNavigationActionPolicy::Allow,));
                    return;
                }
                let act_url = navigation_action
                    .request()
                    .URL()
                    .and_then(|u| u.absoluteString())
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                if act_url.starts_with("http://") || act_url.starts_with("https://") {
                    let referer = web_view
                        .URL()
                        .and_then(|u| u.absoluteString())
                        .map(|s| s.to_string());
                    if notify_http_download(
                        &self.ivars().label,
                        &act_url,
                        None,
                        referer,
                        is_main_frame,
                    ) {
                        decision_handler.call((WKNavigationActionPolicy::Cancel,));
                        return;
                    }
                }
            }

            if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webView:decidePolicyForNavigationAction:decisionHandler:)) {
                    WKNavigationDelegate::webView_decidePolicyForNavigationAction_decisionHandler(
                        &**orig,
                        web_view,
                        navigation_action,
                        decision_handler,
                    );
                    return;
                }
            }
            decision_handler.call((WKNavigationActionPolicy::Allow,));
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        unsafe fn webView_decidePolicyForNavigationResponse_decisionHandler(
            &self,
            web_view: &WKWebView,
            navigation_response: &WKNavigationResponse,
            decision_handler: &DynBlock<dyn Fn(WKNavigationResponsePolicy)>,
        ) {
            let can_show = navigation_response.canShowMIMEType();
            let is_main = navigation_response.isForMainFrame();
            // WebKit on macOS can deliver a nil -[WKNavigationResponse response] with
            // canShowMIMEType == false when a site's Service Worker (e.g. YouTube sw.js)
            // intercepts a navigation. Read it as Option so we never panic or convert the
            // page into a download, and self-heal by purging stale Service Worker
            // registrations and reloading once.
            let resp_opt: Option<Retained<NSURLResponse>> =
                msg_send![navigation_response, response];
            let Some(resp) = resp_opt else {
                decision_handler.call((WKNavigationResponsePolicy::Cancel,));
                if is_main {
                    let should_recover = {
                        let mut st = self.ivars().sw_recoveries.borrow_mut();
                        let now = std::time::Instant::now();
                        if now.duration_since(st.1) > std::time::Duration::from_secs(15) {
                            st.0 = 0;
                            st.1 = now;
                        }
                        if st.0 < 1 {
                            st.0 += 1;
                            true
                        } else {
                            false
                        }
                    };
                    if should_recover {
                        let target_url = self
                            .ivars()
                            .last_main_url
                            .borrow()
                            .clone()
                            .or_else(|| {
                                web_view
                                    .URL()
                                    .and_then(|u| u.absoluteString())
                                    .map(|s| s.to_string())
                                    .filter(|u| {
                                        u.starts_with("http://") || u.starts_with("https://")
                                    })
                            });
                        let target_host = target_url
                            .as_deref()
                            .and_then(|u| Url::parse(u).ok())
                            .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
                            .unwrap_or_default();
                        let wk_retained = web_view.retain();
                        let store = web_view.configuration().websiteDataStore();
                        let sw_types = NSSet::setWithArray(&NSArray::from_slice(&[
                            WKWebsiteDataTypeServiceWorkerRegistrations,
                        ]));
                        let reload_target = target_url.clone();
                        let store_for_remove = store.clone();
                        let types_for_remove = sw_types.clone();
                        let fetch_block = RcBlock::new(
                            move |records: NonNull<NSArray<WKWebsiteDataRecord>>| {
                                let arr = records.as_ref();
                                let mut matched: Vec<Retained<WKWebsiteDataRecord>> = Vec::new();
                                if !target_host.is_empty() {
                                    for i in 0..arr.count() {
                                        let rec = arr.objectAtIndex(i);
                                        let name = rec.displayName().to_string().to_ascii_lowercase();
                                        if target_host == name
                                            || target_host.ends_with(&format!(".{name}"))
                                        {
                                            matched.push(rec);
                                        }
                                    }
                                }
                                let wk_after = wk_retained.clone();
                                let url_after = reload_target.clone();
                                let done_block = RcBlock::new(move || {
                                    if let Some(url_str) = url_after.as_deref() {
                                        if let Some(ns_url) =
                                            NSURL::URLWithString(&NSString::from_str(url_str))
                                        {
                                            let req = NSURLRequest::requestWithURL(&ns_url);
                                            let _ = wk_after.loadRequest(&req);
                                            return;
                                        }
                                    }
                                    let _ = wk_after.reloadFromOrigin();
                                });
                                if !matched.is_empty() {
                                    let refs: Vec<&WKWebsiteDataRecord> =
                                        matched.iter().map(|r| &**r).collect();
                                    let to_remove = NSArray::from_slice(&refs);
                                    store_for_remove
                                        .removeDataOfTypes_forDataRecords_completionHandler(
                                            &types_for_remove,
                                            &to_remove,
                                            &done_block,
                                        );
                                } else {
                                    let since = NSDate::distantPast();
                                    store_for_remove
                                        .removeDataOfTypes_modifiedSince_completionHandler(
                                            &types_for_remove,
                                            &since,
                                            &done_block,
                                        );
                                }
                            },
                        );
                        store.fetchDataRecordsOfTypes_completionHandler(&sw_types, &fetch_block);
                    } else {
                        notify_navigation_idle(&self.ivars().label);
                    }
                }
                return;
            };
            let resp_url_str = resp
                .URL()
                .and_then(|u| u.absoluteString())
                .map(|s| s.to_string())
                .unwrap_or_default();
            if resp_url_str.starts_with("webkit-extension://")
                || resp_url_str.starts_with("safari-web-extension://")
            {
                decision_handler.call((WKNavigationResponsePolicy::Allow,));
                return;
            }

            let mime_raw = resp.MIMEType().map(|s| s.to_string()).unwrap_or_default();
            let mime_base = mime_raw
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase();
            let expected_len = resp.expectedContentLength();

            let (status_code, is_attachment) =
                if let Some(http) = resp.downcast_ref::<NSHTTPURLResponse>() {
                    let cd = http
                        .valueForHTTPHeaderField(&NSString::from_str("Content-Disposition"))
                        .map(|s| s.to_string())
                        .unwrap_or_default();
                    let attachment = cd
                        .split(';')
                        .next()
                        .is_some_and(|kind| kind.trim().eq_ignore_ascii_case("attachment"));
                    (http.statusCode(), attachment)
                } else {
                    (200, false)
                };

            // 1. Never convert HTTP redirects (e.g. youtube.com 301 application/binary)
            //    or empty/error responses into downloads.
            if (300..400).contains(&status_code)
                || status_code == 204
                || status_code == 205
                || status_code >= 400
            {
                decision_handler.call((WKNavigationResponsePolicy::Allow,));
                return;
            }

            // 2. Explicit Content-Disposition: attachment on a 2xx response -> download.
            if is_attachment {
                let resp_url = resp
                    .URL()
                    .and_then(|u| u.absoluteString())
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                if resp_url.starts_with("http://") || resp_url.starts_with("https://") {
                    let suggested = resp.suggestedFilename().map(|s| s.to_string());
                    let referer = web_view
                        .URL()
                        .and_then(|u| u.absoluteString())
                        .map(|s| s.to_string());
                    if notify_http_download(
                        &self.ivars().label,
                        &resp_url,
                        suggested,
                        referer,
                        is_main,
                    ) {
                        decision_handler.call((WKNavigationResponsePolicy::Cancel,));
                        return;
                    }
                }
                decision_handler.call((WKNavigationResponsePolicy::Download,));
                return;
            }

            // 3. Always display HTML documents unless explicitly marked as attachment.
            if matches!(mime_base.as_str(), "text/html" | "application/xhtml+xml") {
                if is_main {
                    set_tab_pdf_mime(&self.ivars().label, false);
                }
                decision_handler.call((WKNavigationResponsePolicy::Allow,));
                return;
            }

            // 3b. Render PDFs inline via WebKit's built-in PDF viewer unless marked attachment.
            if matches!(
                mime_base.as_str(),
                "application/pdf" | "application/x-pdf" | "text/pdf"
            ) {
                if is_main {
                    set_tab_pdf_mime(&self.ivars().label, true);
                }
                decision_handler.call((WKNavigationResponsePolicy::Allow,));
                return;
            }

            // 4. Non-displayable MIME types -> download for main-frame navigations, but never
            //    convert non-attachment hidden subframe probes (e.g. Google/YouTube RPC/binary
            //    iframes) or zero-byte probes into spurious file downloads.
            if !can_show {
                let is_probe_mime = matches!(
                    mime_base.as_str(),
                    "application/binary"
                        | "application/json"
                        | "application/javascript"
                        | "text/javascript"
                        | "application/x-javascript"
                        | "application/x-protobuf"
                        | "text/event-stream"
                        | ""
                );
                if (!is_main && (is_probe_mime || expected_len == 0))
                    || (mime_base == "application/binary" && expected_len == 0)
                {
                    decision_handler.call((WKNavigationResponsePolicy::Cancel,));
                    return;
                }
                let resp_url = resp
                    .URL()
                    .and_then(|u| u.absoluteString())
                    .map(|s| s.to_string())
                    .unwrap_or_default();
                if resp_url.starts_with("http://") || resp_url.starts_with("https://") {
                    let suggested = resp.suggestedFilename().map(|s| s.to_string());
                    let referer = web_view
                        .URL()
                        .and_then(|u| u.absoluteString())
                        .map(|s| s.to_string());
                    if notify_http_download(
                        &self.ivars().label,
                        &resp_url,
                        suggested,
                        referer,
                        is_main,
                    ) {
                        decision_handler.call((WKNavigationResponsePolicy::Cancel,));
                        return;
                    }
                }
                decision_handler.call((WKNavigationResponsePolicy::Download,));
                return;
            }

            decision_handler.call((WKNavigationResponsePolicy::Allow,));
        }

        #[unsafe(method(webView:didStartProvisionalNavigation:))]
        unsafe fn webView_didStartProvisionalNavigation(
            &self,
            web_view: &WKWebView,
            navigation: Option<&WKNavigation>,
        ) {
            if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webView:didStartProvisionalNavigation:)) {
                    WKNavigationDelegate::webView_didStartProvisionalNavigation(
                        &**orig,
                        web_view,
                        navigation,
                    );
                }
            }
        }

        #[unsafe(method(webView:didCommitNavigation:))]
        unsafe fn webView_didCommitNavigation(
            &self,
            web_view: &WKWebView,
            navigation: Option<&WKNavigation>,
        ) {
            if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webView:didCommitNavigation:)) {
                    WKNavigationDelegate::webView_didCommitNavigation(
                        &**orig,
                        web_view,
                        navigation,
                    );
                }
            }
            notify_nav_history_state(
                &self.ivars().label,
                web_view.canGoBack(),
                web_view.canGoForward(),
            );
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        unsafe fn webView_didFinishNavigation(
            &self,
            web_view: &WKWebView,
            navigation: Option<&WKNavigation>,
        ) {
            if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webView:didFinishNavigation:)) {
                    WKNavigationDelegate::webView_didFinishNavigation(
                        &**orig,
                        web_view,
                        navigation,
                    );
                }
            }
            https_upgrade_attempts()
                .lock()
                .unwrap()
                .remove(&self.ivars().label);
            notify_nav_history_state(
                &self.ivars().label,
                web_view.canGoBack(),
                web_view.canGoForward(),
            );
            if !web_view.isLoading() {
                notify_navigation_idle(&self.ivars().label);
            }
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        unsafe fn webView_didFailProvisionalNavigation_withError(
            &self,
            web_view: &WKWebView,
            navigation: Option<&WKNavigation>,
            error: &NSError,
        ) {
            if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webView:didFailProvisionalNavigation:withError:)) {
                    WKNavigationDelegate::webView_didFailProvisionalNavigation_withError(
                        &**orig,
                        web_view,
                        navigation,
                        error,
                    );
                }
            }
            if !web_view.isLoading() {
                notify_navigation_idle(&self.ivars().label);
            }

            // Render a friendly built-in error page for real provisional navigation failures
            // (ignore user cancellations -999, policy-change interrupts 102, and plugin loads 204).
            let code = error.code();
            if code != -999 && code != 102 && code != 204 {
                if let Some(orig_http) = https_upgrade_attempts()
                    .lock()
                    .unwrap()
                    .remove(&self.ivars().label)
                {
                    let desc = error.localizedDescription().to_string();
                    let html = build_https_only_warning_html(&orig_http, &desc);
                    let ns_html = NSString::from_str(&html);
                    let base_url = NSURL::URLWithString(&NSString::from_str(&orig_http));
                    let _ = web_view.loadHTMLString_baseURL(&ns_html, base_url.as_deref());
                    return;
                }
                let failing_url = self
                    .ivars()
                    .last_main_url
                    .borrow()
                    .clone()
                    .or_else(|| {
                        web_view
                            .URL()
                            .and_then(|u| u.absoluteString())
                            .map(|s| s.to_string())
                    })
                    .unwrap_or_default();
                if failing_url.starts_with("http://") || failing_url.starts_with("https://") {
                    let desc = error.localizedDescription().to_string();
                    let html = build_navigation_error_html(&failing_url, code, &desc);
                    let ns_html = NSString::from_str(&html);
                    let base_url = NSURL::URLWithString(&NSString::from_str(&failing_url));
                    let _ = web_view.loadHTMLString_baseURL(&ns_html, base_url.as_deref());
                }
            }
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        unsafe fn webView_didFailNavigation_withError(
            &self,
            web_view: &WKWebView,
            navigation: Option<&WKNavigation>,
            error: &NSError,
        ) {
            if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webView:didFailNavigation:withError:)) {
                    WKNavigationDelegate::webView_didFailNavigation_withError(
                        &**orig,
                        web_view,
                        navigation,
                        error,
                    );
                }
            }
            if !web_view.isLoading() {
                notify_navigation_idle(&self.ivars().label);
            }
        }

        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        unsafe fn webView_navigationAction_didBecomeDownload(
            &self,
            web_view: &WKWebView,
            navigation_action: &WKNavigationAction,
            download: &WKDownload,
        ) {
            if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webView:navigationAction:didBecomeDownload:)) {
                    WKNavigationDelegate::webView_navigationAction_didBecomeDownload(
                        &**orig,
                        web_view,
                        navigation_action,
                        download,
                    );
                }
            }
            if !web_view.isLoading() {
                notify_navigation_idle(&self.ivars().label);
            }
        }

        #[unsafe(method(webView:navigationResponse:didBecomeDownload:))]
        unsafe fn webView_navigationResponse_didBecomeDownload(
            &self,
            web_view: &WKWebView,
            navigation_response: &WKNavigationResponse,
            download: &WKDownload,
        ) {
            if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webView:navigationResponse:didBecomeDownload:)) {
                    WKNavigationDelegate::webView_navigationResponse_didBecomeDownload(
                        &**orig,
                        web_view,
                        navigation_response,
                        download,
                    );
                }
            }
            if !web_view.isLoading() {
                notify_navigation_idle(&self.ivars().label);
            }
        }

        #[unsafe(method(webView:didReceiveAuthenticationChallenge:completionHandler:))]
        unsafe fn webView_didReceiveAuthenticationChallenge_completionHandler(
            &self,
            web_view: &WKWebView,
            challenge: *mut AnyObject,
            completion_handler: &DynBlock<dyn Fn(isize, *mut AnyObject)>,
        ) {
            if challenge.is_null() {
                completion_handler.call((1, std::ptr::null_mut()));
                return;
            }
            let ps: *mut AnyObject = msg_send![challenge, protectionSpace];
            if ps.is_null() {
                completion_handler.call((1, std::ptr::null_mut()));
                return;
            }
            let method_ns: Option<Retained<NSString>> = msg_send![ps, authenticationMethod];
            let method = method_ns.map(|s| s.to_string()).unwrap_or_default();
            let host_ns: Option<Retained<NSString>> = msg_send![ps, host];
            let host = host_ns.map(|s| s.to_string()).unwrap_or_default();
            let port: isize = msg_send![ps, port];

            if method == "NSURLAuthenticationMethodServerTrust" {
                let server_trust: *mut std::ffi::c_void = msg_send![ps, serverTrust];
                if server_trust.is_null() {
                    completion_handler.call((1, std::ptr::null_mut()));
                    return;
                }
                let host_key = format!("{}:{port}", host.to_ascii_lowercase());
                let already_accepted = accepted_cert_hosts().lock().unwrap().contains(&host_key);
                if already_accepted {
                    if let Some(cred_cls) = AnyClass::get(c"NSURLCredential") {
                        let cred: Option<Retained<AnyObject>> =
                            msg_send![cred_cls, credentialForTrust: server_trust];
                        if let Some(cred) = cred {
                            completion_handler
                                .call((0, Retained::as_ptr(&cred) as *mut AnyObject));
                            return;
                        }
                    }
                    completion_handler.call((1, std::ptr::null_mut()));
                    return;
                }
                let trusted = SecTrustEvaluateWithError(server_trust, std::ptr::null_mut());
                if trusted {
                    completion_handler.call((1, std::ptr::null_mut()));
                    return;
                }
                let proceed = MainThreadMarker::new()
                    .map(|mtm| show_ssl_warning_nsalert(mtm, &host))
                    .unwrap_or(false);
                if proceed {
                    accepted_cert_hosts().lock().unwrap().insert(host_key);
                    if let Some(cred_cls) = AnyClass::get(c"NSURLCredential") {
                        let cred: Option<Retained<AnyObject>> =
                            msg_send![cred_cls, credentialForTrust: server_trust];
                        if let Some(cred) = cred {
                            completion_handler
                                .call((0, Retained::as_ptr(&cred) as *mut AnyObject));
                            return;
                        }
                    }
                }
                completion_handler.call((2, std::ptr::null_mut()));
                return;
            }

            if method == "NSURLAuthenticationMethodHTTPBasic"
                || method == "NSURLAuthenticationMethodHTTPDigest"
            {
                let realm_ns: Option<Retained<NSString>> = msg_send![ps, realm];
                let realm = realm_ns.map(|s| s.to_string()).unwrap_or_default();
                let fail_count: isize = msg_send![challenge, previousFailureCount];
                let creds = MainThreadMarker::new()
                    .and_then(|mtm| show_http_auth_nsalert(mtm, &host, &realm, fail_count > 0));
                if let Some((user, pass)) = creds {
                    if let Some(cred_cls) = AnyClass::get(c"NSURLCredential") {
                        let ns_user = NSString::from_str(&user);
                        let ns_pass = NSString::from_str(&pass);
                        let cred: Option<Retained<AnyObject>> = msg_send![
                            cred_cls,
                            credentialWithUser: &*ns_user,
                            password: &*ns_pass,
                            persistence: 1isize
                        ];
                        if let Some(cred) = cred {
                            completion_handler
                                .call((0, Retained::as_ptr(&cred) as *mut AnyObject));
                            return;
                        }
                    }
                }
                completion_handler.call((2, std::ptr::null_mut()));
                return;
            }

            if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webView:didReceiveAuthenticationChallenge:completionHandler:)) {
                    let _: () = msg_send![
                        &**orig,
                        webView: web_view,
                        didReceiveAuthenticationChallenge: challenge,
                        completionHandler: completion_handler
                    ];
                    return;
                }
            }
            completion_handler.call((1, std::ptr::null_mut()));
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        unsafe fn webViewWebContentProcessDidTerminate(&self, web_view: &WKWebView) {
            if let Some(orig) = self.ivars().original.as_ref() {
                if orig.respondsToSelector(sel!(webViewWebContentProcessDidTerminate:)) {
                    WKNavigationDelegate::webViewWebContentProcessDidTerminate(
                        &**orig,
                        web_view,
                    );
                }
            }
            // Do not auto-reload if the user explicitly ended this tab's process from Performance Monitor.
            if consume_intentionally_terminated_tab(&self.ivars().label) {
                notify_navigation_idle(&self.ivars().label);
                return;
            }
            // Recover from blank white screen if WebKit's WebContent process crashed
            let should_reload = {
                let mut st = self.ivars().crash_recoveries.borrow_mut();
                let now = std::time::Instant::now();
                if now.duration_since(st.1) > std::time::Duration::from_secs(15) {
                    st.0 = 0;
                    st.1 = now;
                }
                if st.0 < 2 {
                    st.0 += 1;
                    true
                } else {
                    false
                }
            };
            if should_reload {
                let fallback = self.ivars().last_main_url.borrow().clone();
                reload_wk_webview_on_main(web_view, fallback.as_deref());
            } else {
                notify_navigation_idle(&self.ivars().label);
            }
        }
    }
);

impl WbWebViewNavigationDelegate {
    fn new(
        mtm: MainThreadMarker,
        label: String,
        original: Option<Retained<ProtocolObject<dyn WKNavigationDelegate>>>,
        initial_url: Option<String>,
    ) -> Retained<Self> {
        let alloc = mtm
            .alloc::<WbWebViewNavigationDelegate>()
            .set_ivars(WbWebViewNavigationDelegateIvars {
                label,
                original,
                crash_recoveries: RefCell::new((0, std::time::Instant::now())),
                sw_recoveries: RefCell::new((0, std::time::Instant::now())),
                last_main_url: RefCell::new(initial_url),
            });
        unsafe { msg_send![super(alloc), init] }
    }
}

thread_local! {
    static UI_DELEGATES: RefCell<HashMap<String, Retained<WbWebViewUIDelegate>>> = RefCell::new(HashMap::new());
    static NAV_DELEGATES: RefCell<HashMap<String, Retained<WbWebViewNavigationDelegate>>> = RefCell::new(HashMap::new());
    pub(super) static HIDE_OBSERVERS: RefCell<Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>> = const { RefCell::new(Vec::new()) };
    static SHARED_PRIVATE_DATA_STORE: RefCell<Option<Retained<WKWebsiteDataStore>>> =
        const { RefCell::new(None) };
    static SHARED_EPHEMERAL_DATA_STORE: RefCell<Option<Retained<WKWebsiteDataStore>>> =
        const { RefCell::new(None) };
    static PREWARM_WEBVIEW: RefCell<Option<Retained<WKWebView>>> = const { RefCell::new(None) };
}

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

pub fn list_website_data_domains_native(
    app: &tauri::AppHandle,
) -> tokio::sync::oneshot::Receiver<Vec<String>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = app.run_on_main_thread(move || {
        let Some(mtm) = MainThreadMarker::new() else {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(Vec::new());
            }
            return;
        };
        unsafe {
            let store = WKWebsiteDataStore::defaultDataStore(mtm);
            let data_types = WKWebsiteDataStore::allWebsiteDataTypes(mtm);
            let tx_block = tx_cell.clone();
            let block = RcBlock::new(
                move |records: NonNull<NSArray<WKWebsiteDataRecord>>| {
                    let arr = records.as_ref();
                    let mut domains: Vec<String> = Vec::new();
                    for i in 0..arr.count() {
                        let rec = arr.objectAtIndex(i);
                        let name = rec.displayName().to_string().trim().to_string();
                        if !name.is_empty()
                            && !domains.iter().any(|d| d.eq_ignore_ascii_case(&name))
                        {
                            domains.push(name);
                        }
                    }
                    domains.sort_by_key(|d| d.to_ascii_lowercase());
                    if let Some(sender) = tx_block.lock().unwrap().take() {
                        let _ = sender.send(domains);
                    }
                },
            );
            store.fetchDataRecordsOfTypes_completionHandler(&data_types, &block);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(Vec::new());
        }
    }
    rx
}

pub fn detected_safari_version() -> &'static str {
    static VERSION: OnceLock<String> = OnceLock::new();
    VERSION.get_or_init(|| {
        unsafe {
            let path = NSString::from_str("/Applications/Safari.app");
            if let Some(bundle) = NSBundle::bundleWithPath(&path) {
                let key = NSString::from_str("CFBundleShortVersionString");
                let val_opt: Option<Retained<AnyObject>> =
                    msg_send![&*bundle, objectForInfoDictionaryKey: &*key];
                if let Some(val) = val_opt {
                    let desc: Retained<NSString> = msg_send![&*val, description];
                    let ver = desc.to_string().trim().to_string();
                    if !ver.is_empty()
                        && ver.len() <= 24
                        && ver.chars().all(|c| c.is_ascii_digit() || c == '.')
                    {
                        return ver;
                    }
                }
            }
        }
        "18.6".to_string()
    })
}

pub fn safari_application_name_for_ua() -> &'static str {
    static APP_NAME: OnceLock<String> = OnceLock::new();
    APP_NAME.get_or_init(|| format!("Version/{} Safari/605.1.15", detected_safari_version()))
}

pub fn default_safari_ua() -> &'static str {
    static UA: OnceLock<String> = OnceLock::new();
    UA.get_or_init(|| {
        format!(
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/{} Safari/605.1.15",
            detected_safari_version()
        )
    })
}

pub fn clear_service_worker_registrations_native(app: &tauri::AppHandle) {
    // Only purge YouTube's Service Worker registration (known macOS WKWebView nil
    // NSURLResponse offender) so modern web apps (Gemini, Google Workspace, PWAs) keep
    // their Service Workers intact across restarts.
    let _ = app.run_on_main_thread(move || {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        unsafe {
            let store = WKWebsiteDataStore::defaultDataStore(mtm);
            let sw_types = NSSet::setWithArray(&NSArray::from_slice(&[
                WKWebsiteDataTypeServiceWorkerRegistrations,
            ]));
            let store_for_remove = store.clone();
            let types_for_remove = sw_types.clone();
            let fetch_block = RcBlock::new(move |records: NonNull<NSArray<WKWebsiteDataRecord>>| {
                let arr = records.as_ref();
                let mut matched: Vec<Retained<WKWebsiteDataRecord>> = Vec::new();
                for i in 0..arr.count() {
                    let rec = arr.objectAtIndex(i);
                    let name = rec.displayName().to_string().to_ascii_lowercase();
                    if name == "youtube.com" || name.ends_with(".youtube.com") {
                        matched.push(rec);
                    }
                }
                if matched.is_empty() {
                    return;
                }
                let refs: Vec<&WKWebsiteDataRecord> = matched.iter().map(|r| &**r).collect();
                let to_remove = NSArray::from_slice(&refs);
                let done = RcBlock::new(|| {});
                store_for_remove.removeDataOfTypes_forDataRecords_completionHandler(
                    &types_for_remove,
                    &to_remove,
                    &done,
                );
            });
            store.fetchDataRecordsOfTypes_completionHandler(&sw_types, &fetch_block);
        }
    });
}

pub fn clear_website_data_native(
    app: &tauri::AppHandle,
    domains: Option<Vec<String>>,
    cache_only: bool,
) -> tokio::sync::oneshot::Receiver<bool> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = app.run_on_main_thread(move || {
        let Some(mtm) = MainThreadMarker::new() else {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(false);
            }
            return;
        };
        unsafe {
            let store = WKWebsiteDataStore::defaultDataStore(mtm);
            let data_types: Retained<NSSet<NSString>> = if cache_only {
                let arr = NSArray::from_slice(&[
                    WKWebsiteDataTypeDiskCache,
                    WKWebsiteDataTypeMemoryCache,
                ]);
                NSSet::setWithArray(&arr)
            } else {
                WKWebsiteDataStore::allWebsiteDataTypes(mtm)
            };

            match domains {
                None => {
                    let since = NSDate::distantPast();
                    let tx_done = tx_cell.clone();
                    let block = RcBlock::new(move || {
                        if let Some(sender) = tx_done.lock().unwrap().take() {
                            let _ = sender.send(true);
                        }
                    });
                    store.removeDataOfTypes_modifiedSince_completionHandler(
                        &data_types,
                        &since,
                        &block,
                    );
                }
                Some(target_domains) => {
                    let lowered: Vec<String> = target_domains
                        .into_iter()
                        .map(|d| d.to_ascii_lowercase())
                        .collect();
                    let store_for_remove = store.clone();
                    let types_for_remove = data_types.clone();
                    let tx_done = tx_cell.clone();
                    let fetch_block = RcBlock::new(
                        move |records: NonNull<NSArray<WKWebsiteDataRecord>>| {
                            let arr = records.as_ref();
                            let mut matched: Vec<Retained<WKWebsiteDataRecord>> = Vec::new();
                            for i in 0..arr.count() {
                                let rec = arr.objectAtIndex(i);
                                let name = rec.displayName().to_string().to_ascii_lowercase();
                                if lowered
                                    .iter()
                                    .any(|d| name == *d || name.ends_with(&format!(".{d}")))
                                {
                                    matched.push(rec);
                                }
                            }
                            if matched.is_empty() {
                                if let Some(sender) = tx_done.lock().unwrap().take() {
                                    let _ = sender.send(true);
                                }
                                return;
                            }
                            let refs: Vec<&WKWebsiteDataRecord> =
                                matched.iter().map(|r| &**r).collect();
                            let to_remove = NSArray::from_slice(&refs);
                            let tx_final = tx_done.clone();
                            let remove_block = RcBlock::new(move || {
                                if let Some(sender) = tx_final.lock().unwrap().take() {
                                    let _ = sender.send(true);
                                }
                            });
                            store_for_remove.removeDataOfTypes_forDataRecords_completionHandler(
                                &types_for_remove,
                                &to_remove,
                                &remove_block,
                            );
                        },
                    );
                    store.fetchDataRecordsOfTypes_completionHandler(&data_types, &fetch_block);
                }
            }
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(false);
        }
    }
    rx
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

unsafe fn ns_url_from_str(url_str: &str) -> Option<Retained<NSURL>> {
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

unsafe fn reload_wk_webview_on_main(wk_ref: &WKWebView, fallback_url: Option<&str>) {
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

pub fn is_webview_non_persistent_native(
    webview: &tauri::Webview,
) -> tokio::sync::oneshot::Receiver<bool> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        let non_persistent = if !wk.is_null() {
            let wk_ref = &*wk;
            let config = wk_ref.configuration();
            let store = config.websiteDataStore();
            !store.isPersistent()
        } else {
            false
        };
        if let Some(sender) = tx_cell.lock().unwrap().take() {
            let _ = sender.send(non_persistent);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(false);
        }
    }
    rx
}

pub fn prompt_site_permission_native(
    app: &tauri::AppHandle,
    tab_id: Option<String>,
    origin: String,
    permission: String,
) -> tokio::sync::oneshot::Receiver<bool> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = app.run_on_main_thread(move || unsafe {
        if let Some(saved) = lookup_saved_site_permission(&origin, &permission) {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(saved == "allow");
            }
            return;
        }
        if permissions::is_session_permission_allowed(&origin, &permission) {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(true);
            }
            return;
        }
        let host = Url::parse(&origin)
            .ok()
            .and_then(|u| u.host_str().map(|h| h.to_string()))
            .unwrap_or_else(|| origin.clone());
        let label = match permission.as_str() {
            "location" => "location",
            "notifications" => "notifications",
            "camera" => "camera",
            "microphone" => "microphone",
            _ => permission.as_str(),
        };
        let origin_for_cb = origin.clone();
        let perm_for_cb = permission.clone();
        let tx_for_cb = tx_cell.clone();
        request_site_permission_popover_on_main(
            tab_id,
            origin,
            host,
            permission.clone(),
            label.to_string(),
            Box::new(move |ok, remember| {
                if ok && !origin_for_cb.is_empty() {
                    permissions::mark_session_permission_allowed(&origin_for_cb, &perm_for_cb);
                    if remember {
                        save_site_permission(&origin_for_cb, &perm_for_cb, "allow");
                    }
                }
                if let Some(sender) = tx_for_cb.lock().unwrap().take() {
                    let _ = sender.send(ok);
                }
            }),
        );
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(false);
        }
    }
    rx
}

pub fn get_default_browser_status_native() -> DefaultBrowserStatus {
    let bundle_url = NSBundle::mainBundle().bundleURL();
    let bundle_path = bundle_url.path().map(|p| p.to_string()).unwrap_or_default();
    let is_bundled_app = bundle_path.ends_with(".app");

    let ws = NSWorkspace::sharedWorkspace();
    let probe = NSURL::URLWithString(&NSString::from_str("https://example.com"));
    let current_app_url = probe.and_then(|u| ws.URLForApplicationToOpenURL(&u));
    let current_path = current_app_url
        .as_ref()
        .and_then(|u| u.path())
        .map(|p| p.to_string());
    let current_default_name = current_path.as_ref().and_then(|p| {
        std::path::Path::new(p)
            .file_stem()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string())
    });
    let is_default = is_bundled_app
        && current_path
            .as_deref()
            .map(|p| p.trim_end_matches('/') == bundle_path.trim_end_matches('/'))
            .unwrap_or(false);

    DefaultBrowserStatus {
        is_default,
        is_bundled_app,
        current_default_name,
    }
}

pub fn request_set_default_browser_native(
    app: &tauri::AppHandle,
) -> tokio::sync::oneshot::Receiver<Result<(), String>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = app.run_on_main_thread(move || {
        let bundle_url = NSBundle::mainBundle().bundleURL();
        let bundle_path = bundle_url.path().map(|p| p.to_string()).unwrap_or_default();
        if !bundle_path.ends_with(".app") {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(Err(
                    "Build and open Navigator.app to set it as your macOS default browser."
                        .to_string(),
                ));
            }
            return;
        }
        let ws = NSWorkspace::sharedWorkspace();
        let tx_done = tx_cell.clone();
        let block = RcBlock::new(move |err: *mut NSError| {
            let res = if err.is_null() {
                Ok(())
            } else {
                let msg = unsafe { (&*err).localizedDescription().to_string() };
                Err(msg)
            };
            if let Some(sender) = tx_done.lock().unwrap().take() {
                let _ = sender.send(res);
            }
        });
        ws.setDefaultApplicationAtURL_toOpenURLsWithScheme_completionHandler(
            &bundle_url,
            &NSString::from_str("http"),
            Some(&block),
        );
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(Err("Unable to schedule default browser request.".to_string()));
        }
    }
    rx
}

pub fn register_app_hide_observers<F: Fn() + Send + Sync + 'static>(on_hide: F) {
    let cb = Arc::new(on_hide);
    let center = NSNotificationCenter::defaultCenter();
    let queue = NSOperationQueue::mainQueue();
    for name in unsafe {
        [
            NSApplicationDidHideNotification,
            NSWindowDidMiniaturizeNotification,
        ]
    } {
        let cb_clone = cb.clone();
        let block = RcBlock::new(move |_notif: NonNull<NSNotification>| {
            cb_clone();
        });
        let token = unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(name),
                None,
                Some(&queue),
                &block,
            )
        };
        HIDE_OBSERVERS.with(|list| list.borrow_mut().push(token));
    }
}


pub fn shared_private_website_data_store_on_main(
    mtm: MainThreadMarker,
) -> Retained<WKWebsiteDataStore> {
    SHARED_PRIVATE_DATA_STORE.with(|cell| {
        let mut slot = cell.borrow_mut();
        if let Some(existing) = slot.as_ref() {
            return existing.clone();
        }
        let store = unsafe { WKWebsiteDataStore::nonPersistentDataStore(mtm) };
        *slot = Some(store.clone());
        store
    })
}

/// Ephemeral store for normal windows when "keep signed in" is off. Kept separate
/// from the private store so private and normal sessions never share cookies.
pub fn shared_ephemeral_website_data_store_on_main(
    mtm: MainThreadMarker,
) -> Retained<WKWebsiteDataStore> {
    SHARED_EPHEMERAL_DATA_STORE.with(|cell| {
        let mut slot = cell.borrow_mut();
        if let Some(existing) = slot.as_ref() {
            return existing.clone();
        }
        let store = unsafe { WKWebsiteDataStore::nonPersistentDataStore(mtm) };
        *slot = Some(store.clone());
        store
    })
}

pub fn reset_shared_private_website_data_store_native(app: &tauri::AppHandle) {
    let _ = app.run_on_main_thread(|| {
        SHARED_PRIVATE_DATA_STORE.with(|cell| {
            *cell.borrow_mut() = None;
        });
    });
}

pub fn current_mouse_screen_pos_and_buttons_on_main() -> Option<(f64, f64, usize)> {
    let _mtm = MainThreadMarker::new()?;
    unsafe {
        let ns_event_cls = AnyClass::get(c"NSEvent")?;
        let pt: objc2_foundation::NSPoint = msg_send![ns_event_cls, mouseLocation];
        let buttons: usize = msg_send![ns_event_cls, pressedMouseButtons];
        let primary_h: f64 = AnyClass::get(c"NSScreen")
            .and_then(|scr_cls| {
                let screens: *mut AnyObject = msg_send![scr_cls, screens];
                if screens.is_null() {
                    return None;
                }
                let count: usize = msg_send![screens, count];
                if count == 0 {
                    return None;
                }
                let first: *mut AnyObject = msg_send![screens, objectAtIndex: 0usize];
                if first.is_null() {
                    return None;
                }
                let frame: objc2_foundation::NSRect = msg_send![first, frame];
                Some(frame.size.height)
            })
            .unwrap_or(900.0);
        Some((pt.x, primary_h - pt.y, buttons))
    }
}

pub fn current_mouse_screen_pos_and_buttons_native(
    app: &tauri::AppHandle,
) -> tokio::sync::oneshot::Receiver<Option<(f64, f64, usize)>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    if let Some(res) = current_mouse_screen_pos_and_buttons_on_main() {
        let _ = tx.send(Some(res));
        return rx;
    }
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fb = tx_cell.clone();
    let scheduled = app.run_on_main_thread(move || {
        let res = current_mouse_screen_pos_and_buttons_on_main();
        if let Some(sender) = tx_cell.lock().unwrap().take() {
            let _ = sender.send(res);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fb.lock().unwrap().take() {
            let _ = sender.send(None);
        }
    }
    rx
}

pub fn activate_app_native(app: &tauri::AppHandle) {
    let _ = app.run_on_main_thread(|| {
        if let Some(mtm) = MainThreadMarker::new() {
            let ns_app = objc2_app_kit::NSApplication::sharedApplication(mtm);
            #[allow(deprecated)]
            ns_app.activateIgnoringOtherApps(true);
        }
    });
}

pub fn get_cookie_header_for_url_native(
    app: &tauri::AppHandle,
    url: Url,
    is_private: bool,
    keep_signed_in: bool,
) -> tokio::sync::oneshot::Receiver<Option<String>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = app.run_on_main_thread(move || {
        let Some(mtm) = MainThreadMarker::new() else {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(None);
            }
            return;
        };
        let target_host = url.host_str().unwrap_or("").to_ascii_lowercase();
        let target_path = if url.path().is_empty() {
            "/".to_string()
        } else {
            url.path().to_string()
        };
        let is_https = url.scheme() == "https";
        let now_secs = NSDate::date().timeIntervalSince1970();

        unsafe {
            let store = if is_private {
                shared_private_website_data_store_on_main(mtm)
            } else if keep_signed_in {
                WKWebsiteDataStore::defaultDataStore(mtm)
            } else {
                shared_ephemeral_website_data_store_on_main(mtm)
            };
            let cookie_store = store.httpCookieStore();
            let tx_block = tx_cell.clone();
            let block = RcBlock::new(move |cookies: NonNull<NSArray<NSHTTPCookie>>| {
                let mut pairs: Vec<String> = Vec::new();
                let arr = cookies.as_ref();
                let len = arr.count();
                for i in 0..len {
                    let c = arr.objectAtIndex(i);
                    if c.isSecure() && !is_https {
                        continue;
                    }
                    if let Some(exp) = c.expiresDate() {
                        if exp.timeIntervalSince1970() <= now_secs {
                            continue;
                        }
                    }
                    let raw_domain = c.domain().to_string().to_ascii_lowercase();
                    let clean_domain = raw_domain.trim_start_matches('.');
                    if clean_domain.is_empty() {
                        continue;
                    }
                    let domain_matches = target_host == clean_domain
                        || target_host
                            .strip_suffix(clean_domain)
                            .is_some_and(|prefix| prefix.ends_with('.'));
                    if !domain_matches {
                        continue;
                    }
                    let c_path = c.path().to_string();
                    let path_matches = if c_path.is_empty() || c_path == "/" {
                        true
                    } else {
                        target_path == c_path
                            || target_path.starts_with(c_path.trim_end_matches('/'))
                    };
                    if !path_matches {
                        continue;
                    }
                    let name = c.name().to_string();
                    let value = c.value().to_string();
                    if !name.is_empty() {
                        pairs.push(format!("{name}={value}"));
                    }
                }
                let header = if pairs.is_empty() {
                    None
                } else {
                    Some(pairs.join("; "))
                };
                if let Some(sender) = tx_block.lock().unwrap().take() {
                    let _ = sender.send(header);
                }
            });
            cookie_store.getAllCookies(&block);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(None);
        }
    }
    rx
}

pub fn trash_file_native(path: &std::path::Path) -> Result<(), String> {
    if !path.exists() {
        return Ok(());
    }
    unsafe {
        let Some(fm_cls) = AnyClass::get(c"NSFileManager") else {
            return std::fs::remove_file(path).map_err(|e| e.to_string());
        };
        let mgr: *mut AnyObject = msg_send![fm_cls, defaultManager];
        if mgr.is_null() {
            return std::fs::remove_file(path).map_err(|e| e.to_string());
        }
        let path_str = NSString::from_str(&path.to_string_lossy());
        let file_url = NSURL::fileURLWithPath_isDirectory(&path_str, path.is_dir());
        let mut err: *mut AnyObject = std::ptr::null_mut();
        let ok: Bool = msg_send![
            mgr,
            trashItemAtURL: &*file_url,
            resultingItemURL: std::ptr::null_mut::<*mut AnyObject>(),
            error: &mut err
        ];
        if ok.as_bool() {
            Ok(())
        } else {
            std::fs::remove_file(path).map_err(|e| e.to_string())
        }
    }
}

#[cfg(test)]
mod back_trap_tests {
    use super::{pick_escape_back_index, strip_url_fragment};

    #[test]
    fn strip_url_fragment_removes_hash() {
        assert_eq!(
            strip_url_fragment("https://browserbench.org/Speedometer3.1/#summary"),
            "https://browserbench.org/Speedometer3.1/"
        );
        assert_eq!(
            strip_url_fragment("https://example.com/page?a=1"),
            "https://example.com/page?a=1"
        );
    }

    #[test]
    fn pick_escape_back_index_escapes_speedometer_hash_trap() {
        let back_list = vec![
            "https://duckduckgo.com/?q=speedometer+3.1".to_string(),
            "https://browserbench.org/Speedometer3.1/".to_string(),
            "https://browserbench.org/Speedometer3.1/#running".to_string(),
        ];
        let picked = pick_escape_back_index(
            "https://browserbench.org/Speedometer3.1/#summary",
            &back_list,
            Some("https://browserbench.org/Speedometer3.1/#running"),
        );
        assert_eq!(picked, Some(0));
    }

    #[test]
    fn pick_escape_back_index_skips_pushstate_redirect_trap() {
        let back_list = vec![
            "https://example.org/home".to_string(),
            "https://trap.example/bounce".to_string(),
        ];
        let picked = pick_escape_back_index(
            "https://trap.example/final",
            &back_list,
            Some("https://trap.example/bounce"),
        );
        assert_eq!(picked, Some(0));
    }

    #[test]
    fn pick_escape_back_index_returns_none_when_only_same_document_exists() {
        let back_list = vec![
            "https://browserbench.org/Speedometer3.1/".to_string(),
            "https://browserbench.org/Speedometer3.1/#running".to_string(),
        ];
        let picked = pick_escape_back_index(
            "https://browserbench.org/Speedometer3.1/#summary",
            &back_list,
            None,
        );
        assert_eq!(picked, None);
    }

    #[test]
    fn ns_url_from_str_handles_standard_and_unicode_urls() {
        unsafe {
            let plain = super::ns_url_from_str("https://en.wikipedia.org/wiki/Main_Page");
            assert!(plain.is_some());
            let unicode = super::ns_url_from_str("https://en.wikipedia.org/wiki/Café");
            assert!(unicode.is_some());
        }
    }
}

