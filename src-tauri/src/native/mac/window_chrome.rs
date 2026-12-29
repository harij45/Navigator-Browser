use super::super::{FullscreenEventKind, SplitDividerEvent, SplitDividerSpec};
use super::HIDE_OBSERVERS;
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, NSObject};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertStyle, NSCalibratedRGBColorSpace, NSColor,
    NSEvent, NSOpenPanel, NSSavePanel, NSView, NSWindow, NSWindowButton,
    NSWindowDidBecomeKeyNotification, NSWindowDidEndLiveResizeNotification,
    NSWindowDidEnterFullScreenNotification, NSWindowDidExitFullScreenNotification,
    NSWindowDidResignKeyNotification, NSWindowDidResizeNotification, NSWindowStyleMask,
    NSWindowWillEnterFullScreenNotification, NSWindowWillExitFullScreenNotification,
};
use objc2_foundation::{
    NSArray, NSNotification, NSNotificationCenter, NSNumber, NSObjectProtocol, NSOperationQueue,
    NSPoint, NSRect, NSSize, NSString, NSURL,
};
use objc2_quartz_core::{
    kCACornerCurveContinuous, kCAFillModeBackwards, CABasicAnimation, CALayer, CAMediaTiming,
    CAMediaTimingFunction,
};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::PathBuf;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Debug, Clone, Copy, Default)]
struct WindowFullscreenState {
    is_fullscreen: bool,
    in_transition: bool,
}

static WINDOW_FS_STATES: OnceLock<Mutex<HashMap<usize, WindowFullscreenState>>> =
    OnceLock::new();

fn window_fs_states() -> &'static Mutex<HashMap<usize, WindowFullscreenState>> {
    WINDOW_FS_STATES.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn is_ns_window_fullscreen_transitioning(ns_window_ptr: *mut std::ffi::c_void) -> bool {
    if ns_window_ptr.is_null() {
        return false;
    }
    window_fs_states()
        .lock()
        .unwrap()
        .get(&(ns_window_ptr as usize))
        .map(|s| s.in_transition)
        .unwrap_or(false)
}

pub fn is_ns_window_fullscreen(ns_window_ptr: *mut std::ffi::c_void) -> bool {
    if ns_window_ptr.is_null() {
        return false;
    }
    window_fs_states()
        .lock()
        .unwrap()
        .get(&(ns_window_ptr as usize))
        .map(|s| s.is_fullscreen)
        .unwrap_or(false)
}

pub fn cleanup_ns_window_fullscreen_state(ns_window_ptr: *mut std::ffi::c_void) {
    if ns_window_ptr.is_null() {
        return;
    }
    window_fs_states()
        .lock()
        .unwrap()
        .remove(&(ns_window_ptr as usize));
}

unsafe fn apply_traffic_light_layout(ns_window: &NSWindow, x_inset: f64, bar_height: f64) {
    let key = (ns_window as *const NSWindow) as usize;
    if let Some(fs) = window_fs_states().lock().unwrap().get(&key).copied() {
        if fs.in_transition || fs.is_fullscreen {
            return;
        }
    }
    if ns_window
        .styleMask()
        .contains(NSWindowStyleMask::FullScreen)
    {
        return;
    }
    let Some(close) = ns_window.standardWindowButton(NSWindowButton::CloseButton) else {
        return;
    };
    let Some(mini) = ns_window.standardWindowButton(NSWindowButton::MiniaturizeButton) else {
        return;
    };
    let Some(zoom) = ns_window.standardWindowButton(NSWindowButton::ZoomButton) else {
        return;
    };
    let Some(title_bar_view) = close.superview() else {
        return;
    };
    let Some(title_bar_container) = title_bar_view.superview() else {
        return;
    };

    let win_frame = ns_window.frame();
    let mut container_frame = title_bar_container.frame();
    let target_container_y = win_frame.size.height - bar_height;
    if (container_frame.size.height - bar_height).abs() > 0.25
        || (container_frame.origin.y - target_container_y).abs() > 0.25
    {
        container_frame.size.height = bar_height;
        container_frame.origin.y = target_container_y;
        title_bar_container.setFrame(container_frame);
    }

    let mut bar_frame = title_bar_view.frame();
    if (bar_frame.size.height - bar_height).abs() > 0.25 || bar_frame.origin.y.abs() > 0.25 {
        bar_frame.origin.y = 0.0;
        bar_frame.size.height = bar_height;
        title_bar_view.setFrame(bar_frame);
    }

    let close_frame = close.frame();
    let mini_frame = mini.frame();
    let dx = mini_frame.origin.x - close_frame.origin.x;
    let spacing = if (16.0..=28.0).contains(&dx) { dx } else { 20.0 };
    let btn_y = ((bar_height - close_frame.size.height) / 2.0).round();

    close.setFrameOrigin(NSPoint::new(x_inset, btn_y));
    mini.setFrameOrigin(NSPoint::new(x_inset + spacing, btn_y));
    zoom.setFrameOrigin(NSPoint::new(x_inset + spacing * 2.0, btn_y));
}

pub fn reposition_macos_traffic_lights(
    ns_window_ptr: *mut std::ffi::c_void,
    x_inset: f64,
    bar_height: f64,
) {
    if ns_window_ptr.is_null() {
        return;
    }
    unsafe {
        let ns_window = &*(ns_window_ptr as *const NSWindow);
        apply_traffic_light_layout(ns_window, x_inset, bar_height);
    }
}

pub fn configure_macos_traffic_lights(
    ns_window_ptr: *mut std::ffi::c_void,
    x_inset: f64,
    bar_height: f64,
) {
    configure_macos_window_chrome_and_fullscreen(ns_window_ptr, x_inset, bar_height, |_| {});
}

/// Hides or restores the close/minimize/zoom buttons while a page video covers
/// the whole window, so they don't float on top of the fullscreen content.
pub fn set_macos_traffic_lights_hidden(ns_window_ptr: *mut std::ffi::c_void, hidden: bool) {
    if ns_window_ptr.is_null() {
        return;
    }
    unsafe {
        let ns_window = &*(ns_window_ptr as *const NSWindow);
        for kind in [
            NSWindowButton::CloseButton,
            NSWindowButton::MiniaturizeButton,
            NSWindowButton::ZoomButton,
        ] {
            if let Some(btn) = ns_window.standardWindowButton(kind) {
                btn.setHidden(hidden);
            }
        }
    }
}

pub fn configure_macos_window_chrome_and_fullscreen<F>(
    ns_window_ptr: *mut std::ffi::c_void,
    x_inset: f64,
    bar_height: f64,
    on_fullscreen: F,
) where
    F: Fn(FullscreenEventKind) + Send + Sync + 'static,
{
    if ns_window_ptr.is_null() {
        return;
    }
    let cb: Arc<dyn Fn(FullscreenEventKind) + Send + Sync> = Arc::new(on_fullscreen);
    unsafe {
        let ns_window = &*(ns_window_ptr as *const NSWindow);
        let win_key = ns_window_ptr as usize;
        let initial_fs = ns_window
            .styleMask()
            .contains(NSWindowStyleMask::FullScreen);
        window_fs_states().lock().unwrap().insert(
            win_key,
            WindowFullscreenState {
                is_fullscreen: initial_fs,
                in_transition: false,
            },
        );
        apply_traffic_light_layout(ns_window, x_inset, bar_height);

        let center = NSNotificationCenter::defaultCenter();
        let queue = NSOperationQueue::mainQueue();
        let target_obj: &AnyObject = &*(ns_window_ptr as *const AnyObject);

        // Standard traffic-light layout notifications (guarded during fullscreen transitions)
        for name in [
            NSWindowDidResizeNotification,
            NSWindowDidEndLiveResizeNotification,
            NSWindowDidBecomeKeyNotification,
            NSWindowDidResignKeyNotification,
        ] {
            let block = RcBlock::new(move |notif: NonNull<NSNotification>| {
                if let Some(obj) = notif.as_ref().object() {
                    let win_ptr = Retained::as_ptr(&obj) as *const NSWindow;
                    if !win_ptr.is_null() {
                        apply_traffic_light_layout(&*win_ptr, x_inset, bar_height);
                    }
                }
            });
            let token = center.addObserverForName_object_queue_usingBlock(
                Some(name),
                Some(target_obj),
                Some(&queue),
                &block,
            );
            HIDE_OBSERVERS.with(|list| list.borrow_mut().push(token));
        }

        // Native macOS fullscreen transition notifications
        let fs_events = [
            (NSWindowWillEnterFullScreenNotification, FullscreenEventKind::WillEnter),
            (NSWindowDidEnterFullScreenNotification, FullscreenEventKind::DidEnter),
            (NSWindowWillExitFullScreenNotification, FullscreenEventKind::WillExit),
            (NSWindowDidExitFullScreenNotification, FullscreenEventKind::DidExit),
        ];
        for (name, kind) in fs_events {
            let cb_clone = cb.clone();
            let block = RcBlock::new(move |notif: NonNull<NSNotification>| {
                if let Some(obj) = notif.as_ref().object() {
                    let win_ptr = Retained::as_ptr(&obj) as *const NSWindow;
                    if !win_ptr.is_null() {
                        let key = win_ptr as usize;
                        {
                            let mut map = window_fs_states().lock().unwrap();
                            let entry = map.entry(key).or_default();
                            match kind {
                                FullscreenEventKind::WillEnter => {
                                    entry.in_transition = true;
                                }
                                FullscreenEventKind::DidEnter => {
                                    entry.in_transition = false;
                                    entry.is_fullscreen = true;
                                }
                                FullscreenEventKind::WillExit => {
                                    entry.in_transition = true;
                                }
                                FullscreenEventKind::DidExit => {
                                    entry.in_transition = false;
                                    entry.is_fullscreen = false;
                                }
                            }
                        }
                        if matches!(kind, FullscreenEventKind::DidExit) {
                            apply_traffic_light_layout(&*win_ptr, x_inset, bar_height);
                        }
                        cb_clone(kind);
                    }
                }
            });
            let token = center.addObserverForName_object_queue_usingBlock(
                Some(name),
                Some(target_obj),
                Some(&queue),
                &block,
            );
            HIDE_OBSERVERS.with(|list| list.borrow_mut().push(token));
        }
    }
}

pub fn animate_webview_layer(
    webview: &tauri::Webview,
    from_dx: f64,
    from_opacity: f64,
    duration: f64,
) {
    use objc2::runtime::AnyObject;

    let _ = webview.with_webview(move |pv| unsafe {
        let ns_view = pv.inner() as *const NSView;
        if ns_view.is_null() {
            return;
        }
        let view_ref = &*ns_view;
        if !view_ref.wantsLayer() {
            view_ref.setWantsLayer(true);
        }
        let Some(layer) = view_ref.layer() else {
            return;
        };

        let timing = CAMediaTimingFunction::functionWithControlPoints(0.22, 1.0, 0.36, 1.0);

        let anim_op_name = NSString::from_str("wbViewOpacity");
        let anim_slide_name = NSString::from_str("wbViewSlide");
        layer.removeAnimationForKey(&anim_op_name);
        layer.removeAnimationForKey(&anim_slide_name);

        let opacity_key = NSString::from_str("opacity");
        let opacity_anim = CABasicAnimation::animationWithKeyPath(Some(&opacity_key));
        let from_op = NSNumber::numberWithDouble(from_opacity);
        let to_op = NSNumber::numberWithDouble(1.0);
        opacity_anim.setFromValue(Some(&*((&*from_op) as *const NSNumber as *const AnyObject)));
        opacity_anim.setToValue(Some(&*((&*to_op) as *const NSNumber as *const AnyObject)));
        opacity_anim.setDuration(duration);
        opacity_anim.setTimingFunction(Some(&timing));
        opacity_anim.setFillMode(kCAFillModeBackwards);
        opacity_anim.setRemovedOnCompletion(true);
        layer.addAnimation_forKey(opacity_anim.as_ref(), Some(&anim_op_name));

        if from_dx.abs() > 0.5 {
            let slide_key = NSString::from_str("transform.translation.x");
            let slide_anim = CABasicAnimation::animationWithKeyPath(Some(&slide_key));
            let from_x = NSNumber::numberWithDouble(from_dx);
            let to_x = NSNumber::numberWithDouble(0.0);
            slide_anim.setFromValue(Some(&*((&*from_x) as *const NSNumber as *const AnyObject)));
            slide_anim.setToValue(Some(&*((&*to_x) as *const NSNumber as *const AnyObject)));
            slide_anim.setDuration(duration);
            slide_anim.setTimingFunction(Some(&timing));
            slide_anim.setFillMode(kCAFillModeBackwards);
            slide_anim.setRemovedOnCompletion(true);
            layer.addAnimation_forKey(slide_anim.as_ref(), Some(&anim_slide_name));
        }
    });
}

#[allow(deprecated)]
unsafe fn card_border_color_for_view(view_ref: &NSView, border_alpha: f64) -> Retained<NSColor> {
    let is_light = view_ref
        .window()
        .and_then(|w| w.backgroundColor().colorUsingColorSpaceName(NSCalibratedRGBColorSpace))
        .map(|c| c.redComponent() > 0.5)
        .unwrap_or(false);
    if is_light {
        NSColor::colorWithSRGBRed_green_blue_alpha(
            224.0 / 255.0,
            108.0 / 255.0,
            117.0 / 255.0,
            (border_alpha * 3.0).min(0.48),
        )
    } else {
        NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, border_alpha)
    }
}

unsafe fn is_ns_view_in_webkit_fullscreen(view_ref: &NSView) -> bool {
    if view_ref.respondsToSelector(sel!(fullscreenState)) {
        let st: isize = msg_send![view_ref, fullscreenState];
        return st != 0;
    }
    false
}

pub(super) unsafe fn style_ns_view_card_on_main(
    view_ref: &NSView,
    corner_radius: f64,
    border_alpha: f64,
) {
    let (corner_radius, border_alpha) = if is_ns_view_in_webkit_fullscreen(view_ref) {
        (0.0, 0.0)
    } else {
        (corner_radius, border_alpha)
    };
    view_ref.setWantsLayer(true);
    let Some(layer) = view_ref.layer() else {
        return;
    };
    layer.setCornerRadius(corner_radius);
    if corner_radius > 0.1 {
        layer.setCornerCurve(kCACornerCurveContinuous);
        layer.setMasksToBounds(true);
    } else {
        layer.setMasksToBounds(false);
    }
    if border_alpha > 0.0 {
        let color = card_border_color_for_view(view_ref, border_alpha);
        let cg = color.CGColor();
        layer.setBorderWidth(1.0);
        layer.setBorderColor(Some(&cg));
    } else {
        layer.setBorderWidth(0.0);
        layer.setBorderColor(None);
    }
}

pub fn style_webview_card(webview: &tauri::Webview, corner_radius: f64, border_alpha: f64) {
    let _ = webview.with_webview(move |pv| unsafe {
        let ns_view = pv.inner() as *const NSView;
        if ns_view.is_null() {
            return;
        }
        style_ns_view_card_on_main(&*ns_view, corner_radius, border_alpha);
    });
}

pub fn animate_webview_card_appearance(
    webview: &tauri::Webview,
    corner_radius: f64,
    border_alpha: f64,
    duration: f64,
) {
    let _ = webview.with_webview(move |pv| unsafe {
        let ns_view = pv.inner() as *const NSView;
        if ns_view.is_null() {
            return;
        }
        let view_ref = &*ns_view;
        let (corner_radius, border_alpha) = if is_ns_view_in_webkit_fullscreen(view_ref) {
            (0.0, 0.0)
        } else {
            (corner_radius, border_alpha)
        };
        view_ref.setWantsLayer(true);
        let Some(layer) = view_ref.layer() else {
            return;
        };

        let prev_radius = layer.cornerRadius();
        let timing = CAMediaTimingFunction::functionWithControlPoints(0.22, 1.0, 0.36, 1.0);

        if duration > 0.01 && (prev_radius - corner_radius).abs() > 0.2 {
            let key = NSString::from_str("cornerRadius");
            let anim = CABasicAnimation::animationWithKeyPath(Some(&key));
            let from_v = NSNumber::numberWithDouble(prev_radius);
            let to_v = NSNumber::numberWithDouble(corner_radius);
            anim.setFromValue(Some(&*((&*from_v) as *const NSNumber as *const AnyObject)));
            anim.setToValue(Some(&*((&*to_v) as *const NSNumber as *const AnyObject)));
            anim.setDuration(duration);
            anim.setTimingFunction(Some(&timing));
            anim.setRemovedOnCompletion(true);
            let anim_name = NSString::from_str("wbCornerRadius");
            layer.removeAnimationForKey(&anim_name);
            layer.addAnimation_forKey(anim.as_ref(), Some(&anim_name));
        }

        layer.setCornerRadius(corner_radius);
        if corner_radius > 0.1 {
            layer.setCornerCurve(kCACornerCurveContinuous);
            layer.setMasksToBounds(true);
        } else {
            layer.setMasksToBounds(false);
        }
        if border_alpha > 0.0 {
            let color = card_border_color_for_view(view_ref, border_alpha);
            let cg = color.CGColor();
            layer.setBorderWidth(1.0);
            layer.setBorderColor(Some(&cg));
        } else {
            layer.setBorderWidth(0.0);
            layer.setBorderColor(None);
        }
    });
}

pub fn set_webview_border_alpha(webview: &tauri::Webview, border_alpha: f64) {
    let _ = webview.with_webview(move |pv| unsafe {
        let ns_view = pv.inner() as *const NSView;
        if ns_view.is_null() {
            return;
        }
        let view_ref = &*ns_view;
        let border_alpha = if is_ns_view_in_webkit_fullscreen(view_ref) {
            0.0
        } else {
            border_alpha
        };
        let Some(layer) = view_ref.layer() else {
            return;
        };
        if border_alpha > 0.0 {
            let color = card_border_color_for_view(view_ref, border_alpha);
            let cg = color.CGColor();
            layer.setBorderWidth(1.0);
            layer.setBorderColor(Some(&cg));
        } else {
            layer.setBorderWidth(0.0);
            layer.setBorderColor(None);
        }
    });
}

unsafe extern "C" fn compare_subviews_by_rank(
    a: *const NSView,
    b: *const NSView,
    ctx: *mut std::ffi::c_void,
) -> isize {
    let ranks = &*(ctx as *const Vec<(usize, usize)>);
    let ra = ranks
        .iter()
        .find(|(ptr, _)| *ptr == a as usize)
        .map(|(_, r)| *r)
        .unwrap_or(usize::MAX / 2);
    let rb = ranks
        .iter()
        .find(|(ptr, _)| *ptr == b as usize)
        .map(|(_, r)| *r)
        .unwrap_or(usize::MAX / 2);
    match ra.cmp(&rb) {
        std::cmp::Ordering::Less => -1,    // NSOrderedAscending
        std::cmp::Ordering::Equal => 0,    // NSOrderedSame
        std::cmp::Ordering::Greater => 1,  // NSOrderedDescending
    }
}

/// Reorders `view_ref` to the front or back of `superview` **in place** using
/// `sortSubviewsUsingFunction:context:` so AppKit never detaches the `WKWebView`
/// from its `NSWindow` (calling `addSubview:` on an existing subview triggers
/// `viewDidMoveToWindow` with `nil`, which causes WebKit to pause playing videos).
unsafe fn reorder_subview_in_place(superview: &NSView, target: *const NSView, to_front: bool) {
    let subviews = superview.subviews();
    let count = subviews.count();
    if count <= 1 {
        return;
    }
    let already_there = if to_front {
        subviews
            .lastObject()
            .map(|last| std::ptr::eq(&*last as *const NSView, target))
            .unwrap_or(false)
    } else {
        subviews
            .firstObject()
            .map(|first| std::ptr::eq(&*first as *const NSView, target))
            .unwrap_or(false)
    };
    if already_there {
        return;
    }
    let mut ranks: Vec<(usize, usize)> = Vec::with_capacity(count);
    for i in 0..count {
        let sub = subviews.objectAtIndex(i);
        let ptr = &*sub as *const NSView as usize;
        let rank = if ptr == target as usize {
            if to_front {
                usize::MAX
            } else {
                0
            }
        } else {
            i + 1
        };
        ranks.push((ptr, rank));
    }
    let cmp: unsafe extern "C" fn(*const NSView, *const NSView, *mut std::ffi::c_void) -> isize =
        compare_subviews_by_rank;
    let _: () = msg_send![
        superview,
        sortSubviewsUsingFunction: cmp,
        context: (&ranks as *const Vec<(usize, usize)> as *mut std::ffi::c_void)
    ];
}

pub fn bring_webview_to_front(webview: &tauri::Webview) {
    let _ = webview.with_webview(move |pv| unsafe {
        let ns_view = pv.inner() as *const NSView;
        if ns_view.is_null() {
            return;
        }
        let view_ref = &*ns_view;
        if let Some(superview) = view_ref.superview() {
            reorder_subview_in_place(&superview, ns_view, true);
        }
    });
}

pub fn send_webview_to_back(webview: &tauri::Webview) {
    let _ = webview.with_webview(move |pv| unsafe {
        let ns_view = pv.inner() as *const NSView;
        if ns_view.is_null() {
            return;
        }
        let view_ref = &*ns_view;
        if let Some(superview) = view_ref.superview() {
            reorder_subview_in_place(&superview, ns_view, false);
        }
    });
}

pub fn window_mouse_logical_pos_native(
    window: &tauri::Window,
) -> tokio::sync::oneshot::Receiver<Option<(f64, f64)>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let win_c = window.clone();
    let scheduled = window.run_on_main_thread(move || unsafe {
        let pos = win_c.ns_window().ok().and_then(|ns_win_ptr| {
            if ns_win_ptr.is_null() {
                return None;
            }
            let ns_win = &*(ns_win_ptr as *const NSWindow);
            let content_view = ns_win.contentView()?;
            let win_pt = ns_win.mouseLocationOutsideOfEventStream();
            let local = content_view.convertPoint_fromView(win_pt, None);
            let bounds = content_view.bounds();
            let top_y = if content_view.isFlipped() {
                local.y
            } else {
                bounds.size.height - local.y
            };
            Some((local.x, top_y))
        });
        if let Some(sender) = tx_cell.lock().unwrap().take() {
            let _ = sender.send(pos);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(None);
        }
    }
    rx
}

pub fn is_cursor_inside_webview_native(
    webview: &tauri::Webview,
    pad_top: f64,
    pad_side: f64,
    pad_bottom: f64,
) -> tokio::sync::oneshot::Receiver<bool> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = webview.with_webview(move |pv| unsafe {
        let mut inside = false;
        let ns_view = pv.inner() as *const NSView;
        if !ns_view.is_null() {
            let view_ref = &*ns_view;
            if !view_ref.isHidden() {
                if let Some(window) = view_ref.window() {
                    let win_pt = window.mouseLocationOutsideOfEventStream();
                    let local_pt = view_ref.convertPoint_fromView(win_pt, None);
                    let bounds = view_ref.bounds();
                    let x_ok = local_pt.x >= bounds.origin.x - pad_side
                        && local_pt.x <= bounds.origin.x + bounds.size.width + pad_side;
                    let y_ok = if view_ref.isFlipped() {
                        local_pt.y >= bounds.origin.y - pad_top
                            && local_pt.y
                                <= bounds.origin.y + bounds.size.height + pad_bottom
                    } else {
                        local_pt.y >= bounds.origin.y - pad_bottom
                            && local_pt.y <= bounds.origin.y + bounds.size.height + pad_top
                    };
                    inside = x_ok && y_ok;
                }
            }
        }
        if let Some(sender) = tx_cell.lock().unwrap().take() {
            let _ = sender.send(inside);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(false);
        }
    }
    rx
}

pub fn pick_home_background_image_native(
    app: &tauri::AppHandle,
) -> tokio::sync::oneshot::Receiver<Option<PathBuf>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = app.run_on_main_thread(move || {
        let res = MainThreadMarker::new().and_then(|mtm| {
            let panel = NSOpenPanel::openPanel(mtm);
            panel.setCanChooseFiles(true);
            panel.setCanChooseDirectories(false);
            panel.setCanCreateDirectories(false);
            panel.setAllowsMultipleSelection(false);
            panel.setTitle(Some(&NSString::from_str("Choose Home Background")));
            panel.setPrompt(Some(&NSString::from_str("Choose")));
            #[allow(deprecated)]
            {
                let exts = NSArray::from_slice(&[
                    &*NSString::from_str("png"),
                    &*NSString::from_str("jpg"),
                    &*NSString::from_str("jpeg"),
                    &*NSString::from_str("webp"),
                    &*NSString::from_str("gif"),
                    &*NSString::from_str("avif"),
                    &*NSString::from_str("bmp"),
                    &*NSString::from_str("tif"),
                    &*NSString::from_str("tiff"),
                    &*NSString::from_str("heic"),
                    &*NSString::from_str("heif"),
                ]);
                panel.setAllowedFileTypes(Some(&exts));
            }
            if let Some(home) = std::env::var_os("HOME") {
                let pics = PathBuf::from(home).join("Pictures");
                if pics.exists() {
                    let dir_str = NSString::from_str(&pics.to_string_lossy());
                    let dir_url = NSURL::fileURLWithPath_isDirectory(&dir_str, true);
                    panel.setDirectoryURL(Some(&dir_url));
                }
            }
            if panel.runModal() == 1 {
                panel
                    .URL()
                    .and_then(|u| u.path())
                    .map(|p| PathBuf::from(p.to_string()))
            } else {
                None
            }
        });
        if let Some(sender) = tx_cell.lock().unwrap().take() {
            let _ = sender.send(res);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(None);
        }
    }
    rx
}

pub fn pick_download_folder_native(
    app: &tauri::AppHandle,
    initial_dir: Option<PathBuf>,
) -> tokio::sync::oneshot::Receiver<Option<String>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = app.run_on_main_thread(move || {
        let res = MainThreadMarker::new().and_then(|mtm| {
            let panel = NSOpenPanel::openPanel(mtm);
            panel.setCanChooseFiles(false);
            panel.setCanChooseDirectories(true);
            panel.setCanCreateDirectories(true);
            panel.setAllowsMultipleSelection(false);
            panel.setPrompt(Some(&NSString::from_str("Choose")));
            if let Some(dir) = initial_dir.as_ref().filter(|p| p.exists()) {
                let dir_str = NSString::from_str(&dir.to_string_lossy());
                let dir_url = NSURL::fileURLWithPath_isDirectory(&dir_str, true);
                panel.setDirectoryURL(Some(&dir_url));
            }
            if panel.runModal() == 1 {
                panel
                    .URL()
                    .and_then(|u| u.path())
                    .map(|p| p.to_string())
            } else {
                None
            }
        });
        if let Some(sender) = tx_cell.lock().unwrap().take() {
            let _ = sender.send(res);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(None);
        }
    }
    rx
}

pub fn pick_save_path_native(
    app: &tauri::AppHandle,
    initial_dir: Option<PathBuf>,
    suggested_name: String,
) -> tokio::sync::oneshot::Receiver<Option<PathBuf>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = app.run_on_main_thread(move || {
        let res = MainThreadMarker::new().and_then(|mtm| {
            let panel = NSSavePanel::savePanel(mtm);
            panel.setCanCreateDirectories(true);
            if !suggested_name.trim().is_empty() {
                panel.setNameFieldStringValue(&NSString::from_str(suggested_name.trim()));
            }
            if let Some(dir) = initial_dir.as_ref().filter(|p| p.exists()) {
                let dir_str = NSString::from_str(&dir.to_string_lossy());
                let dir_url = NSURL::fileURLWithPath_isDirectory(&dir_str, true);
                panel.setDirectoryURL(Some(&dir_url));
            }
            if panel.runModal() == 1 {
                panel
                    .URL()
                    .and_then(|u| u.path())
                    .map(|p| PathBuf::from(p.to_string()))
            } else {
                None
            }
        });
        if let Some(sender) = tx_cell.lock().unwrap().take() {
            let _ = sender.send(res);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(None);
        }
    }
    rx
}

/// Returns a single shared ephemeral `WKWebsiteDataStore` for this window/process so all tabs
/// in a Private Browsing window share in-memory cookies/logins while staying completely
/// isolated from normal browsing and vanishing on window close.

fn escape_err_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub fn detect_system_dark_mode_native() -> bool {
    unsafe {
        let Some(cls) = AnyClass::get(c"NSUserDefaults") else {
            return false;
        };
        let defaults: Option<Retained<AnyObject>> = msg_send![cls, standardUserDefaults];
        let Some(defaults) = defaults else {
            return false;
        };
        let key = NSString::from_str("AppleInterfaceStyle");
        let val: Option<Retained<NSString>> = msg_send![&*defaults, stringForKey: &*key];
        val.map(|s| s.to_string().eq_ignore_ascii_case("Dark"))
            .unwrap_or(false)
    }
}

pub fn set_window_appearance_native(ns_window_ptr: *mut std::ffi::c_void, mode: &str) {
    if ns_window_ptr.is_null() {
        return;
    }
    unsafe {
        let ns_win = ns_window_ptr as *mut AnyObject;
        if mode == "system" {
            let null_app: *mut AnyObject = std::ptr::null_mut();
            let _: () = msg_send![ns_win, setAppearance: null_app];
            return;
        }
        let Some(app_cls) = AnyClass::get(c"NSAppearance") else {
            return;
        };
        let name = if mode == "light" {
            "NSAppearanceNameAqua"
        } else {
            "NSAppearanceNameDarkAqua"
        };
        let ns_name = NSString::from_str(name);
        let appearance: Option<Retained<AnyObject>> =
            msg_send![app_cls, appearanceNamed: &*ns_name];
        if let Some(ref app_obj) = appearance {
            let _: () = msg_send![ns_win, setAppearance: &**app_obj];
        }
    }
}

pub fn register_system_theme_observer<F: Fn() + Send + Sync + 'static>(on_change: F) {
    let cb = Arc::new(on_change);
    unsafe {
        let Some(cls) = AnyClass::get(c"NSDistributedNotificationCenter") else {
            return;
        };
        let center: Option<Retained<NSNotificationCenter>> = msg_send![cls, defaultCenter];
        let Some(center) = center else {
            return;
        };
        let queue = NSOperationQueue::mainQueue();
        let name = NSString::from_str("AppleInterfaceThemeChangedNotification");
        let block = RcBlock::new(move |_notif: NonNull<NSNotification>| {
            cb();
        });
        let token = center.addObserverForName_object_queue_usingBlock(
            Some(&name),
            None,
            Some(&queue),
            &block,
        );
        HIDE_OBSERVERS.with(|list| list.borrow_mut().push(token));
    }
}

pub(super) fn build_https_only_warning_html(http_url: &str, detail: &str) -> String {
    let safe_url = escape_err_html(http_url);
    let safe_detail = escape_err_html(detail);
    let encoded = percent_encoding::utf8_percent_encode(
        http_url,
        percent_encoding::NON_ALPHANUMERIC,
    )
    .to_string();
    let allow_href = format!("navigator-https-allow://{encoded}");
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8" />
<meta name="viewport" content="width=device-width,initial-scale=1" />
<title>HTTPS Connection Unavailable</title>
<style>
:root {{ color-scheme: light dark; }}
body {{
  margin: 0; min-height: 100vh; display: flex; align-items: center; justify-content: center;
  font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", sans-serif;
  background: #141519; color: #f1f3f7;
}}
@media (prefers-color-scheme: light) {{
  body {{ background: #fbf4f2; color: #2b2121; }}
  .card {{ background: #ffffff; border-color: rgba(224,108,117,0.22); box-shadow: 0 12px 36px rgba(58,43,43,0.08); }}
  .url {{ background: rgba(0,0,0,0.045); color: #4b3d3d; }}
  .desc {{ color: #5c4b4b; }}
  .btn-secondary {{ background: rgba(0,0,0,0.06); color: #2b2121; }}
  .btn-secondary:hover {{ background: rgba(0,0,0,0.1); }}
}}
.card {{
  width: min(480px, 88vw); padding: 30px 28px; border-radius: 16px;
  background: rgba(255,255,255,0.04); border: 1px solid rgba(255,255,255,0.09);
  box-shadow: 0 20px 50px rgba(0,0,0,0.35);
}}
.icon {{
  width: 40px; height: 40px; border-radius: 11px; display: inline-flex;
  align-items: center; justify-content: center; margin-bottom: 16px;
  background: rgba(245, 158, 11, 0.16); color: #f59e0b;
}}
h1 {{ margin: 0 0 8px; font-size: 20px; font-weight: 600; letter-spacing: -0.015em; }}
.desc {{ margin: 0 0 14px; font-size: 13.5px; line-height: 1.5; color: #a7afbe; }}
.url {{
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 11.5px;
  padding: 8px 10px; border-radius: 8px; background: rgba(255,255,255,0.05);
  color: #c5ccd9; word-break: break-all; margin-bottom: 18px;
}}
.actions {{ display: flex; align-items: center; justify-content: flex-end; gap: 10px; flex-wrap: wrap; }}
a.btn, button.btn {{
  appearance: none; border: none; border-radius: 9px; padding: 8px 15px;
  font-size: 13px; font-weight: 500; cursor: pointer; text-decoration: none; display: inline-block;
}}
.btn-primary {{ background: #3b82f6; color: #fff; }}
.btn-primary:hover {{ background: #2563eb; }}
.btn-secondary {{ background: rgba(255,255,255,0.09); color: #f1f3f7; }}
.btn-secondary:hover {{ background: rgba(255,255,255,0.14); }}
.detail {{ font-size: 11px; color: #7a8294; margin-right: auto; }}
</style>
</head>
<body>
  <div class="card">
<div class="icon">
  <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10z"></path><line x1="12" y1="8" x2="12" y2="12"></line><line x1="12" y1="16" x2="12.01" y2="16"></line></svg>
</div>
<h1>HTTPS-Only Mode Alert</h1>
<p class="desc">A secure HTTPS version of this site isn’t available. Information you send over HTTP isn’t encrypted and could be seen by others.</p>
<div class="url">{safe_url}</div>
<div class="actions">
  <span class="detail">{safe_detail}</span>
  <a class="btn btn-secondary" href="{allow_href}">Continue to HTTP Site</a>
  <button type="button" class="btn btn-primary" id="goBackBtn">Go Back</button>
</div>
  </div>
  <script>
document.getElementById('goBackBtn').addEventListener('click', function() {{
  if (history.length > 1) history.back(); else window.close();
}});
  </script>
</body>
</html>"#
    )
}

pub(super) fn build_navigation_error_html(url: &str, code: isize, description: &str) -> String {
    let (headline, detail) = match code {
        -1009 => (
            "You’re offline",
            "Check your Wi-Fi or network connection, then try loading the page again.",
        ),
        -1003 => (
            "Server not found",
            "Navigator couldn’t find the server for this address. Check the URL for typos.",
        ),
        -1001 => (
            "Connection timed out",
            "The server took too long to respond. It may be temporarily overloaded or unreachable.",
        ),
        -1004 => (
            "Can’t connect to server",
            "The server refused or closed the connection before sending a response.",
        ),
        -1206..=-1200 => (
            "Connection isn’t private",
            "This site’s TLS/SSL certificate couldn’t be verified securely.",
        ),
        _ => (
            "This page couldn’t be loaded",
            "An unexpected network error interrupted loading this page.",
        ),
    };
    let safe_url = escape_err_html(url);
    let safe_desc = escape_err_html(description);
    let url_js = serde_json::to_string(url).unwrap_or_else(|_| "\"\"".to_string());
    format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="UTF-8" />
<meta name="viewport" content="width=device-width,initial-scale=1" />
<title>{headline}</title>
<style>
:root {{ color-scheme: light dark; }}
body {{
  margin: 0; min-height: 100vh; display: flex; align-items: center; justify-content: center;
  font-family: -apple-system, BlinkMacSystemFont, "SF Pro Text", sans-serif;
  background: #141519; color: #f1f3f7;
}}
@media (prefers-color-scheme: light) {{
  body {{ background: #f6f7f9; color: #16181d; }}
  .card {{ background: #ffffff; border-color: rgba(0,0,0,0.08); box-shadow: 0 12px 36px rgba(0,0,0,0.06); }}
  .url {{ background: rgba(0,0,0,0.045); color: #4b5262; }}
  .desc {{ color: #5c6373; }}
  .code {{ color: #7e8594; }}
}}
.card {{
  width: min(460px, 88vw); padding: 30px 28px; border-radius: 16px;
  background: rgba(255,255,255,0.04); border: 1px solid rgba(255,255,255,0.09);
  box-shadow: 0 20px 50px rgba(0,0,0,0.35);
}}
.icon {{
  width: 40px; height: 40px; border-radius: 11px; display: inline-flex;
  align-items: center; justify-content: center; margin-bottom: 16px;
  background: rgba(245, 158, 11, 0.14); color: #f59e0b;
}}
h1 {{ margin: 0 0 8px; font-size: 20px; font-weight: 600; letter-spacing: -0.015em; }}
.desc {{ margin: 0 0 14px; font-size: 13.5px; line-height: 1.5; color: #a7afbe; }}
.url {{
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace; font-size: 11.5px;
  padding: 8px 10px; border-radius: 8px; background: rgba(255,255,255,0.05);
  color: #c5ccd9; word-break: break-all; margin-bottom: 18px;
}}
.actions {{ display: flex; align-items: center; justify-content: space-between; gap: 12px; }}
button {{
  appearance: none; border: none; border-radius: 9px; padding: 8px 16px;
  font-size: 13px; font-weight: 500; cursor: pointer;
  background: #3b82f6; color: #fff;
}}
button:hover {{ background: #2563eb; }}
.code {{ font-size: 11px; color: #7a8294; }}
</style>
</head>
<body>
  <div class="card">
<div class="icon">
  <svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"></circle><line x1="12" y1="8" x2="12" y2="12"></line><line x1="12" y1="16" x2="12.01" y2="16"></line></svg>
</div>
<h1>{headline}</h1>
<p class="desc">{detail}</p>
<div class="url">{safe_url}</div>
<div class="actions">
  <button type="button" id="retryBtn">Try Again</button>
  <span class="code">{safe_desc} ({code})</span>
</div>
  </div>
  <script>
document.getElementById('retryBtn').addEventListener('click', function() {{
  location.href = {url_js};
}});
  </script>
</body>
</html>"#
    )
}

pub fn pick_import_bookmarks_html_native(
    app: &tauri::AppHandle,
) -> tokio::sync::oneshot::Receiver<Option<PathBuf>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = app.run_on_main_thread(move || {
        let res = MainThreadMarker::new().and_then(|mtm| {
            let panel = NSOpenPanel::openPanel(mtm);
            panel.setCanChooseFiles(true);
            panel.setCanChooseDirectories(false);
            panel.setCanCreateDirectories(false);
            panel.setAllowsMultipleSelection(false);
            panel.setTitle(Some(&NSString::from_str("Import Bookmarks HTML")));
            panel.setPrompt(Some(&NSString::from_str("Import")));
            #[allow(deprecated)]
            {
                let exts = NSArray::from_slice(&[
                    &*NSString::from_str("html"),
                    &*NSString::from_str("htm"),
                ]);
                panel.setAllowedFileTypes(Some(&exts));
            }
            let modal = panel.runModal();
            if modal == 1 {
                panel
                    .URL()
                    .and_then(|u| u.path())
                    .map(|p| PathBuf::from(p.to_string()))
            } else {
                None
            }
        });
        if let Some(sender) = tx_cell.lock().unwrap().take() {
            let _ = sender.send(res);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(None);
        }
    }
    rx
}

pub fn pick_import_csv_native(
    app: &tauri::AppHandle,
) -> tokio::sync::oneshot::Receiver<Option<PathBuf>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = app.run_on_main_thread(move || {
        let res = MainThreadMarker::new().and_then(|mtm| {
            let panel = NSOpenPanel::openPanel(mtm);
            panel.setCanChooseFiles(true);
            panel.setCanChooseDirectories(false);
            panel.setCanCreateDirectories(false);
            panel.setAllowsMultipleSelection(false);
            panel.setTitle(Some(&NSString::from_str("Import Passwords CSV")));
            panel.setPrompt(Some(&NSString::from_str("Import")));
            #[allow(deprecated)]
            {
                let exts = NSArray::from_slice(&[&*NSString::from_str("csv")]);
                panel.setAllowedFileTypes(Some(&exts));
            }
            if panel.runModal() == 1 {
                panel
                    .URL()
                    .and_then(|u| u.path())
                    .map(|p| PathBuf::from(p.to_string()))
            } else {
                None
            }
        });
        if let Some(sender) = tx_cell.lock().unwrap().take() {
            let _ = sender.send(res);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(None);
        }
    }
    rx
}

pub fn pick_export_csv_native(
    app: &tauri::AppHandle,
    default_name: String,
) -> tokio::sync::oneshot::Receiver<Option<PathBuf>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = app.run_on_main_thread(move || {
        let res = MainThreadMarker::new().and_then(|mtm| {
            let panel = NSSavePanel::savePanel(mtm);
            panel.setCanCreateDirectories(true);
            panel.setTitle(Some(&NSString::from_str("Export Passwords CSV")));
            panel.setPrompt(Some(&NSString::from_str("Export")));
            panel.setNameFieldStringValue(&NSString::from_str(&default_name));
            #[allow(deprecated)]
            {
                let exts = NSArray::from_slice(&[&*NSString::from_str("csv")]);
                panel.setAllowedFileTypes(Some(&exts));
            }
            if panel.runModal() == 1 {
                panel
                    .URL()
                    .and_then(|u| u.path())
                    .map(|p| PathBuf::from(p.to_string()))
            } else {
                None
            }
        });
        if let Some(sender) = tx_cell.lock().unwrap().take() {
            let _ = sender.send(res);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(None);
        }
    }
    rx
}

pub fn pick_export_bookmarks_html_native(
    app: &tauri::AppHandle,
) -> tokio::sync::oneshot::Receiver<Option<PathBuf>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = app.run_on_main_thread(move || {
        let res = MainThreadMarker::new().and_then(|mtm| {
            let panel = NSSavePanel::savePanel(mtm);
            panel.setCanCreateDirectories(true);
            panel.setTitle(Some(&NSString::from_str("Export Bookmarks")));
            panel.setPrompt(Some(&NSString::from_str("Export")));
            panel.setNameFieldStringValue(&NSString::from_str("Navigator-Bookmarks.html"));
            let modal = panel.runModal();
            if modal == 1 {
                panel
                    .URL()
                    .and_then(|u| u.path())
                    .map(|p| PathBuf::from(p.to_string()))
            } else {
                None
            }
        });
        if let Some(sender) = tx_cell.lock().unwrap().take() {
            let _ = sender.send(res);
        }
    });
    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(None);
        }
    }
    rx
}


/// Show a native macOS confirmation dialog when closing a window or quitting Navigator
/// with multiple open tabs. Must be invoked on the main thread (such as inside
/// `WindowEvent::CloseRequested` or `RunEvent::ExitRequested`).
pub fn confirm_close_tabs_native(
    tab_count: usize,
    window_count: usize,
    is_app_quit: bool,
) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return true;
    };
    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(NSAlertStyle::Warning);
    if is_app_quit {
        alert.setMessageText(&NSString::from_str("Quit Navigator?"));
        let info = if window_count > 1 {
            format!(
                "You have {tab_count} open tabs across {window_count} windows. Are you sure you want to quit?"
            )
        } else {
            format!("You have {tab_count} open tabs. Are you sure you want to quit?")
        };
        alert.setInformativeText(&NSString::from_str(&info));
        alert.addButtonWithTitle(&NSString::from_str("Quit"));
        alert.addButtonWithTitle(&NSString::from_str("Cancel"));
    } else {
        alert.setMessageText(&NSString::from_str(&format!("Close {tab_count} tabs?")));
        let info = format!(
            "You are about to close {tab_count} open tabs. Are you sure you want to continue?"
        );
        alert.setInformativeText(&NSString::from_str(&info));
        alert.addButtonWithTitle(&NSString::from_str("Close Tabs"));
        alert.addButtonWithTitle(&NSString::from_str("Cancel"));
    }
    alert.runModal() == NSAlertFirstButtonReturn
}

// ── Native macOS Split View Dividers ─────────────────────────────────────────

type SplitDividerCb = Arc<dyn Fn(SplitDividerEvent) + Send + Sync>;
static SPLIT_DIVIDER_CB: OnceLock<Mutex<Option<SplitDividerCb>>> = OnceLock::new();

pub fn register_split_divider_callback<F>(cb: F)
where
    F: Fn(SplitDividerEvent) + Send + Sync + 'static,
{
    let cell = SPLIT_DIVIDER_CB.get_or_init(|| Mutex::new(None));
    *cell.lock().unwrap() = Some(Arc::new(cb));
}

fn emit_split_divider_event(ev: SplitDividerEvent) {
    let cb = SPLIT_DIVIDER_CB
        .get()
        .and_then(|c| c.lock().unwrap().clone());
    if let Some(f) = cb {
        f(ev);
    }
}

pub struct SplitDividerMenuTargetIvars {
    picked: RefCell<Option<isize>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WbSplitDividerMenuTarget"]
    #[ivars = SplitDividerMenuTargetIvars]
    struct WbSplitDividerMenuTarget;

    impl WbSplitDividerMenuTarget {
        #[unsafe(method(wbPickDividerMenuItem:))]
        unsafe fn wb_pick_divider_menu_item(&self, sender: *mut AnyObject) {
            if !sender.is_null() {
                let tag: isize = msg_send![sender, tag];
                *self.ivars().picked.borrow_mut() = Some(tag);
            }
        }
    }
);

impl WbSplitDividerMenuTarget {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let alloc = mtm
            .alloc::<Self>()
            .set_ivars(SplitDividerMenuTargetIvars {
                picked: RefCell::new(None),
            });
        unsafe { msg_send![super(alloc), init] }
    }
}

pub struct SplitDividerIvars {
    win_id: RefCell<String>,
    divider_index: Cell<usize>,
    pane_count: Cell<usize>,
    can_add_pane: Cell<bool>,
    can_equalize: Cell<bool>,
    is_light: Cell<bool>,
    hovering: Cell<bool>,
    dragging: Cell<bool>,
    pill_layer: RefCell<Option<Retained<CALayer>>>,
    tracking_area: RefCell<Option<Retained<AnyObject>>>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "WbSplitDividerView"]
    #[ivars = SplitDividerIvars]
    pub struct WbSplitDividerView;

    impl WbSplitDividerView {
        #[unsafe(method(acceptsFirstMouse:))]
        unsafe fn accepts_first_mouse(&self, _event: *mut NSEvent) -> Bool {
            Bool::YES
        }

        #[unsafe(method(resetCursorRects))]
        unsafe fn reset_cursor_rects(&self) {
            if let Some(cursor_cls) = AnyClass::get(c"NSCursor") {
                let cursor: *mut AnyObject = msg_send![cursor_cls, resizeLeftRightCursor];
                if !cursor.is_null() {
                    let bounds: NSRect = self.bounds();
                    let _: () = msg_send![self, addCursorRect: bounds, cursor: cursor];
                }
            }
        }

        #[unsafe(method(updateTrackingAreas))]
        unsafe fn update_tracking_areas(&self) {
            if let Some(old) = self.ivars().tracking_area.borrow_mut().take() {
                let _: () = msg_send![self, removeTrackingArea: &*old];
            }
            if let Some(ta_cls) = AnyClass::get(c"NSTrackingArea") {
                // NSTrackingMouseEnteredAndExited | NSTrackingActiveInKeyWindow | NSTrackingInVisibleRect
                let opts: usize = 0x01 | 0x20 | 0x200;
                let bounds: NSRect = self.bounds();
                let alloc: *mut AnyObject = msg_send![ta_cls, alloc];
                let ta: *mut AnyObject = msg_send![
                    alloc,
                    initWithRect: bounds,
                    options: opts,
                    owner: self,
                    userInfo: std::ptr::null::<AnyObject>()
                ];
                if !ta.is_null() {
                    let _: () = msg_send![self, addTrackingArea: ta];
                    if let Some(retained) = Retained::from_raw(ta) {
                        *self.ivars().tracking_area.borrow_mut() = Some(retained);
                    }
                }
            }
            let _: () = msg_send![super(self), updateTrackingAreas];
        }

        #[unsafe(method(setFrameSize:))]
        unsafe fn set_frame_size(&self, new_size: NSSize) {
            let _: () = msg_send![super(self), setFrameSize: new_size];
            self.update_pill_visuals();
        }

        #[unsafe(method(mouseEntered:))]
        unsafe fn mouse_entered(&self, _event: *mut NSEvent) {
            self.ivars().hovering.set(true);
            self.update_pill_visuals();
        }

        #[unsafe(method(mouseExited:))]
        unsafe fn mouse_exited(&self, _event: *mut NSEvent) {
            self.ivars().hovering.set(false);
            self.update_pill_visuals();
        }

        #[unsafe(method(mouseDown:))]
        unsafe fn mouse_down(&self, event: *mut NSEvent) {
            if event.is_null() {
                return;
            }
            let ev_ref = &*event;
            let flags: usize = msg_send![ev_ref, modifierFlags];
            // NSEventModifierFlagControl = 1 << 18
            if (flags & (1 << 18)) != 0 {
                self.show_context_menu(event);
                return;
            }
            let click_count = ev_ref.clickCount();
            let win_id = self.ivars().win_id.borrow().clone();
            let idx = self.ivars().divider_index.get();
            if click_count >= 2 {
                emit_split_divider_event(SplitDividerEvent::Reset {
                    win_id,
                    divider_index: idx,
                });
                return;
            }
            self.ivars().dragging.set(true);
            self.update_pill_visuals();
            let loc = ev_ref.locationInWindow();
            emit_split_divider_event(SplitDividerEvent::Drag {
                win_id,
                divider_index: idx,
                window_x: loc.x,
            });
        }

        #[unsafe(method(mouseDragged:))]
        unsafe fn mouse_dragged(&self, event: *mut NSEvent) {
            if event.is_null() || !self.ivars().dragging.get() {
                return;
            }
            let loc = (&*event).locationInWindow();
            let win_id = self.ivars().win_id.borrow().clone();
            let idx = self.ivars().divider_index.get();
            emit_split_divider_event(SplitDividerEvent::Drag {
                win_id,
                divider_index: idx,
                window_x: loc.x,
            });
        }

        #[unsafe(method(mouseUp:))]
        unsafe fn mouse_up(&self, _event: *mut NSEvent) {
            if !self.ivars().dragging.get() {
                return;
            }
            self.ivars().dragging.set(false);
            self.update_pill_visuals();
            let win_id = self.ivars().win_id.borrow().clone();
            emit_split_divider_event(SplitDividerEvent::EndDrag { win_id });
        }

        #[unsafe(method(rightMouseDown:))]
        unsafe fn right_mouse_down(&self, event: *mut NSEvent) {
            self.show_context_menu(event);
        }
    }
);

impl WbSplitDividerView {
    unsafe fn show_context_menu(&self, event: *mut NSEvent) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let (Some(menu_cls), Some(item_cls)) =
            (AnyClass::get(c"NSMenu"), AnyClass::get(c"NSMenuItem"))
        else {
            return;
        };

        self.ivars().dragging.set(false);

        let pane_count = self.ivars().pane_count.get().max(2);
        let can_add_pane = self.ivars().can_add_pane.get();
        let can_equalize = self.ivars().can_equalize.get();
        let idx = self.ivars().divider_index.get();
        let win_id = self.ivars().win_id.borrow().clone();

        let target = WbSplitDividerMenuTarget::new(mtm);
        let menu: *mut AnyObject = msg_send![menu_cls, alloc];
        let empty = NSString::from_str("");
        let menu: *mut AnyObject = msg_send![menu, initWithTitle: &*empty];
        let _: () = msg_send![menu, setAutoenablesItems: Bool::NO];

        let add_item = |title: &str, tag: isize, enabled: bool, symbol: &str| {
            let item: *mut AnyObject = msg_send![item_cls, alloc];
            let ns_t = NSString::from_str(title);
            let ns_k = NSString::from_str("");
            let item: *mut AnyObject = msg_send![
                item,
                initWithTitle: &*ns_t,
                action: sel!(wbPickDividerMenuItem:),
                keyEquivalent: &*ns_k
            ];
            let _: () = msg_send![item, setTarget: &*target];
            let _: () = msg_send![item, setTag: tag];
            let _: () = msg_send![item, setEnabled: Bool::new(enabled)];
            if let Some(img_cls) = AnyClass::get(c"NSImage") {
                let ns_sym = NSString::from_str(symbol);
                let img: *mut AnyObject = msg_send![
                    img_cls,
                    imageWithSystemSymbolName: &*ns_sym,
                    accessibilityDescription: std::ptr::null::<NSString>()
                ];
                if !img.is_null() {
                    let _: () = msg_send![item, setImage: img];
                }
            }
            let _: () = msg_send![menu, addItem: item];
            let _: () = msg_send![item, release];
        };

        let swap_label = if pane_count > 2 {
            "Swap Adjacent Tabs"
        } else {
            "Swap Tabs"
        };
        add_item(swap_label, 1, true, "arrow.left.arrow.right");
        add_item(
            "Equalize Widths",
            2,
            can_equalize,
            if pane_count > 2 {
                "rectangle.split.3x1"
            } else {
                "rectangle.split.2x1"
            },
        );
        if can_add_pane {
            add_item("New Split Tab", 3, true, "plus.square.on.square");
        }

        let sep1: *mut AnyObject = msg_send![item_cls, separatorItem];
        let _: () = msg_send![menu, addItem: sep1];

        if pane_count > 2 {
            add_item(
                "Remove Left Tab from Split",
                4,
                true,
                "rectangle.portrait.and.arrow.right",
            );
            add_item(
                "Remove Right Tab from Split",
                5,
                true,
                "rectangle.portrait.and.arrow.forward",
            );
        }
        add_item("Exit Split View", 6, true, "rectangle.arrowtriangle.2.outward");

        let sep2: *mut AnyObject = msg_send![item_cls, separatorItem];
        let _: () = msg_send![menu, addItem: sep2];

        add_item("Close Left Tab", 7, true, "xmark");
        add_item("Close Right Tab", 8, true, "xmark");

        let local_pt = if !event.is_null() {
            let win_pt = (&*event).locationInWindow();
            self.convertPoint_fromView(win_pt, None)
        } else {
            let b = self.bounds();
            NSPoint::new(b.size.width * 0.5, b.size.height * 0.5)
        };

        let _: Bool = msg_send![
            menu,
            popUpMenuPositioningItem: std::ptr::null::<AnyObject>(),
            atLocation: local_pt,
            inView: self
        ];
        let _: () = msg_send![menu, release];

        self.ivars().hovering.set(false);
        self.update_pill_visuals();

        let picked = *target.ivars().picked.borrow();
        let ev = match picked {
            Some(1) => Some(SplitDividerEvent::SwapAdjacent {
                win_id,
                divider_index: idx,
            }),
            Some(2) => Some(SplitDividerEvent::Reset {
                win_id,
                divider_index: idx,
            }),
            Some(3) => Some(SplitDividerEvent::NewSplitTab { win_id }),
            Some(4) => Some(SplitDividerEvent::RemovePane {
                win_id,
                pane_index: idx,
            }),
            Some(5) => Some(SplitDividerEvent::RemovePane {
                win_id,
                pane_index: idx + 1,
            }),
            Some(6) => Some(SplitDividerEvent::UnsplitAll { win_id }),
            Some(7) => Some(SplitDividerEvent::ClosePane {
                win_id,
                pane_index: idx,
            }),
            Some(8) => Some(SplitDividerEvent::ClosePane {
                win_id,
                pane_index: idx + 1,
            }),
            _ => None,
        };
        if let Some(ev) = ev {
            emit_split_divider_event(ev);
        }
    }

    unsafe fn new(mtm: MainThreadMarker, win_id: String, divider_index: usize, is_light: bool) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(SplitDividerIvars {
            win_id: RefCell::new(win_id),
            divider_index: Cell::new(divider_index),
            pane_count: Cell::new(2),
            can_add_pane: Cell::new(false),
            can_equalize: Cell::new(false),
            is_light: Cell::new(is_light),
            hovering: Cell::new(false),
            dragging: Cell::new(false),
            pill_layer: RefCell::new(None),
            tracking_area: RefCell::new(None),
        });
        let view: Retained<Self> = msg_send![super(this), initWithFrame: NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(8.0, 100.0))];
        view.setWantsLayer(true);
        if let Some(root_layer) = view.layer() {
            let pill = CALayer::layer();
            pill.setCornerRadius(1.75);
            root_layer.addSublayer(&pill);
            *view.ivars().pill_layer.borrow_mut() = Some(pill);
        }
        view.update_pill_visuals();
        view
    }

    unsafe fn update_pill_visuals(&self) {
        let pill_opt = self.ivars().pill_layer.borrow().clone();
        let Some(pill) = pill_opt else {
            return;
        };
        let bounds = self.bounds();
        let is_active = self.ivars().dragging.get();
        let is_hover = self.ivars().hovering.get();
        let is_light = self.ivars().is_light.get();

        let pill_w = if is_active { 4.0 } else if is_hover { 3.5 } else { 2.5 };
        let pill_h = (bounds.size.height - 24.0).clamp(24.0, if is_active { 68.0 } else if is_hover { 56.0 } else { 36.0 });
        let px = ((bounds.size.width - pill_w) * 0.5).round();
        let py = ((bounds.size.height - pill_h) * 0.5).round();
        let pill_rect = NSRect::new(NSPoint::new(px, py), NSSize::new(pill_w, pill_h));

        if let Some(tx_cls) = AnyClass::get(c"CATransaction") {
            let _: () = msg_send![tx_cls, begin];
            let _: () = msg_send![tx_cls, setDisableActions: Bool::YES];
            let _: () = msg_send![&*pill, setFrame: pill_rect];
            pill.setCornerRadius(pill_w * 0.5);
            let color = if is_light {
                let alpha = if is_active { 0.90 } else if is_hover { 0.65 } else { 0.28 };
                NSColor::colorWithSRGBRed_green_blue_alpha(
                    224.0 / 255.0,
                    108.0 / 255.0,
                    117.0 / 255.0,
                    alpha,
                )
            } else {
                let alpha = if is_active { 0.68 } else if is_hover { 0.44 } else { 0.16 };
                NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, alpha)
            };
            let cg = color.CGColor();
            pill.setBackgroundColor(Some(&cg));
            let _: () = msg_send![tx_cls, commit];
        }
    }
}

thread_local! {
    static SPLIT_DIVIDER_VIEWS: RefCell<HashMap<String, Vec<Retained<WbSplitDividerView>>>> =
        RefCell::new(HashMap::new());
}

pub fn animate_webview_frame_native(
    webview: &tauri::Webview,
    from_x: f64,
    from_y: f64,
    from_w: f64,
    from_h: f64,
    to_x: f64,
    to_y: f64,
    to_w: f64,
    to_h: f64,
    duration: f64,
) {
    let _ = webview.with_webview(move |pv| unsafe {
        let ns_view = pv.inner() as *const NSView;
        if ns_view.is_null() {
            return;
        }
        let view_ref = &*ns_view;
        let Some(superview) = view_ref.superview() else {
            return;
        };
        let super_h = superview.bounds().size.height;
        let flipped = superview.isFlipped();
        let from_ns_y = if flipped {
            from_y
        } else {
            (super_h - from_y - from_h).max(0.0)
        };
        let to_ns_y = if flipped {
            to_y
        } else {
            (super_h - to_y - to_h).max(0.0)
        };
        let from_rect = NSRect::new(NSPoint::new(from_x, from_ns_y), NSSize::new(from_w, from_h));
        let to_rect = NSRect::new(NSPoint::new(to_x, to_ns_y), NSSize::new(to_w, to_h));
        if let Some(tx_cls) = AnyClass::get(c"CATransaction") {
            let _: () = msg_send![tx_cls, begin];
            let _: () = msg_send![tx_cls, setDisableActions: Bool::YES];
            view_ref.setFrame(from_rect);
            let _: () = msg_send![tx_cls, commit];
        } else {
            view_ref.setFrame(from_rect);
        }
        if let Some(ctx_cls) = AnyClass::get(c"NSAnimationContext") {
            let timing = CAMediaTimingFunction::functionWithControlPoints(0.22, 1.0, 0.36, 1.0);
            let _: () = msg_send![ctx_cls, beginGrouping];
            let ctx: *mut AnyObject = msg_send![ctx_cls, currentContext];
            if !ctx.is_null() {
                let _: () = msg_send![ctx, setDuration: duration];
                let _: () = msg_send![ctx, setTimingFunction: &*timing];
                let _: () = msg_send![ctx, setAllowsImplicitAnimation: Bool::YES];
            }
            let animator: *mut AnyObject = msg_send![view_ref, animator];
            if !animator.is_null() {
                let _: () = msg_send![animator, setFrame: to_rect];
            } else {
                view_ref.setFrame(to_rect);
            }
            let _: () = msg_send![ctx_cls, endGrouping];
        } else {
            view_ref.setFrame(to_rect);
        }
    });
}

pub fn animate_webview_border_alpha_native(
    webview: &tauri::Webview,
    border_alpha: f64,
    duration: f64,
) {
    let _ = webview.with_webview(move |pv| unsafe {
        let ns_view = pv.inner() as *const NSView;
        if ns_view.is_null() {
            return;
        }
        let view_ref = &*ns_view;
        let border_alpha = if is_ns_view_in_webkit_fullscreen(view_ref) {
            0.0
        } else {
            border_alpha
        };
        view_ref.setWantsLayer(true);
        let Some(layer) = view_ref.layer() else {
            return;
        };
        let to_color = if border_alpha > 0.0 {
            card_border_color_for_view(view_ref, border_alpha)
        } else {
            NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, 0.0)
        };
        let to_cg = to_color.CGColor();
        let from_cg: Option<Retained<AnyObject>> = msg_send![&*layer, borderColor];
        if duration > 0.01 {
            if let Some(prev_obj) = from_cg {
                let key = NSString::from_str("borderColor");
                let anim = CABasicAnimation::animationWithKeyPath(Some(&key));
                let timing = CAMediaTimingFunction::functionWithControlPoints(0.22, 1.0, 0.36, 1.0);
                let to_obj: &AnyObject = &*((&*to_cg) as *const _ as *const AnyObject);
                anim.setFromValue(Some(&*prev_obj));
                anim.setToValue(Some(to_obj));
                anim.setDuration(duration);
                anim.setTimingFunction(Some(&timing));
                anim.setRemovedOnCompletion(true);
                let anim_name = NSString::from_str("wbBorderColor");
                layer.removeAnimationForKey(&anim_name);
                layer.addAnimation_forKey(anim.as_ref(), Some(&anim_name));
            }
        }
        if border_alpha > 0.0 {
            layer.setBorderWidth(1.0);
            layer.setBorderColor(Some(&to_cg));
        } else {
            layer.setBorderWidth(0.0);
            layer.setBorderColor(None);
        }
    });
}

pub fn sync_split_dividers_native(
    window: &tauri::Window,
    win_id: &str,
    dividers: Vec<SplitDividerSpec>,
    is_light: bool,
    animate: bool,
) {
    let win_c = window.clone();
    let wid = win_id.to_string();
    let _ = window.run_on_main_thread(move || unsafe {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let Ok(ns_win_ptr) = win_c.ns_window() else {
            return;
        };
        if ns_win_ptr.is_null() {
            return;
        }
        let ns_win = &*(ns_win_ptr as *const NSWindow);
        let Some(content_view) = ns_win.contentView() else {
            return;
        };
        let content_bounds = content_view.bounds();

        SPLIT_DIVIDER_VIEWS.with(|cell| {
            let mut map = cell.borrow_mut();
            let list = map.entry(wid.clone()).or_default();

            if dividers.is_empty() {
                for v in list.drain(..) {
                    v.removeFromSuperview();
                }
                return;
            }

            while list.len() > dividers.len() {
                if let Some(v) = list.pop() {
                    v.removeFromSuperview();
                }
            }
            let prev_len = list.len();
            while list.len() < dividers.len() {
                let idx = list.len();
                let v = WbSplitDividerView::new(mtm, wid.clone(), idx, is_light);
                content_view.addSubview(&v);
                list.push(v);
            }

            for (slot, spec) in dividers.into_iter().enumerate() {
                let SplitDividerSpec {
                    divider_index: div_idx,
                    x,
                    y,
                    w,
                    h,
                    pane_count,
                    can_add_pane,
                    can_equalize,
                } = spec;
                let v = &list[slot];
                let is_new = slot >= prev_len;
                v.ivars().divider_index.set(div_idx);
                v.ivars().pane_count.set(pane_count);
                v.ivars().can_add_pane.set(can_add_pane);
                v.ivars().can_equalize.set(can_equalize);
                v.ivars().is_light.set(is_light);
                let ns_y = (content_bounds.size.height - y - h).max(0.0);
                let frame = NSRect::new(NSPoint::new(x, ns_y), NSSize::new(w, h));
                let cur_frame = v.frame();
                let frame_changed = (cur_frame.origin.x - frame.origin.x).abs() > 1.0
                    || (cur_frame.origin.y - frame.origin.y).abs() > 1.0
                    || (cur_frame.size.height - frame.size.height).abs() > 1.0;

                if animate && !is_new && frame_changed {
                    if let Some(ctx_cls) = AnyClass::get(c"NSAnimationContext") {
                        let timing =
                            CAMediaTimingFunction::functionWithControlPoints(0.22, 1.0, 0.36, 1.0);
                        let _: () = msg_send![ctx_cls, beginGrouping];
                        let ctx: *mut AnyObject = msg_send![ctx_cls, currentContext];
                        if !ctx.is_null() {
                            let _: () = msg_send![ctx, setDuration: 0.24_f64];
                            let _: () = msg_send![ctx, setTimingFunction: &*timing];
                            let _: () = msg_send![ctx, setAllowsImplicitAnimation: Bool::YES];
                        }
                        let animator: *mut AnyObject = msg_send![&**v, animator];
                        if !animator.is_null() {
                            let _: () = msg_send![animator, setFrame: frame];
                        } else {
                            v.setFrame(frame);
                        }
                        let _: () = msg_send![ctx_cls, endGrouping];
                    } else {
                        v.setFrame(frame);
                    }
                } else {
                    v.setFrame(frame);
                }

                if animate && is_new {
                    if let Some(layer) = v.layer() {
                        let key = NSString::from_str("opacity");
                        let anim = CABasicAnimation::animationWithKeyPath(Some(&key));
                        let timing =
                            CAMediaTimingFunction::functionWithControlPoints(0.22, 1.0, 0.36, 1.0);
                        let from_op = NSNumber::numberWithDouble(0.0);
                        let to_op = NSNumber::numberWithDouble(1.0);
                        anim.setFromValue(Some(&*((&*from_op) as *const NSNumber as *const AnyObject)));
                        anim.setToValue(Some(&*((&*to_op) as *const NSNumber as *const AnyObject)));
                        anim.setDuration(0.22);
                        anim.setTimingFunction(Some(&timing));
                        anim.setFillMode(kCAFillModeBackwards);
                        anim.setRemovedOnCompletion(true);
                        let anim_name = NSString::from_str("wbDividerFade");
                        layer.removeAnimationForKey(&anim_name);
                        layer.addAnimation_forKey(anim.as_ref(), Some(&anim_name));
                    }
                }

                v.update_pill_visuals();
                let _: () = msg_send![&*content_view, addSubview: &**v];
                let _: () = msg_send![&*ns_win, invalidateCursorRectsForView: &**v];
            }
        });
    });
}

pub fn cleanup_split_dividers_native(app: &tauri::AppHandle, win_id: &str) {
    let wid = win_id.to_string();
    let _ = app.run_on_main_thread(move || {
        SPLIT_DIVIDER_VIEWS.with(|cell| {
            if let Some(list) = cell.borrow_mut().remove(&wid) {
                for v in list {
                    v.removeFromSuperview();
                }
            }
        });
    });
}

/// Present the native macOS Share Sheet (`NSSharingServicePicker`: AirDrop, Messages,
/// Mail, Notes, Reminders, Copy Link, and third-party share extensions) anchored to
/// `anchor_rect` inside `anchor_webview` (or at the current mouse cursor if omitted).
pub fn show_share_sheet_native(
    anchor_webview: &tauri::Webview,
    url: String,
    title: Option<String>,
    anchor_x: Option<f64>,
    anchor_y: Option<f64>,
) {
    let _ = anchor_webview.with_webview(move |pv| unsafe {
        let ns_view = pv.inner() as *const NSView;
        if ns_view.is_null() {
            return;
        }
        let view_ref = &*ns_view;
        let Some(picker_cls) = AnyClass::get(c"NSSharingServicePicker") else {
            return;
        };
        let Some(arr_cls) = AnyClass::get(c"NSMutableArray") else {
            return;
        };
        let items: *mut AnyObject = msg_send![arr_cls, array];
        if items.is_null() {
            return;
        }
        let trimmed_url = url.trim();
        let mut added_any = false;
        if !trimmed_url.is_empty() {
            let ns_url_str = NSString::from_str(trimmed_url);
            if let Some(ns_url) = objc2_foundation::NSURL::URLWithString(&ns_url_str) {
                let obj_ptr: *const AnyObject =
                    (&*ns_url) as *const objc2_foundation::NSURL as *const AnyObject;
                let _: () = msg_send![items, addObject: obj_ptr];
                added_any = true;
            } else {
                let obj_ptr: *const AnyObject =
                    (&*ns_url_str) as *const NSString as *const AnyObject;
                let _: () = msg_send![items, addObject: obj_ptr];
                added_any = true;
            }
        }
        if !added_any {
            if let Some(t) = title.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                let ns_t = NSString::from_str(t);
                let obj_ptr: *const AnyObject = (&*ns_t) as *const NSString as *const AnyObject;
                let _: () = msg_send![items, addObject: obj_ptr];
                added_any = true;
            }
        }
        if !added_any {
            return;
        }

        let picker: *mut AnyObject = msg_send![picker_cls, alloc];
        let picker: *mut AnyObject = msg_send![picker, initWithItems: items];
        if picker.is_null() {
            return;
        }

        let bounds = view_ref.bounds();
        let rect = match (anchor_x, anchor_y) {
            (Some(ax), Some(ay)) => {
                let y = if view_ref.isFlipped() {
                    ay
                } else {
                    (bounds.size.height - ay).max(0.0)
                };
                NSRect::new(NSPoint::new(ax.max(4.0), y), NSSize::new(1.0, 1.0))
            }
            _ => {
                if let Some(window) = view_ref.window() {
                    let win_pt = window.mouseLocationOutsideOfEventStream();
                    let local = view_ref.convertPoint_fromView(win_pt, None);
                    NSRect::new(local, NSSize::new(1.0, 1.0))
                } else {
                    NSRect::new(
                        NSPoint::new((bounds.size.width - 40.0).max(12.0), 8.0),
                        NSSize::new(1.0, 1.0),
                    )
                }
            }
        };
        // NSRectEdgeMinY = 1 (opens directly beneath the toolbar Share button on macOS)
        let preferred_edge: usize = if view_ref.isFlipped() { 3 } else { 1 };
        let _: () = msg_send![
            picker,
            showRelativeToRect: rect,
            ofView: view_ref,
            preferredEdge: preferred_edge
        ];
        // Note: AppKit retains the picker while the menu is open; autorelease avoids premature free.
        let _: *mut AnyObject = msg_send![picker, autorelease];
    });
}
