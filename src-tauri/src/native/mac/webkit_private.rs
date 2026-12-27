//! Isolated private WebKit API bindings for macOS process inspection.
//!
//! Navigator is distributed outside the Mac App Store, so private WebKit
//! selectors are permitted here. Every selector is checked with
//! `respondsToSelector:` before invoking `msg_send!`, returning
//! `selector_available: false` if a future macOS/WebKit version removes it.

use objc2::runtime::Bool;
use objc2::{msg_send, sel};
use objc2_foundation::NSObjectProtocol;
use objc2_web_kit::{WKPreferences, WKWebView, WKWebsiteDataStore};

/// Enables WebKit media-capture, notification, and screen-capture capabilities
/// on `WKPreferences`. On macOS, `_mediaDevicesEnabled` defaults to `false` on
/// new `WKPreferences` instances, which blocks `navigator.mediaDevices` even
/// when the user grants camera/microphone permission.
pub(crate) unsafe fn enable_web_permission_preferences(prefs: &WKPreferences) {
    if prefs.respondsToSelector(sel!(_setMediaDevicesEnabled:)) {
        let _: () = msg_send![prefs, _setMediaDevicesEnabled: Bool::YES];
    }
    if prefs.respondsToSelector(sel!(_setMediaStreamEnabled:)) {
        let _: () = msg_send![prefs, _setMediaStreamEnabled: Bool::YES];
    }
    if prefs.respondsToSelector(sel!(_setNotificationsEnabled:)) {
        let _: () = msg_send![prefs, _setNotificationsEnabled: Bool::YES];
    }
    if prefs.respondsToSelector(sel!(_setScreenCaptureEnabled:)) {
        let _: () = msg_send![prefs, _setScreenCaptureEnabled: Bool::YES];
    }
    // Avoid a macOS WKWebView focus race right after dismissing our modal
    // NSAlert permission prompt, where focus has not yet settled back on the
    // WKWebView on the same runloop tick.
    if prefs.respondsToSelector(sel!(_setGetUserMediaRequiresFocus:)) {
        let _: () = msg_send![prefs, _setGetUserMediaRequiresFocus: Bool::NO];
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct PrivatePidProbe {
    pub selector_available: bool,
    pub pid: Option<i32>,
}

/// Maps a `WKWebView` to its WebContent OS process ID via `_webProcessIdentifier`.
pub(crate) unsafe fn probe_web_process_identifier(wk: &WKWebView) -> PrivatePidProbe {
    if !wk.respondsToSelector(sel!(_webProcessIdentifier)) {
        return PrivatePidProbe {
            selector_available: false,
            pid: None,
        };
    }
    let pid: i32 = msg_send![wk, _webProcessIdentifier];
    PrivatePidProbe {
        selector_available: true,
        pid: (pid > 0).then_some(pid),
    }
}

/// Maps a `WKWebView` to its GPU OS process ID via `_gpuProcessIdentifier`.
pub(crate) unsafe fn probe_gpu_process_identifier(wk: &WKWebView) -> PrivatePidProbe {
    if !wk.respondsToSelector(sel!(_gpuProcessIdentifier)) {
        return PrivatePidProbe {
            selector_available: false,
            pid: None,
        };
    }
    let pid: i32 = msg_send![wk, _gpuProcessIdentifier];
    PrivatePidProbe {
        selector_available: true,
        pid: (pid > 0).then_some(pid),
    }
}

/// Maps a `WKWebsiteDataStore` to its Networking OS process ID via `_networkProcessIdentifier`.
pub(crate) unsafe fn probe_network_process_identifier(
    store: &WKWebsiteDataStore,
) -> PrivatePidProbe {
    if !store.respondsToSelector(sel!(_networkProcessIdentifier)) {
        return PrivatePidProbe {
            selector_available: false,
            pid: None,
        };
    }
    let pid: i32 = msg_send![store, _networkProcessIdentifier];
    PrivatePidProbe {
        selector_available: true,
        pid: (pid > 0).then_some(pid),
    }
}

/// Maps a `WKWebView` directly to its Networking OS process ID via `_networkProcessIdentifier`.
pub(crate) unsafe fn probe_webview_network_process_identifier(
    wk: &WKWebView,
) -> PrivatePidProbe {
    if !wk.respondsToSelector(sel!(_networkProcessIdentifier)) {
        return PrivatePidProbe {
            selector_available: false,
            pid: None,
        };
    }
    let pid: i32 = msg_send![wk, _networkProcessIdentifier];
    PrivatePidProbe {
        selector_available: true,
        pid: (pid > 0).then_some(pid),
    }
}
