use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::msg_send;
use objc2_foundation::{NSDictionary, NSError, NSPoint, NSRect, NSSize};
use objc2_web_kit::WKWebView;
use std::sync::{Arc, Mutex};

/// Captures a PNG screenshot of a `WKWebView` using `takeSnapshotWithConfiguration:completionHandler:`.
///
/// When `rect` is `Some((x, y, width, height))`, configures `WKSnapshotConfiguration.rect` to capture
/// that region (in webview points, e.g. a selection rect or the full document bounds).
/// When `rect` is `None`, captures the currently visible viewport.
pub fn capture_webview_screenshot_native(
    webview: &tauri::Webview,
    rect: Option<(f64, f64, f64, f64)>,
) -> tokio::sync::oneshot::Receiver<Result<Vec<u8>, String>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();

    let scheduled = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        if wk.is_null() {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(Err("WebView is not available.".to_string()));
            }
            return;
        }
        let Some(cfg_cls) = AnyClass::get(c"WKSnapshotConfiguration") else {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(Err("WKSnapshotConfiguration is unavailable.".to_string()));
            }
            return;
        };

        let cfg_alloc: *mut AnyObject = msg_send![cfg_cls, alloc];
        let cfg_ptr: *mut AnyObject = msg_send![cfg_alloc, init];
        let Some(cfg) = Retained::from_raw(cfg_ptr) else {
            if let Some(sender) = tx_cell.lock().unwrap().take() {
                let _ = sender.send(Err("Failed to initialize WKSnapshotConfiguration.".to_string()));
            }
            return;
        };

        let _: () = msg_send![&*cfg, setAfterScreenUpdates: Bool::YES];
        if let Some((x, y, w, h)) = rect {
            let safe_x = if x.is_finite() { x.max(0.0) } else { 0.0 };
            let safe_y = if y.is_finite() { y.max(0.0) } else { 0.0 };
            let safe_w = if w.is_finite() { w.clamp(1.0, 8192.0) } else { 1280.0 };
            let safe_h = if h.is_finite() { h.clamp(1.0, 16384.0) } else { 900.0 };
            let ns_rect = NSRect::new(NSPoint::new(safe_x, safe_y), NSSize::new(safe_w, safe_h));
            let _: () = msg_send![&*cfg, setRect: ns_rect];
        }

        let tx_block = tx_cell.clone();
        let block = RcBlock::new(move |image: *mut AnyObject, error: *mut NSError| {
            let result = if !error.is_null() {
                let desc = (&*error).localizedDescription().to_string();
                Err(if desc.is_empty() {
                    "Snapshot capture failed.".to_string()
                } else {
                    desc
                })
            } else if image.is_null() {
                Err("Snapshot returned an empty image.".to_string())
            } else {
                nsimage_to_png_bytes(image)
            };
            if let Some(sender) = tx_block.lock().unwrap().take() {
                let _ = sender.send(result);
            }
        });

        let wk_ref = &*wk;
        let _: () = msg_send![
            wk_ref,
            takeSnapshotWithConfiguration: &*cfg,
            completionHandler: &*block
        ];
    });

    if scheduled.is_err() {
        if let Some(sender) = tx_fallback.lock().unwrap().take() {
            let _ = sender.send(Err("Unable to schedule screenshot capture.".to_string()));
        }
    }

    rx
}

unsafe fn nsimage_to_png_bytes(image: *mut AnyObject) -> Result<Vec<u8>, String> {
    let tiff_data: *mut AnyObject = msg_send![image, TIFFRepresentation];
    if tiff_data.is_null() {
        return Err("Failed to read TIFF representation from snapshot.".to_string());
    }
    let Some(rep_cls) = AnyClass::get(c"NSBitmapImageRep") else {
        return Err("NSBitmapImageRep class is unavailable.".to_string());
    };
    let bitmap_rep: *mut AnyObject = msg_send![rep_cls, imageRepWithData: tiff_data];
    if bitmap_rep.is_null() {
        return Err("Failed to create bitmap representation from snapshot.".to_string());
    }
    let props: Retained<NSDictionary<AnyObject, AnyObject>> = NSDictionary::new();
    // NSBitmapImageFileTypePNG = 4
    let png_data: *mut AnyObject = msg_send![
        bitmap_rep,
        representationUsingType: 4usize,
        properties: &*props
    ];
    if png_data.is_null() {
        return Err("Failed to encode snapshot as PNG.".to_string());
    }
    let bytes_ptr: *const u8 = msg_send![png_data, bytes];
    let len: usize = msg_send![png_data, length];
    if bytes_ptr.is_null() || len == 0 {
        return Err("Encoded PNG data was empty.".to_string());
    }
    Ok(std::slice::from_raw_parts(bytes_ptr, len).to_vec())
}
