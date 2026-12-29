mod chrome_menus;
mod page_menu;

pub use chrome_menus::{
    show_back_forward_menu_native, show_bookmark_folder_menu_native,
    show_bookmark_folder_picker_native, show_closed_tabs_menu_native,
    show_tab_context_menu_native,
};
pub use page_menu::install_context_menu_hook_on_wk;

use super::super::{ContextDownloadKind, ContextMenuAction, ContextMenuPageInfo};
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2_foundation::NSString;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

pub(super) type ContextMenuDownloadCb =
    Arc<dyn Fn(ContextDownloadKind, Option<String>, Option<String>) + Send + Sync>;
pub(super) type ContextMenuActionCb =
    Arc<dyn Fn(ContextMenuAction, Option<String>, Option<String>) + Send + Sync>;
pub(super) type ContextMenuInfoProvider =
    Arc<dyn Fn(Option<String>, Option<String>) -> ContextMenuPageInfo + Send + Sync>;

pub(super) static CONTEXT_MENU_DOWNLOAD_CB: Mutex<Option<ContextMenuDownloadCb>> = Mutex::new(None);
pub(super) static CONTEXT_MENU_ACTION_CB: Mutex<Option<ContextMenuActionCb>> = Mutex::new(None);
pub(super) static CONTEXT_MENU_INFO_PROVIDER: Mutex<Option<ContextMenuInfoProvider>> = Mutex::new(None);
pub(super) static HOOKED_MENU_CLASSES: OnceLock<Mutex<HashMap<usize, usize>>> = OnceLock::new();
pub(super) static ACTIVE_MENU_CONTEXT: Mutex<Option<(Option<String>, Option<String>)>> = Mutex::new(None);

pub fn register_context_menu_download_handler<
    F: Fn(ContextDownloadKind, Option<String>, Option<String>) + Send + Sync + 'static,
>(
    cb: F,
) {
    *CONTEXT_MENU_DOWNLOAD_CB.lock().unwrap() = Some(Arc::new(cb));
}

pub fn register_context_menu_action_handler<
    F: Fn(ContextMenuAction, Option<String>, Option<String>) + Send + Sync + 'static,
>(
    cb: F,
) {
    *CONTEXT_MENU_ACTION_CB.lock().unwrap() = Some(Arc::new(cb));
}

pub fn register_context_menu_info_provider<
    F: Fn(Option<String>, Option<String>) -> ContextMenuPageInfo + Send + Sync + 'static,
>(
    cb: F,
) {
    *CONTEXT_MENU_INFO_PROVIDER.lock().unwrap() = Some(Arc::new(cb));
}

pub fn copy_text_to_clipboard_native(text: &str) {
    if text.is_empty() {
        return;
    }
    unsafe {
        let Some(pb_cls) = AnyClass::get(c"NSPasteboard") else {
            return;
        };
        let pb: Option<Retained<AnyObject>> = msg_send![pb_cls, generalPasteboard];
        let Some(pb) = pb else {
            return;
        };
        let _: isize = msg_send![&*pb, clearContents];
        let ns_text = NSString::from_str(text);
        let pb_type = NSString::from_str("public.utf8-plain-text");
        let _: Bool = msg_send![&*pb, setString: &*ns_text, forType: &*pb_type];
    }
}

/// Copies a secret (e.g. password) to the macOS pasteboard and clears it after `ttl_secs`
/// **only if** the pasteboard `changeCount` has not changed (never clobbers later copies).
pub fn copy_secret_to_clipboard_native(text: &str, ttl_secs: u64) {
    if text.is_empty() {
        return;
    }
    let expected_count: Option<isize> = unsafe {
        let Some(pb_cls) = AnyClass::get(c"NSPasteboard") else {
            return;
        };
        let pb: Option<Retained<AnyObject>> = msg_send![pb_cls, generalPasteboard];
        let Some(pb) = pb else {
            return;
        };
        let _: isize = msg_send![&*pb, clearContents];
        let ns_text = NSString::from_str(text);
        let pb_type = NSString::from_str("public.utf8-plain-text");
        let _: Bool = msg_send![&*pb, setString: &*ns_text, forType: &*pb_type];
        let count: isize = msg_send![&*pb, changeCount];
        Some(count)
    };
    if let (Some(count), secs) = (expected_count, ttl_secs) {
        if secs > 0 {
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(secs));
                unsafe {
                    let Some(pb_cls) = AnyClass::get(c"NSPasteboard") else {
                        return;
                    };
                    let pb: Option<Retained<AnyObject>> = msg_send![pb_cls, generalPasteboard];
                    let Some(pb) = pb else {
                        return;
                    };
                    let current_count: isize = msg_send![&*pb, changeCount];
                    if current_count == count {
                        let _: isize = msg_send![&*pb, clearContents];
                    }
                }
            });
        }
    }
}

fn dispatch_context_download(kind: ContextDownloadKind) {
    let cb_opt = CONTEXT_MENU_DOWNLOAD_CB.lock().unwrap().clone();
    let (label, page_url) = ACTIVE_MENU_CONTEXT
        .lock()
        .unwrap()
        .clone()
        .unwrap_or((None, None));
    if let Some(cb) = cb_opt {
        cb(kind, label, page_url);
    }
}

fn dispatch_context_action(action: ContextMenuAction) {
    let cb_opt = CONTEXT_MENU_ACTION_CB.lock().unwrap().clone();
    let (label, page_url) = ACTIVE_MENU_CONTEXT
        .lock()
        .unwrap()
        .clone()
        .unwrap_or((None, None));
    if let Some(cb) = cb_opt {
        cb(action, label, page_url);
    }
}
