//! Native macOS TCC & OS-level permission management (Camera, Microphone,
//! Location, Notifications) plus in-memory session ("Allow Once") grants.

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{msg_send, sel};
use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSAlertStyle, NSWorkspace};
use objc2_foundation::{MainThreadMarker, NSBundle, NSOperationQueue, NSString, NSURL};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[link(name = "AVFoundation", kind = "framework")]
extern "C" {}

#[link(name = "CoreLocation", kind = "framework")]
extern "C" {}

#[link(name = "UserNotifications", kind = "framework")]
extern "C" {}

/// In-memory "Allow Once" session grants keyed by `(normalized_origin, permission)`.
fn session_allowed_store() -> &'static Mutex<HashSet<(String, String)>> {
    static STORE: OnceLock<Mutex<HashSet<(String, String)>>> = OnceLock::new();
    STORE.get_or_init(|| Mutex::new(HashSet::new()))
}

pub fn mark_session_permission_allowed(origin: &str, permission: &str) {
    let o = crate::storage::normalize_origin(origin);
    let p = normalize_perm_key(permission);
    if o.is_empty() || p.is_empty() {
        return;
    }
    session_allowed_store().lock().unwrap().insert((o, p.to_string()));
}

pub fn is_session_permission_allowed(origin: &str, permission: &str) -> bool {
    let o = crate::storage::normalize_origin(origin);
    let p = normalize_perm_key(permission);
    if o.is_empty() || p.is_empty() {
        return false;
    }
    session_allowed_store()
        .lock()
        .unwrap()
        .contains(&(o, p.to_string()))
}

pub fn clear_session_permission(origin: &str, permission: &str) {
    let o = crate::storage::normalize_origin(origin);
    let p = normalize_perm_key(permission);
    if o.is_empty() || p.is_empty() {
        return;
    }
    session_allowed_store()
        .lock()
        .unwrap()
        .remove(&(o, p.to_string()));
}

pub fn clear_session_permissions_for_origin(origin: &str) {
    let o = crate::storage::normalize_origin(origin);
    if o.is_empty() {
        return;
    }
    session_allowed_store()
        .lock()
        .unwrap()
        .retain(|(stored_origin, _)| stored_origin != &o);
}

pub fn clear_all_session_permissions() {
    session_allowed_store().lock().unwrap().clear();
}

pub(crate) fn normalize_perm_key(perm: &str) -> &'static str {
    match perm.trim().to_ascii_lowercase().as_str() {
        "camera" | "video" | "video_capture" => "camera",
        "microphone" | "mic" | "audio" | "audio_capture" => "microphone",
        "location" | "geolocation" => "location",
        "notifications" | "notification" => "notifications",
        "autoplay" => "autoplay",
        "popups" | "popup" => "popups",
        "clipboard" => "clipboard",
        "screen_capture" | "screencapture" | "display" => "screen_capture",
        _ => "",
    }
}

fn has_info_plist_key(key: &str) -> bool {
    let bundle = NSBundle::mainBundle();
    let ns_key = NSString::from_str(key);
    let val: Option<Retained<AnyObject>> =
        unsafe { msg_send![&bundle, objectForInfoDictionaryKey: &*ns_key] };
    val.is_some()
}

fn is_bundled_app() -> bool {
    let bundle = NSBundle::mainBundle();
    let path_is_app = bundle
        .bundleURL()
        .path()
        .map(|p| p.to_string().ends_with(".app"))
        .unwrap_or(false);
    let has_id = bundle.bundleIdentifier().is_some();
    path_is_app && has_id
}

fn should_show_os_denied_alert(perm: &str) -> bool {
    static LAST_SHOWN: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    let map = LAST_SHOWN.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap();
    if let Some(prev) = guard.get(perm) {
        if prev.elapsed() < Duration::from_secs(12) {
            return false;
        }
    }
    guard.insert(perm.to_string(), Instant::now());
    true
}

fn show_os_permission_denied_alert(mtm: MainThreadMarker, perm: &str) {
    if !should_show_os_denied_alert(perm) {
        return;
    }
    let (label, pane_url) = match perm {
        "camera" => (
            "camera",
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Camera",
        ),
        "microphone" => (
            "microphone",
            "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone",
        ),
        "location" => (
            "location",
            "x-apple.systempreferences:com.apple.preference.security?Privacy_LocationServices",
        ),
        "notifications" => (
            "notifications",
            "x-apple.systempreferences:com.apple.preference.notifications",
        ),
        _ => return,
    };
    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Informational);
    alert.setMessageText(&NSString::from_str(&format!(
        "Allow Navigator to access your {label} in macOS System Settings"
    )));
    alert.setInformativeText(&NSString::from_str(&format!(
        "macOS currently blocks {label} access for Navigator. Enable Navigator in Privacy & Security settings, then reload the page."
    )));
    alert.addButtonWithTitle(&NSString::from_str("Open System Settings"));
    alert.addButtonWithTitle(&NSString::from_str("Cancel"));
    let resp = alert.runModal();
    if resp == NSAlertFirstButtonReturn {
        if let Some(url) = NSURL::URLWithString(&NSString::from_str(pane_url)) {
            let ws = NSWorkspace::sharedWorkspace();
            let _ = ws.openURL(&url);
        }
    }
}

/// Checks and (when `NotDetermined`) requests macOS AVFoundation TCC access for
/// a single media type (`"vide"` for camera, `"soun"` for microphone).
/// Always invokes `completion` on the main thread.
unsafe fn ensure_single_av_access_on_main(
    mtm: MainThreadMarker,
    perm: &'static str,
    media_type_code: &'static str,
    plist_key: &'static str,
    completion: Box<dyn FnOnce(bool) + 'static>,
) {
    let Some(cls) = AnyClass::get(c"AVCaptureDevice") else {
        completion(true);
        return;
    };
    let media_type = NSString::from_str(media_type_code);
    // AVAuthorizationStatus: 0 = NotDetermined, 1 = Restricted, 2 = Denied, 3 = Authorized
    let status: isize = msg_send![cls, authorizationStatusForMediaType: &*media_type];
    match status {
        3 => {
            completion(true);
        }
        1 | 2 => {
            show_os_permission_denied_alert(mtm, perm);
            completion(false);
        }
        0 => {
            // Never invoke requestAccessForMediaType: without a usage description
            // in Info.plist / __TEXT,__info_plist, or macOS TCC will SIGABRT.
            if !has_info_plist_key(plist_key) {
                completion(true);
                return;
            }
            let cb_cell: Arc<Mutex<Option<Box<dyn FnOnce(bool) + 'static>>>> =
                Arc::new(Mutex::new(Some(completion)));
            let cb_for_block = cb_cell.clone();
            let block = RcBlock::new(move |granted: Bool| {
                let allowed = granted.as_bool();
                let cb_inner = cb_for_block.clone();
                let main_block = RcBlock::new(move || {
                    if !allowed {
                        if let Some(mtm_now) = MainThreadMarker::new() {
                            show_os_permission_denied_alert(mtm_now, perm);
                        }
                    }
                    if let Some(cb) = cb_inner.lock().unwrap().take() {
                        cb(allowed);
                    }
                });
                let queue = NSOperationQueue::mainQueue();
                let _: () = msg_send![&queue, addOperationWithBlock: &*main_block];
            });
            let _: () = msg_send![
                cls,
                requestAccessForMediaType: &*media_type,
                completionHandler: &*block
            ];
        }
        _ => {
            completion(true);
        }
    }
}

/// Ensures macOS TCC camera and/or microphone authorization before granting
/// WebKit media capture. Invokes `completion` on the main thread.
pub(crate) unsafe fn ensure_os_media_access_on_main(
    mtm: MainThreadMarker,
    wants_camera: bool,
    wants_mic: bool,
    completion: Box<dyn FnOnce(bool) + 'static>,
) {
    match (wants_camera, wants_mic) {
        (true, true) => {
            ensure_single_av_access_on_main(
                mtm,
                "camera",
                "vide",
                "NSCameraUsageDescription",
                Box::new(move |cam_ok| {
                    if !cam_ok {
                        completion(false);
                        return;
                    }
                    if let Some(mtm_now) = MainThreadMarker::new() {
                        ensure_single_av_access_on_main(
                            mtm_now,
                            "microphone",
                            "soun",
                            "NSMicrophoneUsageDescription",
                            completion,
                        );
                    } else {
                        completion(false);
                    }
                }),
            );
        }
        (true, false) => {
            ensure_single_av_access_on_main(
                mtm,
                "camera",
                "vide",
                "NSCameraUsageDescription",
                completion,
            );
        }
        (false, true) => {
            ensure_single_av_access_on_main(
                mtm,
                "microphone",
                "soun",
                "NSMicrophoneUsageDescription",
                completion,
            );
        }
        (false, false) => {
            completion(true);
        }
    }
}

thread_local! {
    static LOCATION_MANAGER: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
}

/// Ensures macOS CoreLocation authorization is requested (when `NotDetermined`)
/// or alerts the user if Location Services is denied for Navigator.
pub(crate) unsafe fn ensure_os_location_access_on_main(mtm: MainThreadMarker) -> bool {
    let Some(cls) = AnyClass::get(c"CLLocationManager") else {
        return true;
    };
    let mgr_opt: Option<Retained<AnyObject>> = LOCATION_MANAGER.with(|slot| {
        let mut cell = slot.borrow_mut();
        if cell.is_none() {
            let init: Option<Retained<AnyObject>> = msg_send![cls, new];
            *cell = init;
        }
        cell.clone()
    });
    let Some(mgr) = mgr_opt else {
        return true;
    };

    let has_status: bool = msg_send![&*mgr, respondsToSelector: sel!(authorizationStatus)];
    let status: i32 = if has_status {
        msg_send![&*mgr, authorizationStatus]
    } else {
        // Legacy class method fallback
        msg_send![cls, authorizationStatus]
    };

    // CLAuthorizationStatus: 0 = NotDetermined, 1 = Restricted, 2 = Denied,
    // 3 = AuthorizedAlways, 4 = AuthorizedWhenInUse
    match status {
        3 | 4 => true,
        1 | 2 => {
            show_os_permission_denied_alert(mtm, "location");
            false
        }
        0 => {
            if has_info_plist_key("NSLocationWhenInUseUsageDescription")
                || has_info_plist_key("NSLocationUsageDescription")
            {
                let can_req: bool =
                    msg_send![&*mgr, respondsToSelector: sel!(requestWhenInUseAuthorization)];
                if can_req {
                    let _: () = msg_send![&*mgr, requestWhenInUseAuthorization];
                }
            }
            true
        }
        _ => true,
    }
}

/// Ensures macOS UserNotifications authorization when running as a bundled `.app`.
/// Unbundled dev binaries cannot call `UNUserNotificationCenter.currentNotificationCenter`
/// without throwing an Objective-C exception, so they return `true` gracefully.
pub(crate) unsafe fn ensure_os_notification_access_on_main(
    _mtm: MainThreadMarker,
    completion: Box<dyn FnOnce(bool) + 'static>,
) {
    if !is_bundled_app() {
        completion(true);
        return;
    }
    let Some(cls) = AnyClass::get(c"UNUserNotificationCenter") else {
        completion(true);
        return;
    };
    let center: Option<Retained<AnyObject>> = msg_send![cls, currentNotificationCenter];
    let Some(center) = center else {
        completion(true);
        return;
    };
    let cb_cell: Arc<Mutex<Option<Box<dyn FnOnce(bool) + 'static>>>> =
        Arc::new(Mutex::new(Some(completion)));
    let cb_for_block = cb_cell.clone();
    let block = RcBlock::new(move |granted: Bool, _err: *mut AnyObject| {
        let allowed = granted.as_bool();
        let cb_inner = cb_for_block.clone();
        let main_block = RcBlock::new(move || {
            if !allowed {
                if let Some(mtm_now) = MainThreadMarker::new() {
                    show_os_permission_denied_alert(mtm_now, "notifications");
                }
            }
            if let Some(cb) = cb_inner.lock().unwrap().take() {
                cb(allowed);
            }
        });
        let queue = NSOperationQueue::mainQueue();
        let _: () = msg_send![&queue, addOperationWithBlock: &*main_block];
    });
    // UNAuthorizationOptionBadge (1) | Sound (2) | Alert (4) = 7
    let options: usize = 1 | 2 | 4;
    let _: () = msg_send![
        &*center,
        requestAuthorizationWithOptions: options,
        completionHandler: &*block
    ];
}

/// Posts a native macOS notification for an authorized website when running as a `.app` bundle.
pub fn show_site_notification_native(
    app: &tauri::AppHandle,
    origin_host: String,
    title: String,
    body: String,
) {
    let _ = app.run_on_main_thread(move || unsafe {
        if !is_bundled_app() {
            return;
        }
        let Some(center_cls) = AnyClass::get(c"UNUserNotificationCenter") else {
            return;
        };
        let Some(content_cls) = AnyClass::get(c"UNMutableNotificationContent") else {
            return;
        };
        let Some(req_cls) = AnyClass::get(c"UNNotificationRequest") else {
            return;
        };
        let center: Option<Retained<AnyObject>> = msg_send![center_cls, currentNotificationCenter];
        let Some(center) = center else {
            return;
        };
        let content: Option<Retained<AnyObject>> = msg_send![content_cls, new];
        let Some(content) = content else {
            return;
        };
        let ns_title = NSString::from_str(if title.trim().is_empty() {
            &origin_host
        } else {
            title.trim()
        });
        let ns_subtitle = NSString::from_str(&origin_host);
        let ns_body = NSString::from_str(body.trim());
        let _: () = msg_send![&*content, setTitle: &*ns_title];
        if !origin_host.is_empty() {
            let _: () = msg_send![&*content, setSubtitle: &*ns_subtitle];
        }
        if !body.trim().is_empty() {
            let _: () = msg_send![&*content, setBody: &*ns_body];
        }
        let req_id = NSString::from_str(&format!("nav-site-{}", uuid::Uuid::new_v4()));
        let nil_trigger: *const AnyObject = std::ptr::null();
        let req: Option<Retained<AnyObject>> = msg_send![
            req_cls,
            requestWithIdentifier: &*req_id,
            content: &*content,
            trigger: nil_trigger
        ];
        if let Some(req) = req {
            let done = RcBlock::new(|_err: *mut AnyObject| {});
            let _: () = msg_send![
                &*center,
                addNotificationRequest: &*req,
                withCompletionHandler: &*done
            ];
        }
    });
}

/// Ensures macOS OS-level TCC permission is requested/authorized for `permission`
/// (`"camera"`, `"microphone"`, `"location"`, or `"notifications"`).
pub fn ensure_os_permission_native(
    app: &tauri::AppHandle,
    permission: String,
) -> tokio::sync::oneshot::Receiver<bool> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let norm = normalize_perm_key(&permission).to_string();
    let scheduled = app.run_on_main_thread(move || unsafe {
        let Some(mtm) = MainThreadMarker::new() else {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(false);
            }
            return;
        };
        let send_result = {
            let cell = tx_cell.clone();
            move |ok: bool| {
                if let Some(sender) = cell.lock().unwrap().take() {
                    let _ = sender.send(ok);
                }
            }
        };
        match norm.as_str() {
            "camera" => {
                ensure_os_media_access_on_main(mtm, true, false, Box::new(send_result));
            }
            "microphone" => {
                ensure_os_media_access_on_main(mtm, false, true, Box::new(send_result));
            }
            "location" => {
                let ok = ensure_os_location_access_on_main(mtm);
                send_result(ok);
            }
            "notifications" => {
                ensure_os_notification_access_on_main(mtm, Box::new(send_result));
            }
            _ => {
                send_result(false);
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
