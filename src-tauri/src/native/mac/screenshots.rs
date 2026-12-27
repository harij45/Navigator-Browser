use block2::RcBlock;
use base64::Engine as _;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::msg_send;
use objc2_app_kit::NSView;
use objc2_foundation::{NSDictionary, NSError, NSPoint, NSRect, NSSize, NSString};
use objc2_web_kit::WKWebView;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

/// Captures a PNG screenshot of a `WKWebView` using `takeSnapshotWithConfiguration:completionHandler:`.
///
/// When `rect` is `Some((x, y, width, height))`, configures `WKSnapshotConfiguration.rect` to capture
/// that region (in webview points, e.g. a selection rect within the visible viewport).
/// When `rect` is `None`, captures the currently visible viewport.
pub fn capture_webview_screenshot_native(
    webview: &tauri::Webview,
    rect: Option<(f64, f64, f64, f64)>,
) -> tokio::sync::oneshot::Receiver<Result<Vec<u8>, String>> {
    capture_webview_snapshot_impl(webview, SnapshotRegion::Explicit(rect))
}

/// Captures a vertical slice of the currently visible `WKWebView` viewport using normalized
/// `[0.0..=1.0]` vertical coordinates relative to the view bounds. Using bounds-relative ratios
/// stays pixel-accurate regardless of `pageZoom` and guarantees the rect lies inside the live
/// compositor viewport (so WebKit never returns blank offscreen regions).
pub fn capture_webview_viewport_slice_native(
    webview: &tauri::Webview,
    top_ratio: f64,
    height_ratio: f64,
) -> tokio::sync::oneshot::Receiver<Result<Vec<u8>, String>> {
    capture_webview_snapshot_impl(webview, SnapshotRegion::ViewportSlice { top_ratio, height_ratio })
}

enum SnapshotRegion {
    Explicit(Option<(f64, f64, f64, f64)>),
    ViewportSlice { top_ratio: f64, height_ratio: f64 },
}

fn capture_webview_snapshot_impl(
    webview: &tauri::Webview,
    region: SnapshotRegion,
) -> tokio::sync::oneshot::Receiver<Result<Vec<u8>, String>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();

    let scheduled = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        let ns_view = pv.inner() as *const NSView;
        if wk.is_null() || ns_view.is_null() {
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
        match region {
            SnapshotRegion::Explicit(Some((x, y, w, h))) => {
                let safe_x = if x.is_finite() { x.max(0.0) } else { 0.0 };
                let safe_y = if y.is_finite() { y.max(0.0) } else { 0.0 };
                let safe_w = if w.is_finite() { w.clamp(1.0, 8192.0) } else { 1280.0 };
                let safe_h = if h.is_finite() { h.clamp(1.0, 16384.0) } else { 900.0 };
                let ns_rect = NSRect::new(NSPoint::new(safe_x, safe_y), NSSize::new(safe_w, safe_h));
                let _: () = msg_send![&*cfg, setRect: ns_rect];
            }
            SnapshotRegion::Explicit(None) => {}
            SnapshotRegion::ViewportSlice { top_ratio, height_ratio } => {
                let bounds = (&*ns_view).bounds();
                let bw = bounds.size.width.max(1.0);
                let bh = bounds.size.height.max(1.0);
                let r_top = if top_ratio.is_finite() { top_ratio.clamp(0.0, 1.0) } else { 0.0 };
                let r_h = if height_ratio.is_finite() { height_ratio.clamp(0.0, 1.0) } else { 1.0 };
                let sy = (r_top * bh).clamp(0.0, (bh - 1.0).max(0.0));
                let sh = (r_h * bh).clamp(1.0, (bh - sy).max(1.0));
                let ns_rect = NSRect::new(NSPoint::new(0.0, sy), NSSize::new(bw, sh));
                let _: () = msg_send![&*cfg, setRect: ns_rect];
            }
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

/// Stitches vertically ordered PNG viewport tiles into a single full-page PNG image.
pub fn stitch_vertical_png_tiles_native(tiles: Vec<Vec<u8>>) -> Result<Vec<u8>, String> {
    if tiles.is_empty() {
        return Err("No screenshot tiles to stitch.".to_string());
    }
    if tiles.len() == 1 {
        return Ok(tiles.into_iter().next().unwrap());
    }

    unsafe {
        let Some(data_cls) = AnyClass::get(c"NSData") else {
            return Err("NSData class is unavailable.".to_string());
        };
        let Some(rep_cls) = AnyClass::get(c"NSBitmapImageRep") else {
            return Err("NSBitmapImageRep class is unavailable.".to_string());
        };
        let Some(ctx_cls) = AnyClass::get(c"NSGraphicsContext") else {
            return Err("NSGraphicsContext class is unavailable.".to_string());
        };

        let mut reps: Vec<(Retained<AnyObject>, isize, isize)> = Vec::with_capacity(tiles.len());
        let mut max_w: isize = 0;
        let mut total_h: isize = 0;

        for png in &tiles {
            if png.is_empty() {
                continue;
            }
            let ns_data: Option<Retained<AnyObject>> = msg_send![
                data_cls,
                dataWithBytes: png.as_ptr() as *const std::ffi::c_void,
                length: png.len()
            ];
            let Some(ns_data) = ns_data else {
                continue;
            };
            let rep: Option<Retained<AnyObject>> =
                msg_send![rep_cls, imageRepWithData: &*ns_data];
            let Some(rep) = rep else {
                continue;
            };
            let pw: isize = msg_send![&*rep, pixelsWide];
            let ph: isize = msg_send![&*rep, pixelsHigh];
            if pw <= 0 || ph <= 0 {
                continue;
            }
            if pw > max_w {
                max_w = pw;
            }
            total_h = total_h.saturating_add(ph);
            reps.push((rep, pw, ph));
        }

        if reps.is_empty() || max_w <= 0 || total_h <= 0 {
            return Err("Failed to decode screenshot tiles.".to_string());
        }
        // Cap stitched height to protect against runaway memory on huge Retina pages.
        let clamped_h = total_h.min(32_768);

        let color_space = NSString::from_str("NSDeviceRGBColorSpace");
        let alloc_rep: *mut AnyObject = msg_send![rep_cls, alloc];
        let out_ptr: *mut AnyObject = msg_send![
            alloc_rep,
            initWithBitmapDataPlanes: std::ptr::null_mut::<*mut u8>(),
            pixelsWide: max_w,
            pixelsHigh: clamped_h,
            bitsPerSample: 8isize,
            samplesPerPixel: 4isize,
            hasAlpha: Bool::YES,
            isPlanar: Bool::NO,
            colorSpaceName: &*color_space,
            bytesPerRow: 0isize,
            bitsPerPixel: 0isize
        ];
        let Some(out_rep) = Retained::from_raw(out_ptr) else {
            return Err("Failed to allocate stitched bitmap canvas.".to_string());
        };
        let _: () = msg_send![
            &*out_rep,
            setSize: NSSize::new(max_w as f64, clamped_h as f64)
        ];

        let gfx_ctx: Option<Retained<AnyObject>> =
            msg_send![ctx_cls, graphicsContextWithBitmapImageRep: &*out_rep];
        let Some(gfx_ctx) = gfx_ctx else {
            return Err("Failed to create graphics context for screenshot stitching.".to_string());
        };

        let _: () = msg_send![ctx_cls, saveGraphicsState];
        let _: () = msg_send![ctx_cls, setCurrentContext: &*gfx_ctx];

        let mut y_from_top: isize = 0;
        for (rep, pw, ph) in &reps {
            if y_from_top >= clamped_h {
                break;
            }
            let remaining = clamped_h - y_from_top;
            let draw_h = (*ph).min(remaining);
            // AppKit bitmap graphics context origin is bottom-left.
            let dest_y = (clamped_h - y_from_top - draw_h) as f64;
            let dest_rect = NSRect::new(
                NSPoint::new(0.0, dest_y),
                NSSize::new(*pw as f64, draw_h as f64),
            );
            let _: Bool = msg_send![&**rep, drawInRect: dest_rect];
            y_from_top += draw_h;
        }

        let _: () = msg_send![&*gfx_ctx, flushGraphics];
        let _: () = msg_send![ctx_cls, restoreGraphicsState];

        bitmap_rep_to_png_bytes(&out_rep)
    }
}

unsafe fn bitmap_rep_to_png_bytes(bitmap_rep: &AnyObject) -> Result<Vec<u8>, String> {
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

unsafe fn nsimage_to_png_bytes(image: *mut AnyObject) -> Result<Vec<u8>, String> {
    let tiff_data: *mut AnyObject = msg_send![image, TIFFRepresentation];
    if tiff_data.is_null() {
        return Err("Failed to read TIFF representation from snapshot.".to_string());
    }
    let Some(rep_cls) = AnyClass::get(c"NSBitmapImageRep") else {
        return Err("NSBitmapImageRep class is unavailable.".to_string());
    };
    let bitmap_rep: Option<Retained<AnyObject>> =
        msg_send![rep_cls, imageRepWithData: tiff_data];
    let Some(bitmap_rep) = bitmap_rep else {
        return Err("Failed to create bitmap representation from snapshot.".to_string());
    };
    bitmap_rep_to_png_bytes(&bitmap_rep)
}

/// Decodes a PNG byte slice into tightly packed 32-bit RGBA pixels `(rgba, width, height)`
/// using AppKit's `NSBitmapImageRep` so Tauri's `AboutMetadata.icon` displays the native app icon.
pub fn decode_png_rgba_native(png_bytes: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    if png_bytes.is_empty() {
        return None;
    }
    unsafe {
        let data_cls = AnyClass::get(c"NSData")?;
        let rep_cls = AnyClass::get(c"NSBitmapImageRep")?;
        let ctx_cls = AnyClass::get(c"NSGraphicsContext")?;
        let ns_data: Option<Retained<AnyObject>> = msg_send![
            data_cls,
            dataWithBytes: png_bytes.as_ptr() as *const std::ffi::c_void,
            length: png_bytes.len()
        ];
        let ns_data = ns_data?;
        let src_rep: Option<Retained<AnyObject>> = msg_send![rep_cls, imageRepWithData: &*ns_data];
        let src_rep = src_rep?;
        let pw: isize = msg_send![&*src_rep, pixelsWide];
        let ph: isize = msg_send![&*src_rep, pixelsHigh];
        if pw <= 0 || ph <= 0 || pw > 2048 || ph > 2048 {
            return None;
        }
        let color_space = NSString::from_str("NSDeviceRGBColorSpace");
        let alloc_rep: *mut AnyObject = msg_send![rep_cls, alloc];
        let out_ptr: *mut AnyObject = msg_send![
            alloc_rep,
            initWithBitmapDataPlanes: std::ptr::null_mut::<*mut u8>(),
            pixelsWide: pw,
            pixelsHigh: ph,
            bitsPerSample: 8isize,
            samplesPerPixel: 4isize,
            hasAlpha: Bool::YES,
            isPlanar: Bool::NO,
            colorSpaceName: &*color_space,
            bytesPerRow: pw * 4,
            bitsPerPixel: 32isize
        ];
        let out_rep = Retained::from_raw(out_ptr)?;
        let _: () = msg_send![&*out_rep, setSize: NSSize::new(pw as f64, ph as f64)];
        let gfx_ctx: Option<Retained<AnyObject>> =
            msg_send![ctx_cls, graphicsContextWithBitmapImageRep: &*out_rep];
        let gfx_ctx = gfx_ctx?;
        let _: () = msg_send![ctx_cls, saveGraphicsState];
        let _: () = msg_send![ctx_cls, setCurrentContext: &*gfx_ctx];
        let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(pw as f64, ph as f64));
        let _: Bool = msg_send![&*src_rep, drawInRect: rect];
        let _: () = msg_send![&*gfx_ctx, flushGraphics];
        let _: () = msg_send![ctx_cls, restoreGraphicsState];

        let buf: *const u8 = msg_send![&*out_rep, bitmapData];
        if buf.is_null() {
            return None;
        }
        let rgba = std::slice::from_raw_parts(buf, (pw * ph * 4) as usize).to_vec();
        Some((rgba, pw as u32, ph as u32))
    }
}

fn is_previewable_raster_or_pdf(ext: &str) -> bool {
    matches!(
        ext,
        "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "heic"
            | "heif"
            | "bmp"
            | "tif"
            | "tiff"
            | "ico"
            | "pdf"
    )
}

fn thumbnail_cache() -> &'static Mutex<HashMap<(PathBuf, u64, u32), (String, bool)>> {
    static CACHE: OnceLock<Mutex<HashMap<(PathBuf, u64, u32), (String, bool)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

unsafe fn draw_nsimage_to_png_data_url(
    img: &AnyObject,
    max_px: u32,
    crop_square: bool,
) -> Option<String> {
    let rep_cls = AnyClass::get(c"NSBitmapImageRep")?;
    let ctx_cls = AnyClass::get(c"NSGraphicsContext")?;
    let src_size: NSSize = msg_send![img, size];
    if !src_size.width.is_finite()
        || !src_size.height.is_finite()
        || src_size.width <= 0.0
        || src_size.height <= 0.0
    {
        return None;
    }

    let max_f = (max_px.clamp(16, 512)) as f64;
    let (out_w, out_h, draw_rect) = if crop_square {
        let side = max_f.round().max(16.0);
        let scale = (side / src_size.width).max(side / src_size.height);
        let dw = src_size.width * scale;
        let dh = src_size.height * scale;
        let dx = (side - dw) * 0.5;
        let dy = (side - dh) * 0.5;
        (
            side as isize,
            side as isize,
            NSRect::new(NSPoint::new(dx, dy), NSSize::new(dw, dh)),
        )
    } else {
        let scale = (max_f / src_size.width)
            .min(max_f / src_size.height)
            .min(1.0);
        let w = (src_size.width * scale).round().max(16.0);
        let h = (src_size.height * scale).round().max(16.0);
        (
            w as isize,
            h as isize,
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, h)),
        )
    };

    let color_space = NSString::from_str("NSDeviceRGBColorSpace");
    let alloc_rep: *mut AnyObject = msg_send![rep_cls, alloc];
    let out_ptr: *mut AnyObject = msg_send![
        alloc_rep,
        initWithBitmapDataPlanes: std::ptr::null_mut::<*mut u8>(),
        pixelsWide: out_w,
        pixelsHigh: out_h,
        bitsPerSample: 8isize,
        samplesPerPixel: 4isize,
        hasAlpha: Bool::YES,
        isPlanar: Bool::NO,
        colorSpaceName: &*color_space,
        bytesPerRow: 0isize,
        bitsPerPixel: 0isize
    ];
    let out_rep = Retained::from_raw(out_ptr)?;
    let _: () = msg_send![&*out_rep, setSize: NSSize::new(out_w as f64, out_h as f64)];

    let gfx_ctx: Option<Retained<AnyObject>> =
        msg_send![ctx_cls, graphicsContextWithBitmapImageRep: &*out_rep];
    let gfx_ctx = gfx_ctx?;

    let _: () = msg_send![ctx_cls, saveGraphicsState];
    let _: () = msg_send![ctx_cls, setCurrentContext: &*gfx_ctx];
    // NSImageInterpolationHigh == 3
    let _: () = msg_send![&*gfx_ctx, setImageInterpolation: 3usize];
    let zero_rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0));
    // NSCompositingOperationSourceOver == 2
    let _: () = msg_send![
        img,
        drawInRect: draw_rect,
        fromRect: zero_rect,
        operation: 2usize,
        fraction: 1.0f64
    ];
    let _: () = msg_send![&*gfx_ctx, flushGraphics];
    let _: () = msg_send![ctx_cls, restoreGraphicsState];

    let empty_props = NSDictionary::<NSString, AnyObject>::new();
    // NSBitmapImageFileTypePNG == 4
    let png_data: Option<Retained<AnyObject>> = msg_send![
        &*out_rep,
        representationUsingType: 4usize,
        properties: &*empty_props
    ];
    let png_data = png_data?;
    let len: usize = msg_send![&*png_data, length];
    if len == 0 {
        return None;
    }
    let ptr: *const u8 = msg_send![&*png_data, bytes];
    if ptr.is_null() {
        return None;
    }
    let bytes = std::slice::from_raw_parts(ptr, len);
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    Some(format!("data:image/png;base64,{b64}"))
}

/// Renders a downscaled PNG thumbnail data URL for a local downloaded file.
/// Returns `(data_url, is_preview)`:
/// - `is_preview == true` for real image/PDF thumbnails
/// - `is_preview == false` for native macOS Finder file icons via `NSWorkspace`
pub fn render_file_thumbnail_data_url_native(
    path: &Path,
    max_px: u32,
) -> Option<(String, bool)> {
    if !path.is_file() {
        return None;
    }
    let clamped_px = max_px.clamp(32, 480);
    let mtime = std::fs::metadata(path)
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let cache_key = (path.to_path_buf(), mtime, clamped_px);
    if let Some(hit) = thumbnail_cache().lock().unwrap().get(&cache_key).cloned() {
        return Some(hit);
    }

    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let result = if ext == "svg" {
        let meta = std::fs::metadata(path).ok()?;
        if meta.len() <= 512 * 1024 {
            let bytes = std::fs::read(path).ok()?;
            let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
            Some((format!("data:image/svg+xml;base64,{b64}"), true))
        } else {
            None
        }
    } else if is_previewable_raster_or_pdf(&ext) {
        unsafe {
            let img_cls = AnyClass::get(c"NSImage")?;
            let path_ns = NSString::from_str(&path.to_string_lossy());
            let alloc: *mut AnyObject = msg_send![img_cls, alloc];
            let img_ptr: *mut AnyObject = msg_send![alloc, initWithContentsOfFile: &*path_ns];
            let img = Retained::from_raw(img_ptr)?;
            let crop_square = clamped_px <= 96 && ext != "pdf";
            draw_nsimage_to_png_data_url(&img, clamped_px, crop_square).map(|url| (url, true))
        }
    } else {
        unsafe {
            let ws_cls = AnyClass::get(c"NSWorkspace")?;
            let ws: Option<Retained<AnyObject>> = msg_send![ws_cls, sharedWorkspace];
            let ws = ws?;
            let path_ns = NSString::from_str(&path.to_string_lossy());
            let icon: Option<Retained<AnyObject>> = msg_send![&*ws, iconForFile: &*path_ns];
            let icon = icon?;
            let icon_px = clamped_px.min(128);
            draw_nsimage_to_png_data_url(&icon, icon_px, false).map(|url| (url, false))
        }
    };

    if let Some(ref val) = result {
        let mut cache = thumbnail_cache().lock().unwrap();
        if cache.len() >= 128 {
            cache.clear();
        }
        cache.insert(cache_key, val.clone());
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    unsafe fn make_solid_png(w: isize, h: isize, r: u8, g: u8, b: u8) -> Vec<u8> {
        let rep_cls = AnyClass::get(c"NSBitmapImageRep").expect("NSBitmapImageRep");
        let color_space = NSString::from_str("NSDeviceRGBColorSpace");
        let alloc_rep: *mut AnyObject = msg_send![rep_cls, alloc];
        let ptr: *mut AnyObject = msg_send![
            alloc_rep,
            initWithBitmapDataPlanes: std::ptr::null_mut::<*mut u8>(),
            pixelsWide: w,
            pixelsHigh: h,
            bitsPerSample: 8isize,
            samplesPerPixel: 4isize,
            hasAlpha: Bool::YES,
            isPlanar: Bool::NO,
            colorSpaceName: &*color_space,
            bytesPerRow: w * 4,
            bitsPerPixel: 32isize
        ];
        let rep = Retained::from_raw(ptr).expect("rep");
        let buf: *mut u8 = msg_send![&*rep, bitmapData];
        let slice = std::slice::from_raw_parts_mut(buf, (w * h * 4) as usize);
        for px in slice.chunks_exact_mut(4) {
            px[0] = r;
            px[1] = g;
            px[2] = b;
            px[3] = 255;
        }
        bitmap_rep_to_png_bytes(&rep).expect("png")
    }

    #[test]
    fn stitches_two_vertical_png_tiles_top_to_bottom() {
        let top_red = unsafe { make_solid_png(32, 20, 220, 30, 40) };
        let bottom_blue = unsafe { make_solid_png(32, 16, 30, 90, 230) };
        let stitched = stitch_vertical_png_tiles_native(vec![top_red, bottom_blue])
            .expect("stitched png");

        unsafe {
            let data_cls = AnyClass::get(c"NSData").expect("NSData");
            let rep_cls = AnyClass::get(c"NSBitmapImageRep").expect("NSBitmapImageRep");
            let ns_data: Retained<AnyObject> = msg_send![
                data_cls,
                dataWithBytes: stitched.as_ptr() as *const std::ffi::c_void,
                length: stitched.len()
            ];
            let rep: Retained<AnyObject> = msg_send![rep_cls, imageRepWithData: &*ns_data];
            let pw: isize = msg_send![&*rep, pixelsWide];
            let ph: isize = msg_send![&*rep, pixelsHigh];
            assert_eq!((pw, ph), (32, 36));

            // NSBitmapImageRep pixel coordinates (colorAtX:y:) are top-down (y=0 is top row).
            let top_color: Retained<AnyObject> = msg_send![&*rep, colorAtX: 10isize, y: 5isize];
            let bot_color: Retained<AnyObject> = msg_send![&*rep, colorAtX: 10isize, y: 30isize];
            let top_r: f64 = msg_send![&*top_color, redComponent];
            let top_b: f64 = msg_send![&*top_color, blueComponent];
            let bot_r: f64 = msg_send![&*bot_color, redComponent];
            let bot_b: f64 = msg_send![&*bot_color, blueComponent];
            assert!(top_r > 0.7 && top_b < 0.3, "expected red top tile, got r={top_r} b={top_b}");
            assert!(bot_b > 0.7 && bot_r < 0.3, "expected blue bottom tile, got r={bot_r} b={bot_b}");
        }
    }

    #[test]
    fn decodes_bundled_app_icon_png_to_rgba() {
        let icon_bytes = include_bytes!("../../../icons/128x128@2x.png");
        let (rgba, w, h) = decode_png_rgba_native(icon_bytes).expect("decoded app icon");
        assert_eq!((w, h), (256, 256));
        assert_eq!(rgba.len(), (w * h * 4) as usize);
    }

    #[test]
    fn renders_image_and_finder_icon_thumbnails() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "navigator_thumb_test_{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&tmp_dir);

        // 1. Wide PNG image: row icon (64px) should square-crop to 64x64, preview (360px) keeps aspect ratio.
        let png_path = tmp_dir.join("wide.png");
        let png_bytes = unsafe { make_solid_png(160, 80, 40, 140, 220) };
        std::fs::write(&png_path, &png_bytes).expect("write png");

        let (row_url, row_is_preview) =
            render_file_thumbnail_data_url_native(&png_path, 64).expect("row thumb");
        assert!(row_is_preview);
        assert!(row_url.starts_with("data:image/png;base64,"));
        let row_raw = base64::engine::general_purpose::STANDARD
            .decode(row_url.trim_start_matches("data:image/png;base64,"))
            .expect("decode row b64");
        let (_, rw, rh) = decode_png_rgba_native(&row_raw).expect("decode row png");
        assert_eq!((rw, rh), (64, 64));

        let (prev_url, prev_is_preview) =
            render_file_thumbnail_data_url_native(&png_path, 360).expect("preview thumb");
        assert!(prev_is_preview);
        let prev_raw = base64::engine::general_purpose::STANDARD
            .decode(prev_url.trim_start_matches("data:image/png;base64,"))
            .expect("decode prev b64");
        let (_, pw, ph) = decode_png_rgba_native(&prev_raw).expect("decode prev png");
        assert_eq!((pw, ph), (160, 80));

        // 2. Non-image file falls back to native macOS Finder icon (is_preview = false).
        let txt_path = tmp_dir.join("notes.txt");
        std::fs::write(&txt_path, b"hello").expect("write txt");
        let (icon_url, icon_is_preview) =
            render_file_thumbnail_data_url_native(&txt_path, 64).expect("finder icon");
        assert!(!icon_is_preview);
        assert!(icon_url.starts_with("data:image/png;base64,"));

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
