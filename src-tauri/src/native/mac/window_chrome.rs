use super::super::FullscreenEventKind;
use super::HIDE_OBSERVERS;
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2::{msg_send, MainThreadMarker};
use objc2_app_kit::{
    NSCalibratedRGBColorSpace, NSColor, NSOpenPanel, NSSavePanel, NSView, NSWindow, NSWindowButton,
    NSWindowDidBecomeKeyNotification, NSWindowDidEndLiveResizeNotification,
    NSWindowDidEnterFullScreenNotification, NSWindowDidExitFullScreenNotification,
    NSWindowDidResignKeyNotification, NSWindowDidResizeNotification, NSWindowStyleMask,
    NSWindowWillEnterFullScreenNotification, NSWindowWillExitFullScreenNotification,
};
use objc2_foundation::{
    NSArray, NSNotification, NSNotificationCenter, NSNumber, NSOperationQueue, NSPoint, NSString,
    NSURL,
};
use objc2_quartz_core::{
    kCACornerCurveContinuous, kCAFillModeBackwards, CABasicAnimation, CAMediaTiming,
    CAMediaTimingFunction,
};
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

pub(super) unsafe fn style_ns_view_card_on_main(
    view_ref: &NSView,
    corner_radius: f64,
    border_alpha: f64,
) {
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

pub fn bring_webview_to_front(webview: &tauri::Webview) {
    let _ = webview.with_webview(move |pv| unsafe {
        let ns_view = pv.inner() as *const NSView;
        if ns_view.is_null() {
            return;
        }
        let view_ref = &*ns_view;
        if let Some(superview) = view_ref.superview() {
            let subviews = superview.subviews();
            let already_front = subviews
                .lastObject()
                .map(|last| std::ptr::eq(&*last as *const NSView, ns_view))
                .unwrap_or(false);
            if !already_front {
                let _: () = msg_send![&superview, addSubview: view_ref];
            }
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
            let subviews = superview.subviews();
            let already_back = subviews
                .firstObject()
                .map(|first| std::ptr::eq(&*first as *const NSView, ns_view))
                .unwrap_or(false);
            if !already_back {
                // NSWindowOrderingMode::Below (-1) with nil relativeTo places the view at index 0.
                let _: () = msg_send![
                    &superview,
                    addSubview: view_ref,
                    positioned: -1isize,
                    relativeTo: std::ptr::null::<NSView>()
                ];
            }
        }
    });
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
