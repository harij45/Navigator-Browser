use super::HIDE_OBSERVERS;
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool};
use objc2::{msg_send, sel, MainThreadMarker};
use objc2_app_kit::{
    NSEvent, NSEventMask, NSEventModifierFlags, NSWindow, NSWorkspace,
    NSWorkspaceActiveSpaceDidChangeNotification,
};
use objc2_foundation::{NSNotification, NSObjectProtocol, NSOperationQueue, NSString};
use objc2_web_kit::{WKInactiveSchedulingPolicy, WKWebView};
use std::cell::RefCell;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub fn pause_webview_media_native(webview: &tauri::Webview) {
    let _ = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        if !wk.is_null() {
            (&*wk).pauseAllMediaPlaybackWithCompletionHandler(None);
        }
    });
}

pub fn pause_webview_media_if_not_pip_native(webview: &tauri::Webview) {
    let _ = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        if wk.is_null() {
            return;
        }
        let wk_ref = &*wk;
        let in_pip: bool = if wk_ref.respondsToSelector(sel!(_isPictureInPictureActive)) {
            msg_send![wk_ref, _isPictureInPictureActive]
        } else {
            false
        };
        let in_elem_fs: bool = if wk_ref.respondsToSelector(sel!(fullscreenState)) {
            let st: isize = msg_send![wk_ref, fullscreenState];
            st != 0
        } else {
            false
        };
        if in_pip {
            // Keep hidden PiP tabs awake so DASH/HLS/MSE buffers keep streaming smoothly.
            wk_ref
                .configuration()
                .preferences()
                .setInactiveSchedulingPolicy(WKInactiveSchedulingPolicy::None);
            return;
        }
        if in_elem_fs {
            return;
        }
        wk_ref.pauseAllMediaPlaybackWithCompletionHandler(None);
        let js = NSString::from_str(
            "try{if(!document.pictureInPictureElement&&!document.fullscreenElement&&!document.webkitFullscreenElement){document.querySelectorAll('video,audio').forEach(function(m){if(m.webkitPresentationMode==='picture-in-picture')return;if(!m.paused)m.pause();});}}catch(e){}",
        );
        let _: () = msg_send![wk_ref, evaluateJavaScript: &*js, completionHandler: std::ptr::null::<AnyObject>()];
    });
}

pub fn keep_webview_awake_for_media_native(webview: &tauri::Webview) {
    let _ = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        if wk.is_null() {
            return;
        }
        let wk_ref = &*wk;
        wk_ref
            .configuration()
            .preferences()
            .setInactiveSchedulingPolicy(WKInactiveSchedulingPolicy::None);
    });
}

pub fn enter_pip_for_tab_native(webview: &tauri::Webview) {
    let _ = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        if wk.is_null() {
            return;
        }
        let wk_ref = &*wk;
        let prefs = wk_ref.configuration().preferences();
        if prefs.respondsToSelector(sel!(_setAllowsPictureInPictureMediaPlayback:)) {
            let _: () = msg_send![&*prefs, _setAllowsPictureInPictureMediaPlayback: Bool::YES];
        }
        prefs.setInactiveSchedulingPolicy(WKInactiveSchedulingPolicy::None);

        let is_active: bool = if wk_ref.respondsToSelector(sel!(_isPictureInPictureActive)) {
            msg_send![wk_ref, _isPictureInPictureActive]
        } else {
            false
        };
        if is_active {
            return;
        }
        let can_toggle: bool = if wk_ref.respondsToSelector(sel!(_canTogglePictureInPicture)) {
            msg_send![wk_ref, _canTogglePictureInPicture]
        } else {
            false
        };
        if can_toggle && wk_ref.respondsToSelector(sel!(_togglePictureInPicture)) {
            let _: () = msg_send![wk_ref, _togglePictureInPicture];
            return;
        }
        let js = NSString::from_str(
            "try{var fn=globalThis[Symbol.for('__wb_enter_pip')];if(typeof fn==='function'){fn();}}catch(e){}",
        );
        let _: () = msg_send![wk_ref, evaluateJavaScript: &*js, completionHandler: std::ptr::null::<AnyObject>()];
    });
}

pub fn exit_pip_for_tab_native(webview: &tauri::Webview, keep_playing: bool) {
    let wv_fallback = webview.clone();
    let _ = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        if wk.is_null() {
            return;
        }
        let wk_ref = &*wk;
        if keep_playing {
            wk_ref
                .configuration()
                .preferences()
                .setInactiveSchedulingPolicy(WKInactiveSchedulingPolicy::None);
        }

        // 1. First ask WebKit/DOM to return the video cleanly inline (preserves the native
        //    zoom-back-to-video-rect animation and avoids pausing when keep_playing is true).
        let js = NSString::from_str(if keep_playing {
            "try{var fn=globalThis[Symbol.for('__wb_exit_pip')];if(typeof fn==='function'){fn(true);}}catch(e){}"
        } else {
            "try{var fn=globalThis[Symbol.for('__wb_exit_pip')];if(typeof fn==='function'){fn(false);}}catch(e){}"
        });
        let _: () = msg_send![wk_ref, evaluateJavaScript: &*js, completionHandler: std::ptr::null::<AnyObject>()];
    });

    // 2. Guaranteed native fallback: if PiP is still active 140ms later (e.g. cross-origin
    //    iframe or WebKit state mismatch), close the native media presentation directly and
    //    resume playback in the tab if `keep_playing` is requested.
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(140)).await;
        let wv_resume = wv_fallback.clone();
        let _ = wv_fallback.with_webview(move |pv| unsafe {
            let wk = pv.inner() as *const WKWebView;
            if wk.is_null() {
                return;
            }
            let wk_ref = &*wk;
            let still_active: bool =
                if wk_ref.respondsToSelector(sel!(_isPictureInPictureActive)) {
                    msg_send![wk_ref, _isPictureInPictureActive]
                } else {
                    false
                };
            if !still_active {
                return;
            }
            if wk_ref.respondsToSelector(sel!(closeAllMediaPresentationsWithCompletionHandler:))
            {
                let wv_cb = wv_resume.clone();
                let block = RcBlock::new(move || {
                    if keep_playing {
                        let _ = wv_cb.eval(
                            "try{var fn=globalThis[Symbol.for('__wb_resume_after_pip')];if(typeof fn==='function'){fn();}}catch(e){}",
                        );
                    }
                });
                let _: () = msg_send![wk_ref, closeAllMediaPresentationsWithCompletionHandler: &*block];
            } else if wk_ref.respondsToSelector(sel!(_togglePictureInPicture)) {
                let _: () = msg_send![wk_ref, _togglePictureInPicture];
                if keep_playing {
                    let resume_js = NSString::from_str(
                        "try{var fn=globalThis[Symbol.for('__wb_resume_after_pip')];if(typeof fn==='function'){fn();}}catch(e){}",
                    );
                    let _: () = msg_send![wk_ref, evaluateJavaScript: &*resume_js, completionHandler: std::ptr::null::<AnyObject>()];
                }
            }
        });
    });
}

pub fn is_webview_in_pip_native_sync(webview: &tauri::Webview) -> bool {
    let flag = Arc::new(AtomicBool::new(false));
    let flag_c = flag.clone();
    if MainThreadMarker::new().is_some() {
        let _ = webview.with_webview(move |pv| unsafe {
            let wk = pv.inner() as *const WKWebView;
            if !wk.is_null() {
                let wk_ref = &*wk;
                if wk_ref.respondsToSelector(sel!(_isPictureInPictureActive)) {
                    let active: bool = msg_send![wk_ref, _isPictureInPictureActive];
                    flag_c.store(active, Ordering::SeqCst);
                }
            }
        });
    }
    flag.load(Ordering::SeqCst)
}

// WebKit may move fullscreen content to a separate Space while the source
// window is off the active Space. Include the entering and exiting states.
pub fn is_webview_fullscreen_native_sync(webview: &tauri::Webview) -> bool {
    if MainThreadMarker::new().is_none() {
        return false;
    }
    let flag = Arc::new(AtomicBool::new(false));
    let flag_c = flag.clone();
    let _ = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        if !wk.is_null() && (&*wk).respondsToSelector(sel!(fullscreenState)) {
            let state: isize = msg_send![&*wk, fullscreenState];
            flag_c.store(state != 0, Ordering::SeqCst);
        }
    });
    flag.load(Ordering::SeqCst)
}

pub fn is_ns_window_on_active_space(ns_window_ptr: *mut std::ffi::c_void) -> bool {
    if ns_window_ptr.is_null() {
        return true;
    }
    unsafe { (&*(ns_window_ptr as *const NSWindow)).isOnActiveSpace() }
}

pub fn register_active_space_change_observer<F: Fn() + Send + Sync + 'static>(
    on_space_change: F,
) {
    let cb = Arc::new(on_space_change);
    let ws = NSWorkspace::sharedWorkspace();
    let center = ws.notificationCenter();
    let queue = NSOperationQueue::mainQueue();
    let block = RcBlock::new(move |_notif: NonNull<NSNotification>| {
        cb();
    });
    let token = unsafe {
        center.addObserverForName_object_queue_usingBlock(
            Some(NSWorkspaceActiveSpaceDidChangeNotification),
            None,
            Some(&queue),
            &block,
        )
    };
    HIDE_OBSERVERS.with(|list| list.borrow_mut().push(token));
}

pub fn register_shift_escape_monitor<F: Fn() -> bool + Send + Sync + 'static>(
    on_shift_esc: F,
) {
    let cb = Arc::new(on_shift_esc);
    let block = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
        let ev = unsafe { event.as_ref() };
        if ev.keyCode() == 53 {
            let mods = ev.modifierFlags();
            let has_shift = mods.contains(NSEventModifierFlags::Shift);
            let has_other = mods.contains(NSEventModifierFlags::Command)
                || mods.contains(NSEventModifierFlags::Control)
                || mods.contains(NSEventModifierFlags::Option);
            if has_shift && !has_other && cb() {
                return std::ptr::null_mut();
            }
        }
        event.as_ptr()
    });
    let monitor = unsafe {
        NSEvent::addLocalMonitorForEventsMatchingMask_handler(NSEventMask::KeyDown, &block)
    };
    if let Some(tok) = monitor {
        thread_local! {
            static EVENT_MONITORS: RefCell<Vec<Retained<AnyObject>>> = const { RefCell::new(Vec::new()) };
        }
        EVENT_MONITORS.with(|list| list.borrow_mut().push(tok));
    }
}

pub fn toggle_picture_in_picture_native(webview: &tauri::Webview) {
    let _ = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        if wk.is_null() {
            return;
        }
        let wk_ref = &*wk;
        // Ensure PiP preference is active and the tab won't be suspended when backgrounded.
        let prefs = wk_ref.configuration().preferences();
        if prefs.respondsToSelector(sel!(_setAllowsPictureInPictureMediaPlayback:)) {
            let _: () = msg_send![&*prefs, _setAllowsPictureInPictureMediaPlayback: Bool::YES];
        }
        prefs.setInactiveSchedulingPolicy(WKInactiveSchedulingPolicy::None);

        let is_active: bool = if wk_ref.respondsToSelector(sel!(_isPictureInPictureActive)) {
            msg_send![wk_ref, _isPictureInPictureActive]
        } else {
            false
        };
        let can_toggle: bool = if wk_ref.respondsToSelector(sel!(_canTogglePictureInPicture)) {
            msg_send![wk_ref, _canTogglePictureInPicture]
        } else {
            false
        };
        if (is_active || can_toggle) && wk_ref.respondsToSelector(sel!(_togglePictureInPicture)) {
            let _: () = msg_send![wk_ref, _togglePictureInPicture];
            return;
        }

        // Fallback: toggle PiP directly on the active HTML5 <video> element via WebKit / standard API.
        let js = NSString::from_str(
            "try{var fn=globalThis[Symbol.for('__wb_toggle_pip')];if(typeof fn==='function'){fn();}}catch(e){}",
        );
        let _: () = msg_send![wk_ref, evaluateJavaScript: &*js, completionHandler: std::ptr::null::<AnyObject>()];
    });
}

