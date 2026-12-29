mod content_blocker;
mod context_menu;
mod drag_drop;
mod keychain;
mod local_auth;
mod media_pip;
mod pdf_tools;
mod pdf_view;
mod perf;
mod permissions;
mod screenshots;
mod security;
mod webkit_private;
mod window_chrome;
mod nav_delegate;
mod system;
mod ui_delegate;
mod website_data;
mod webview_ops;

use nav_delegate::WbWebViewNavigationDelegate;
use ui_delegate::WbWebViewUIDelegate;
pub use system::*;
pub use website_data::*;
pub use webview_ops::*;


pub use content_blocker::{
    attach_cached_content_blocker_on_main, sync_content_blocker_lists_native,
    sync_content_blocker_native,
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
    register_file_drop_callback, start_file_drag_native,
};
pub use keychain::{
    keychain_delete_credential_native, keychain_find_credentials_native,
    keychain_get_credential_password_native, keychain_list_all_credentials_native,
    keychain_list_credentials_for_host_native, keychain_save_credential_native,
};
pub use local_auth::{
    authenticate_local_user_native, is_passwords_auth_unlocked_native, lock_passwords_auth_native,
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
    copy_secret_to_clipboard_native, copy_text_to_clipboard_native, install_context_menu_hook_on_wk,
    register_context_menu_action_handler, register_context_menu_download_handler,
    register_context_menu_info_provider, show_back_forward_menu_native,
    show_bookmark_folder_menu_native, show_bookmark_folder_picker_native,
    show_closed_tabs_menu_native, show_tab_context_menu_native,
};
pub use media_pip::{
    exit_pip_for_tab_native, is_webview_in_pip_native_sync, is_webview_playing_media_native_sync,
    keep_webview_awake_for_media_native,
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
    pick_export_bookmarks_html_native, pick_export_csv_native, pick_home_background_image_native,
    pick_import_bookmarks_html_native, pick_import_csv_native, pick_save_path_native, register_split_divider_callback,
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
    WKWebsiteDataStore, WKWebsiteDataTypeCookies, WKWebsiteDataTypeDiskCache,
    WKWebsiteDataTypeFetchCache, WKWebsiteDataTypeIndexedDBDatabases,
    WKWebsiteDataTypeLocalStorage, WKWebsiteDataTypeMemoryCache,
    WKWebsiteDataTypeServiceWorkerRegistrations, WKWebsiteDataTypeSessionStorage,
    WKWebsiteDataTypeWebSQLDatabases, WKWindowFeatures,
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
static STRIP_TRACKING_PARAMS_ENABLED: AtomicBool = AtomicBool::new(true);
static AUTOPLAY_POLICY_MODE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0); // 0=allow, 1=mute, 2=block

pub fn set_strip_tracking_params_native(enabled: bool) {
    STRIP_TRACKING_PARAMS_ENABLED.store(enabled, Ordering::SeqCst);
}

pub fn is_strip_tracking_params_enabled() -> bool {
    STRIP_TRACKING_PARAMS_ENABLED.load(Ordering::SeqCst)
}

pub fn set_autoplay_policy_native(policy: &str) {
    let code = match policy.trim().to_ascii_lowercase().as_str() {
        "mute" => 1u8,
        "block" | "deny" => 2u8,
        _ => 0u8,
    };
    AUTOPLAY_POLICY_MODE.store(code, Ordering::SeqCst);
}

pub(super) fn autoplay_policy_mode() -> u8 {
    AUTOPLAY_POLICY_MODE.load(Ordering::SeqCst)
}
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


thread_local! {
    pub(super) static UI_DELEGATES: RefCell<HashMap<String, Retained<WbWebViewUIDelegate>>> = RefCell::new(HashMap::new());
    pub(super) static NAV_DELEGATES: RefCell<HashMap<String, Retained<WbWebViewNavigationDelegate>>> = RefCell::new(HashMap::new());
    pub(super) static HIDE_OBSERVERS: RefCell<Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>> = const { RefCell::new(Vec::new()) };
    pub(super) static SHARED_PRIVATE_DATA_STORE: RefCell<Option<Retained<WKWebsiteDataStore>>> =
        const { RefCell::new(None) };
    pub(super) static SHARED_EPHEMERAL_DATA_STORE: RefCell<Option<Retained<WKWebsiteDataStore>>> =
        const { RefCell::new(None) };
    pub(super) static PREWARM_WEBVIEW: RefCell<Option<Retained<WKWebView>>> = const { RefCell::new(None) };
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

