use super::super::{PdfViewEvent, PdfZoomMode};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSColor, NSEvent, NSView, NSWindow};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSPoint, NSRect, NSSize, NSString, NSURL};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, OnceLock};

#[link(name = "PDFKit", kind = "framework")]
extern "C" {}

pub const PDF_MIN_ZOOM: f64 = 0.50;
pub const PDF_MAX_ZOOM: f64 = 3.00;
const PDF_ZOOM_STEPS: &[f64] = &[0.50, 0.67, 0.75, 0.90, 1.00, 1.25, 1.50, 1.75, 2.00, 2.50, 3.00];

/// Pure, deterministic page-number selector used by `WbPdfHostView` and covered by unit tests.
///
/// Rules:
/// 1. If `total_pages <= 1`, always return `1`.
/// 2. If `at_bottom` is true (scrollable document scrolled to the very bottom), return
///    `total_pages` even when the last page is short.
/// 3. Otherwise, choose the 1-based page covering the **largest visible intersection area**
///    inside `viewport = (vx, vy, vw, vh)`. Ties break by larger visible vertical overlap, then
///    lower page number.
pub fn compute_current_pdf_page(
    page_rects: &[(usize, f64, f64, f64, f64)], // (page_1based, x, y, w, h)
    viewport: (f64, f64, f64, f64),             // (vx, vy, vw, vh)
    at_bottom: bool,
    total_pages: usize,
) -> usize {
    let total = total_pages.max(1);
    if total == 1 {
        return 1;
    }
    if at_bottom {
        return total;
    }

    let (vx, vy, vw, vh) = viewport;
    let vx1 = vx.min(vx + vw);
    let vx2 = vx.max(vx + vw);
    let vy1 = vy.min(vy + vh);
    let vy2 = vy.max(vy + vh);

    let mut best_page: Option<usize> = None;
    let mut best_area: f64 = -1.0;
    let mut best_overlap_h: f64 = -1.0;

    for &(page_num, px, py, pw, ph) in page_rects {
        if page_num == 0 || page_num > total {
            continue;
        }
        let px1 = px.min(px + pw);
        let px2 = px.max(px + pw);
        let py1 = py.min(py + ph);
        let py2 = py.max(py + ph);

        let ix = (px2.min(vx2) - px1.max(vx1)).max(0.0);
        let iy = (py2.min(vy2) - py1.max(vy1)).max(0.0);
        let area = ix * iy;

        if area > 0.0 {
            let better = area > best_area + 0.5
                || ((area - best_area).abs() <= 0.5
                    && (iy > best_overlap_h + 0.5
                        || ((iy - best_overlap_h).abs() <= 0.5
                            && best_page.map(|b| page_num < b).unwrap_or(true))));
            if better {
                best_area = area;
                best_overlap_h = iy;
                best_page = Some(page_num);
            }
        }
    }

    best_page.unwrap_or(1).clamp(1, total)
}

/// Pure fit-scale helper taking page rotation into account.
pub fn compute_fit_scale(
    mode: PdfZoomMode,
    page_w: f64,
    page_h: f64,
    rotation_deg: i32,
    viewport_w: f64,
    viewport_h: f64,
    custom_scale: f64,
) -> f64 {
    let (eff_w, eff_h) = if rotation_deg.rem_euclid(180) != 0 {
        (page_h, page_w)
    } else {
        (page_w, page_h)
    };
    let usable_w = (viewport_w - 28.0).max(120.0);
    let usable_h = (viewport_h - 28.0).max(120.0);
    let raw = match mode {
        PdfZoomMode::Actual => 1.0,
        PdfZoomMode::FitWidth => usable_w / eff_w.max(1.0),
        PdfZoomMode::FitPage => (usable_w / eff_w.max(1.0)).min(usable_h / eff_h.max(1.0)),
        PdfZoomMode::Custom => custom_scale,
    };
    raw.clamp(PDF_MIN_ZOOM, PDF_MAX_ZOOM)
}

pub fn step_pdf_zoom(current: f64, delta: i32) -> f64 {
    let clamped = current.clamp(PDF_MIN_ZOOM, PDF_MAX_ZOOM);
    if delta > 0 {
        for &s in PDF_ZOOM_STEPS {
            if s > clamped + 0.015 {
                return s;
            }
        }
        PDF_MAX_ZOOM
    } else if delta < 0 {
        for &s in PDF_ZOOM_STEPS.iter().rev() {
            if s < clamped - 0.015 {
                return s;
            }
        }
        PDF_MIN_ZOOM
    } else {
        clamped
    }
}

pub fn zoom_mode_to_str(mode: PdfZoomMode) -> &'static str {
    match mode {
        PdfZoomMode::FitWidth => "fit-width",
        PdfZoomMode::FitPage => "fit-page",
        PdfZoomMode::Actual => "actual",
        PdfZoomMode::Custom => "custom",
    }
}

pub fn zoom_mode_from_str(s: &str) -> PdfZoomMode {
    match s.trim().to_ascii_lowercase().as_str() {
        "fit-width" | "fit_width" => PdfZoomMode::FitWidth,
        "fit-page" | "fit_page" => PdfZoomMode::FitPage,
        "actual" | "actual-size" => PdfZoomMode::Actual,
        _ => PdfZoomMode::Custom,
    }
}

fn color_rgba_for_name(name: &str, alpha: f64) -> (f64, f64, f64, f64) {
    match name.trim().to_ascii_lowercase().as_str() {
        "red" | "coral" | "pink" => (0.95, 0.36, 0.42, alpha),
        "green" | "mint" => (0.20, 0.78, 0.48, alpha),
        "blue" | "sky" => (0.04, 0.52, 1.00, alpha),
        "black" | "ink" => (0.12, 0.12, 0.14, alpha),
        "white" => (0.96, 0.96, 0.98, alpha),
        _ => (0.98, 0.82, 0.18, alpha), // warm yellow default
    }
}

// ── Global Callback Registration ─────────────────────────────────────────────

type PdfViewCb = Arc<dyn Fn(PdfViewEvent) + Send + Sync>;
static PDF_VIEW_CB: OnceLock<Mutex<Option<PdfViewCb>>> = OnceLock::new();

pub fn register_pdf_view_callback<F>(cb: F)
where
    F: Fn(PdfViewEvent) + Send + Sync + 'static,
{
    let cell = PDF_VIEW_CB.get_or_init(|| Mutex::new(None));
    *cell.lock().unwrap() = Some(Arc::new(cb));
}

fn emit_pdf_view_event(ev: PdfViewEvent) {
    let cb = PDF_VIEW_CB.get().and_then(|c| c.lock().unwrap().clone());
    if let Some(f) = cb {
        f(ev);
    }
}

// ── Draw Overlay NSView ──────────────────────────────────────────────────────

type StrokeCommitCb = Rc<dyn Fn(Vec<NSPoint>, String, f64)>;
use std::rc::Rc;

struct PdfDrawOverlayIvars {
    points: RefCell<Vec<NSPoint>>,
    color_name: RefCell<String>,
    stroke_width: Cell<f64>,
    on_commit: RefCell<Option<StrokeCommitCb>>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "WbPdfDrawOverlayView"]
    #[ivars = PdfDrawOverlayIvars]
    struct WbPdfDrawOverlayView;

    impl WbPdfDrawOverlayView {
        #[unsafe(method(acceptsFirstMouse:))]
        unsafe fn accepts_first_mouse(&self, _event: *mut NSEvent) -> Bool {
            Bool::YES
        }

        #[unsafe(method(resetCursorRects))]
        unsafe fn reset_cursor_rects(&self) {
            if let Some(cursor_cls) = AnyClass::get(c"NSCursor") {
                let cursor: *mut AnyObject = msg_send![cursor_cls, crosshairCursor];
                if !cursor.is_null() {
                    let bounds: NSRect = self.bounds();
                    let _: () = msg_send![self, addCursorRect: bounds, cursor: cursor];
                }
            }
        }

        #[unsafe(method(mouseDown:))]
        unsafe fn mouse_down(&self, event: *mut NSEvent) {
            if event.is_null() {
                return;
            }
            let win_pt = (&*event).locationInWindow();
            let local_pt = self.convertPoint_fromView(win_pt, None);
            let mut pts = self.ivars().points.borrow_mut();
            pts.clear();
            pts.push(local_pt);
            drop(pts);
            let _: () = msg_send![self, setNeedsDisplay: Bool::YES];
        }

        #[unsafe(method(mouseDragged:))]
        unsafe fn mouse_dragged(&self, event: *mut NSEvent) {
            if event.is_null() {
                return;
            }
            let win_pt = (&*event).locationInWindow();
            let local_pt = self.convertPoint_fromView(win_pt, None);
            let mut pts = self.ivars().points.borrow_mut();
            let should_push = pts
                .last()
                .map(|last| {
                    let dx = last.x - local_pt.x;
                    let dy = last.y - local_pt.y;
                    (dx * dx + dy * dy) >= 2.25
                })
                .unwrap_or(true);
            if should_push {
                pts.push(local_pt);
                drop(pts);
                let _: () = msg_send![self, setNeedsDisplay: Bool::YES];
            }
        }

        #[unsafe(method(mouseUp:))]
        unsafe fn mouse_up(&self, event: *mut NSEvent) {
            if !event.is_null() {
                let win_pt = (&*event).locationInWindow();
                let local_pt = self.convertPoint_fromView(win_pt, None);
                self.ivars().points.borrow_mut().push(local_pt);
            }
            let pts: Vec<NSPoint> = self.ivars().points.borrow_mut().drain(..).collect();
            let _: () = msg_send![self, setNeedsDisplay: Bool::YES];
            if pts.len() >= 2 {
                let color = self.ivars().color_name.borrow().clone();
                let width = self.ivars().stroke_width.get();
                if let Some(cb) = self.ivars().on_commit.borrow().clone() {
                    cb(pts, color, width);
                }
            }
        }

        #[unsafe(method(drawRect:))]
        unsafe fn draw_rect(&self, _dirty: NSRect) {
            let pts = self.ivars().points.borrow();
            if pts.len() < 2 {
                return;
            }
            let Some(path_cls) = AnyClass::get(c"NSBezierPath") else {
                return;
            };
            let path: *mut AnyObject = msg_send![path_cls, bezierPath];
            if path.is_null() {
                return;
            }
            let width = self.ivars().stroke_width.get().clamp(1.0, 14.0);
            let _: () = msg_send![path, setLineWidth: width];
            // NSLineCapStyleRound = 1, NSLineJoinStyleRound = 1
            let _: () = msg_send![path, setLineCapStyle: 1usize];
            let _: () = msg_send![path, setLineJoinStyle: 1usize];
            let _: () = msg_send![path, moveToPoint: pts[0]];
            for &pt in &pts[1..] {
                let _: () = msg_send![path, lineToPoint: pt];
            }
            let (r, g, b, a) = color_rgba_for_name(&self.ivars().color_name.borrow(), 0.92);
            let ns_color = NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a);
            let _: () = msg_send![&*ns_color, setStroke];
            let _: () = msg_send![path, stroke];
        }
    }
);

impl WbPdfDrawOverlayView {
    unsafe fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = mtm.alloc::<Self>().set_ivars(PdfDrawOverlayIvars {
            points: RefCell::new(Vec::new()),
            color_name: RefCell::new("red".to_string()),
            stroke_width: Cell::new(2.5),
            on_commit: RefCell::new(None),
        });
        let view: Retained<Self> =
            msg_send![super(this), initWithFrame: NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(100.0, 100.0))];
        view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        view.setHidden(true);
        view
    }
}

// ── Host NSView Wrapping PDFView + Draw Overlay ──────────────────────────────

struct PdfHostIvars {
    win_id: RefCell<String>,
    tab_id: RefCell<String>,
    loaded_path: RefCell<Option<PathBuf>>,
    pdf_view: RefCell<Option<Retained<AnyObject>>>,
    draw_overlay: RefCell<Option<Retained<WbPdfDrawOverlayView>>>,
    observers: RefCell<Vec<Retained<ProtocolObject<dyn NSObjectProtocol>>>>,
    zoom_mode: Cell<PdfZoomMode>,
    custom_scale: Cell<f64>,
    last_emitted_page: Cell<usize>,
    last_emitted_zoom: Cell<f64>,
    last_emitted_mode: Cell<PdfZoomMode>,
    last_applied_scale: Cell<f64>,
    suppress_scale_override: Cell<bool>,
    editing: Cell<bool>,
    search_query: RefCell<String>,
    search_selections: RefCell<Vec<Retained<AnyObject>>>,
    search_active_idx: Cell<usize>,
    is_light: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "WbPdfHostView"]
    #[ivars = PdfHostIvars]
    struct WbPdfHostView;

    impl WbPdfHostView {
        #[unsafe(method(keyDown:))]
        unsafe fn key_down(&self, event: *mut NSEvent) {
            if event.is_null() {
                return;
            }
            let ev = &*event;
            let flags: usize = msg_send![ev, modifierFlags];
            let cmd = (flags & (1 << 20)) != 0;
            let shift = (flags & (1 << 17)) != 0;
            let key_code: u16 = msg_send![ev, keyCode];

            if cmd {
                let chars: Option<Retained<NSString>> = msg_send![ev, charactersIgnoringModifiers];
                let ch = chars.map(|s| s.to_string().to_ascii_lowercase()).unwrap_or_default();
                let win_id = self.ivars().win_id.borrow().clone();
                if ch == "z" && self.ivars().editing.get() {
                    emit_pdf_view_event(PdfViewEvent::Shortcut {
                        win_id,
                        action: if shift { "redo" } else { "undo" }.to_string(),
                    });
                    return;
                }
            }

            // Page navigation keys: Page Up (116), Page Down (121), Left (123), Right (124), Home (115), End (119)
            let cur = self.ivars().last_emitted_page.get().max(1);
            let total = self.page_count_on_main().max(1);
            match key_code {
                116 => {
                    self.go_to_page_on_main(cur.saturating_sub(1).max(1));
                    return;
                }
                121 => {
                    self.go_to_page_on_main((cur + 1).min(total));
                    return;
                }
                123 if !self.is_horizontally_scrollable_on_main() => {
                    self.go_to_page_on_main(cur.saturating_sub(1).max(1));
                    return;
                }
                124 if !self.is_horizontally_scrollable_on_main() => {
                    self.go_to_page_on_main((cur + 1).min(total));
                    return;
                }
                115 => {
                    self.go_to_page_on_main(1);
                    return;
                }
                119 => {
                    self.go_to_page_on_main(total);
                    return;
                }
                _ => {}
            }

            let _: () = msg_send![super(self), keyDown: event];
        }
    }
);

unsafe fn find_scroll_view_recursive(view: *mut AnyObject, depth: usize) -> *mut AnyObject {
    if view.is_null() || depth > 5 {
        return std::ptr::null_mut();
    }
    let has_doc: bool = msg_send![view, respondsToSelector: sel!(documentView)];
    let has_content: bool = msg_send![view, respondsToSelector: sel!(contentView)];
    if has_doc && has_content {
        return view;
    }
    let subviews: *mut AnyObject = msg_send![view, subviews];
    if !subviews.is_null() {
        let n: usize = msg_send![subviews, count];
        for i in 0..n {
            let child: *mut AnyObject = msg_send![subviews, objectAtIndex: i];
            let found = find_scroll_view_recursive(child, depth + 1);
            if !found.is_null() {
                return found;
            }
        }
    }
    std::ptr::null_mut()
}

/// Compute the live 1-based page from a `PDFView` using visible-area intersection and the
/// bottom-of-document rule.
pub unsafe fn compute_page_from_pdf_view_on_main(pdf_view: *mut AnyObject) -> Option<(usize, usize)> {
    if pdf_view.is_null() {
        return None;
    }
    let doc: *mut AnyObject = msg_send![pdf_view, document];
    if doc.is_null() {
        return None;
    }
    let total_pages: usize = msg_send![doc, pageCount];
    if total_pages == 0 {
        return None;
    }
    if total_pages == 1 {
        return Some((1, 1));
    }

    // Check bottom-of-document on PDFView's internal NSScrollView
    let mut at_bottom = false;
    let scroll_view = find_scroll_view_recursive(pdf_view, 0);
    if !scroll_view.is_null() {
        let doc_view: *mut AnyObject = msg_send![scroll_view, documentView];
        let content_view: *mut AnyObject = msg_send![scroll_view, contentView];
        if !doc_view.is_null() && !content_view.is_null() {
            let doc_frame: NSRect = msg_send![doc_view, frame];
            let clip_bounds: NSRect = msg_send![content_view, bounds];
            let scrollable = doc_frame.size.height > clip_bounds.size.height + 2.0;
            if scrollable {
                let flipped: bool = msg_send![doc_view, isFlipped];
                let dist_from_bottom = if flipped {
                    (doc_frame.origin.y + doc_frame.size.height)
                        - (clip_bounds.origin.y + clip_bounds.size.height)
                } else {
                    clip_bounds.origin.y - doc_frame.origin.y
                };
                if dist_from_bottom <= 2.5 {
                    at_bottom = true;
                }
            }
        }
    }

    let view_bounds: NSRect = msg_send![pdf_view, bounds];
    let display_box: isize = msg_send![pdf_view, displayBox];
    let visible_pages: *mut AnyObject = msg_send![pdf_view, visiblePages];
    let mut page_rects: Vec<(usize, f64, f64, f64, f64)> = Vec::new();

    if !visible_pages.is_null() {
        let count: usize = msg_send![visible_pages, count];
        for i in 0..count {
            let page: *mut AnyObject = msg_send![visible_pages, objectAtIndex: i];
            if page.is_null() {
                continue;
            }
            let idx: usize = msg_send![doc, indexForPage: page];
            if idx >= total_pages {
                continue;
            }
            let page_bounds: NSRect = msg_send![page, boundsForBox: display_box];
            let in_view: NSRect = msg_send![pdf_view, convertRect: page_bounds, fromPage: page];
            page_rects.push((
                idx + 1,
                in_view.origin.x,
                in_view.origin.y,
                in_view.size.width,
                in_view.size.height,
            ));
        }
    }

    if page_rects.is_empty() && !at_bottom {
        // Fallback to PDFView's currentPage if visiblePages was temporarily empty during layout
        let cur: *mut AnyObject = msg_send![pdf_view, currentPage];
        if !cur.is_null() {
            let idx: usize = msg_send![doc, indexForPage: cur];
            if idx < total_pages {
                return Some((idx + 1, total_pages));
            }
        }
        return Some((1, total_pages));
    }

    let page = compute_current_pdf_page(
        &page_rects,
        (
            view_bounds.origin.x,
            view_bounds.origin.y,
            view_bounds.size.width,
            view_bounds.size.height,
        ),
        at_bottom,
        total_pages,
    );
    Some((page, total_pages))
}

impl WbPdfHostView {
    unsafe fn new(mtm: MainThreadMarker, win_id: String, is_light: bool) -> Option<Retained<Self>> {
        let pdf_cls = AnyClass::get(c"PDFView")?;
        let this = mtm.alloc::<Self>().set_ivars(PdfHostIvars {
            win_id: RefCell::new(win_id),
            tab_id: RefCell::new(String::new()),
            loaded_path: RefCell::new(None),
            pdf_view: RefCell::new(None),
            draw_overlay: RefCell::new(None),
            observers: RefCell::new(Vec::new()),
            zoom_mode: Cell::new(PdfZoomMode::FitWidth),
            custom_scale: Cell::new(1.0),
            last_emitted_page: Cell::new(1),
            last_emitted_zoom: Cell::new(1.0),
            last_emitted_mode: Cell::new(PdfZoomMode::FitWidth),
            last_applied_scale: Cell::new(1.0),
            suppress_scale_override: Cell::new(false),
            editing: Cell::new(false),
            search_query: RefCell::new(String::new()),
            search_selections: RefCell::new(Vec::new()),
            search_active_idx: Cell::new(0),
            is_light: Cell::new(is_light),
        });
        let init_rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(400.0, 400.0));
        let host: Retained<Self> = msg_send![super(this), initWithFrame: init_rect];
        host.setWantsLayer(true);

        let pdf_alloc: *mut AnyObject = msg_send![pdf_cls, alloc];
        let pdf_ptr: *mut AnyObject = msg_send![pdf_alloc, initWithFrame: init_rect];
        let pdf_view = Retained::from_raw(pdf_ptr)?;

        let mask = NSAutoresizingMaskOptions::ViewWidthSizable
            | NSAutoresizingMaskOptions::ViewHeightSizable;
        let _: () = msg_send![&*pdf_view, setAutoresizingMask: mask];
        // kPDFDisplaySinglePageContinuous = 1, kPDFDisplayBoxCropBox = 1
        let _: () = msg_send![&*pdf_view, setDisplayMode: 1isize];
        let _: () = msg_send![&*pdf_view, setDisplaysPageBreaks: Bool::YES];
        let _: () = msg_send![&*pdf_view, setDisplayBox: 1isize];
        let _: () = msg_send![&*pdf_view, setAutoScales: Bool::NO];
        let _: () = msg_send![&*pdf_view, setMinScaleFactor: PDF_MIN_ZOOM];
        let _: () = msg_send![&*pdf_view, setMaxScaleFactor: PDF_MAX_ZOOM];
        let _: () = msg_send![&*pdf_view, setPostsFrameChangedNotifications: Bool::YES];

        let pdf_nsview: &NSView = &*(Retained::as_ptr(&pdf_view) as *const NSView);
        host.addSubview(pdf_nsview);

        let overlay = WbPdfDrawOverlayView::new(mtm);
        overlay.setFrame(init_rect);
        let host_ptr = Retained::as_ptr(&host) as usize;
        *overlay.ivars().on_commit.borrow_mut() = Some(Rc::new(move |pts, color, width| {
            let h = &*(host_ptr as *const WbPdfHostView);
            h.commit_ink_stroke_on_main(&pts, &color, width);
        }));
        host.addSubview(&overlay);

        *host.ivars().pdf_view.borrow_mut() = Some(pdf_view);
        *host.ivars().draw_overlay.borrow_mut() = Some(overlay);

        host.apply_theme_on_main(is_light);
        host.install_observers_on_main();
        Some(host)
    }

    unsafe fn apply_theme_on_main(&self, is_light: bool) {
        self.ivars().is_light.set(is_light);
        let bg = if is_light {
            // Matches Performance Monitor light surface (#f5f5f7)
            NSColor::colorWithSRGBRed_green_blue_alpha(
                245.0 / 255.0,
                245.0 / 255.0,
                247.0 / 255.0,
                1.0,
            )
        } else {
            // Matches Performance Monitor dark background (#1c1c1e)
            NSColor::colorWithSRGBRed_green_blue_alpha(
                28.0 / 255.0,
                28.0 / 255.0,
                30.0 / 255.0,
                1.0,
            )
        };
        if let Some(ref pv) = *self.ivars().pdf_view.borrow() {
            let _: () = msg_send![&**pv, setBackgroundColor: &*bg];
        }
        if let Some(layer) = self.layer() {
            let cg = bg.CGColor();
            layer.setBackgroundColor(Some(&cg));
        }
    }

    unsafe fn remove_observers_on_main(&self) {
        let center = NSNotificationCenter::defaultCenter();
        for obs in self.ivars().observers.borrow_mut().drain(..) {
            let obs_any: &AnyObject = &*((&*obs) as *const _ as *const AnyObject);
            center.removeObserver(obs_any);
        }
    }

    unsafe fn install_observers_on_main(&self) {
        self.remove_observers_on_main();
        let pv_opt = self.ivars().pdf_view.borrow().clone();
        let Some(pv) = pv_opt else {
            return;
        };
        let center = NSNotificationCenter::defaultCenter();
        let host_addr = self as *const WbPdfHostView as usize;
        let pv_obj: &AnyObject = &*pv;

        let add_obs = |name: &str, obj: Option<&AnyObject>, kind: u8| {
            let ns_name = NSString::from_str(name);
            let block = RcBlock::new(move |_notif: NonNull<NSNotification>| {
                let host = &*(host_addr as *const WbPdfHostView);
                match kind {
                    // Scale changed (e.g. trackpad pinch or programmatic zoom)
                    1 => host.on_scale_changed_on_main(),
                    // Frame resized (window resize or sidebar toggle)
                    2 => host.on_frame_changed_on_main(),
                    // Page changed or scroll clip bounds changed
                    _ => host.recompute_and_emit_state_on_main(false),
                }
            });
            let obs = center.addObserverForName_object_queue_usingBlock(
                Some(&ns_name),
                obj,
                None,
                &block,
            );
            self.ivars().observers.borrow_mut().push(obs);
        };

        // 1. Official PDFKit page-changed notification
        add_obs("PDFViewPageChanged", Some(pv_obj), 0);
        // 2. Official PDFKit scale-changed notification (pinch / Cmd +/-)
        add_obs("PDFViewScaleChanged", Some(pv_obj), 1);
        // 3. View resize notification (window resize / sidebar open & close)
        add_obs("NSViewFrameDidChangeNotification", Some(pv_obj), 2);
        // 4. Scroll clip-view bounds notification (every scroll frame)
        let scroll_view = find_scroll_view_recursive(Retained::as_ptr(&pv) as *mut AnyObject, 0);
        if !scroll_view.is_null() {
            let content_view: *mut AnyObject = msg_send![scroll_view, contentView];
            if !content_view.is_null() {
                let _: () = msg_send![content_view, setPostsBoundsChangedNotifications: Bool::YES];
                add_obs(
                    "NSViewBoundsDidChangeNotification",
                    Some(&*content_view),
                    0,
                );
            }
        }
    }

    unsafe fn page_count_on_main(&self) -> usize {
        let pv_opt = self.ivars().pdf_view.borrow().clone();
        let Some(pv) = pv_opt else {
            return 0;
        };
        let doc: *mut AnyObject = msg_send![&*pv, document];
        if doc.is_null() {
            return 0;
        }
        msg_send![doc, pageCount]
    }

    unsafe fn is_horizontally_scrollable_on_main(&self) -> bool {
        let pv_opt = self.ivars().pdf_view.borrow().clone();
        let Some(pv) = pv_opt else {
            return false;
        };
        let scroll_view = find_scroll_view_recursive(Retained::as_ptr(&pv) as *mut AnyObject, 0);
        if scroll_view.is_null() {
            return false;
        }
        let doc_view: *mut AnyObject = msg_send![scroll_view, documentView];
        let content_view: *mut AnyObject = msg_send![scroll_view, contentView];
        if doc_view.is_null() || content_view.is_null() {
            return false;
        }
        let doc_frame: NSRect = msg_send![doc_view, frame];
        let clip_bounds: NSRect = msg_send![content_view, bounds];
        doc_frame.size.width > clip_bounds.size.width + 8.0
    }

    unsafe fn on_scale_changed_on_main(&self) {
        if self.ivars().suppress_scale_override.get() {
            return;
        }
        let pv_opt = self.ivars().pdf_view.borrow().clone();
        let Some(pv) = pv_opt else {
            return;
        };
        let scale: f64 = msg_send![&*pv, scaleFactor];
        let clamped = scale.clamp(PDF_MIN_ZOOM, PDF_MAX_ZOOM);
        let prev_applied = self.ivars().last_applied_scale.get();
        if (clamped - prev_applied).abs() > 0.015 {
            // User pinched to zoom — transition to Custom mode so resize doesn't snap it back
            self.ivars().zoom_mode.set(PdfZoomMode::Custom);
            self.ivars().custom_scale.set(clamped);
            self.ivars().last_applied_scale.set(clamped);
        }
        self.recompute_and_emit_state_on_main(false);
    }

    unsafe fn on_frame_changed_on_main(&self) {
        let mode = self.ivars().zoom_mode.get();
        if matches!(mode, PdfZoomMode::FitWidth | PdfZoomMode::FitPage) {
            self.apply_zoom_mode_on_main(mode, self.ivars().custom_scale.get(), false);
        } else {
            self.recompute_and_emit_state_on_main(false);
        }
    }

    unsafe fn apply_zoom_mode_on_main(&self, mode: PdfZoomMode, custom_scale: f64, force_emit: bool) {
        self.ivars().zoom_mode.set(mode);
        let clamped_custom = custom_scale.clamp(PDF_MIN_ZOOM, PDF_MAX_ZOOM);
        if mode == PdfZoomMode::Custom {
            self.ivars().custom_scale.set(clamped_custom);
        }
        let pv_opt = self.ivars().pdf_view.borrow().clone();
        let Some(pv) = pv_opt else {
            return;
        };
        let doc: *mut AnyObject = msg_send![&*pv, document];
        if doc.is_null() {
            return;
        }
        let total: usize = msg_send![doc, pageCount];
        if total == 0 {
            return;
        }

        // Reference page for Fit Width / Fit Page: current visible page (or page 0)
        let cur_idx = self
            .ivars()
            .last_emitted_page
            .get()
            .saturating_sub(1)
            .min(total - 1);
        let ref_page: *mut AnyObject = msg_send![doc, pageAtIndex: cur_idx];
        let (pw, ph, rot) = if !ref_page.is_null() {
            let b: NSRect = msg_send![ref_page, boundsForBox: 1isize];
            let r: isize = msg_send![ref_page, rotation];
            (b.size.width.max(1.0), b.size.height.max(1.0), r as i32)
        } else {
            (612.0, 792.0, 0)
        };

        let view_bounds: NSRect = msg_send![&*pv, bounds];
        let target_scale = compute_fit_scale(
            mode,
            pw,
            ph,
            rot,
            view_bounds.size.width,
            view_bounds.size.height,
            clamped_custom,
        );

        self.ivars().suppress_scale_override.set(true);
        let _: () = msg_send![&*pv, setAutoScales: Bool::NO];
        let _: () = msg_send![&*pv, setScaleFactor: target_scale];
        self.ivars().last_applied_scale.set(target_scale);
        self.ivars().suppress_scale_override.set(false);

        self.recompute_and_emit_state_on_main(force_emit);
    }

    unsafe fn go_to_page_on_main(&self, page_1based: usize) {
        let pv_opt = self.ivars().pdf_view.borrow().clone();
        let Some(pv) = pv_opt else {
            return;
        };
        let doc: *mut AnyObject = msg_send![&*pv, document];
        if doc.is_null() {
            return;
        }
        let total: usize = msg_send![doc, pageCount];
        if total == 0 {
            return;
        }
        let target = page_1based.clamp(1, total);
        let page: *mut AnyObject = msg_send![doc, pageAtIndex: target - 1];
        if !page.is_null() {
            let _: () = msg_send![&*pv, goToPage: page];
        }
        // Re-evaluate immediately; if document isn't scrollable (e.g. both pages fit at 50%),
        // honor the explicit jump target so clicking page 2 still selects page 2.
        let scrollable = self.is_vertically_scrollable_on_main();
        if !scrollable {
            self.ivars().last_emitted_page.set(target);
            let zoom: f64 = msg_send![&*pv, scaleFactor];
            let mode = self.ivars().zoom_mode.get();
            self.ivars().last_emitted_zoom.set(zoom);
            self.ivars().last_emitted_mode.set(mode);
            emit_pdf_view_event(PdfViewEvent::StateChanged {
                win_id: self.ivars().win_id.borrow().clone(),
                tab_id: self.ivars().tab_id.borrow().clone(),
                page: target,
                page_count: total,
                zoom,
                zoom_mode: zoom_mode_to_str(mode).to_string(),
            });
        } else {
            self.recompute_and_emit_state_on_main(true);
        }
    }

    unsafe fn is_vertically_scrollable_on_main(&self) -> bool {
        let pv_opt = self.ivars().pdf_view.borrow().clone();
        let Some(pv) = pv_opt else {
            return false;
        };
        let scroll_view = find_scroll_view_recursive(Retained::as_ptr(&pv) as *mut AnyObject, 0);
        if scroll_view.is_null() {
            return false;
        }
        let doc_view: *mut AnyObject = msg_send![scroll_view, documentView];
        let content_view: *mut AnyObject = msg_send![scroll_view, contentView];
        if doc_view.is_null() || content_view.is_null() {
            return false;
        }
        let doc_frame: NSRect = msg_send![doc_view, frame];
        let clip_bounds: NSRect = msg_send![content_view, bounds];
        doc_frame.size.height > clip_bounds.size.height + 2.0
    }

    unsafe fn recompute_and_emit_state_on_main(&self, force: bool) {
        let pv_opt = self.ivars().pdf_view.borrow().clone();
        let Some(pv) = pv_opt else {
            return;
        };
        let Some((page, total)) =
            compute_page_from_pdf_view_on_main(Retained::as_ptr(&pv) as *mut AnyObject)
        else {
            return;
        };
        let zoom: f64 = msg_send![&*pv, scaleFactor];
        let zoom = zoom.clamp(PDF_MIN_ZOOM, PDF_MAX_ZOOM);
        let mode = self.ivars().zoom_mode.get();

        let page_changed = page != self.ivars().last_emitted_page.get();
        let zoom_changed = (zoom - self.ivars().last_emitted_zoom.get()).abs() > 0.004;
        let mode_changed = mode != self.ivars().last_emitted_mode.get();

        if force || page_changed || zoom_changed || mode_changed {
            self.ivars().last_emitted_page.set(page);
            self.ivars().last_emitted_zoom.set(zoom);
            self.ivars().last_emitted_mode.set(mode);
            emit_pdf_view_event(PdfViewEvent::StateChanged {
                win_id: self.ivars().win_id.borrow().clone(),
                tab_id: self.ivars().tab_id.borrow().clone(),
                page,
                page_count: total,
                zoom,
                zoom_mode: zoom_mode_to_str(mode).to_string(),
            });
        }
    }

    unsafe fn load_document_on_main(
        &self,
        tab_id: &str,
        path: &Path,
        restore_page: Option<usize>,
        restore_zoom: Option<(PdfZoomMode, f64)>,
        preserve_view: bool,
    ) -> bool {
        let pv_opt = self.ivars().pdf_view.borrow().clone();
        let Some(pv) = pv_opt else {
            return false;
        };
        let Some(doc_cls) = AnyClass::get(c"PDFDocument") else {
            return false;
        };
        let path_str = path.to_string_lossy();
        let ns_path = NSString::from_str(&path_str);
        let ns_url = NSURL::fileURLWithPath(&ns_path);
        let alloc: *mut AnyObject = msg_send![doc_cls, alloc];
        let doc_ptr: *mut AnyObject = msg_send![alloc, initWithURL: &*ns_url];
        let Some(doc) = Retained::from_raw(doc_ptr) else {
            return false;
        };

        let prev_page = self.ivars().last_emitted_page.get().max(1);
        let prev_mode = self.ivars().zoom_mode.get();
        let prev_scale = self.ivars().last_emitted_zoom.get().clamp(PDF_MIN_ZOOM, PDF_MAX_ZOOM);

        *self.ivars().tab_id.borrow_mut() = tab_id.to_string();
        *self.ivars().loaded_path.borrow_mut() = Some(path.to_path_buf());
        self.ivars().search_selections.borrow_mut().clear();
        self.ivars().search_query.borrow_mut().clear();
        self.ivars().search_active_idx.set(0);

        let _: () = msg_send![&*pv, setHighlightedSelections: std::ptr::null::<AnyObject>()];
        let _: () = msg_send![&*pv, clearSelection];
        let _: () = msg_send![&*pv, setDocument: &*doc];

        // Re-install clip-view scroll observer because PDFView may recreate/reset its scroll state
        self.install_observers_on_main();

        let total: usize = msg_send![&*doc, pageCount];
        let target_page = if preserve_view {
            prev_page.clamp(1, total.max(1))
        } else {
            restore_page.unwrap_or(1).clamp(1, total.max(1))
        };
        let (target_mode, target_scale) = if preserve_view {
            (prev_mode, prev_scale)
        } else if let Some((m, s)) = restore_zoom {
            (m, s.clamp(PDF_MIN_ZOOM, PDF_MAX_ZOOM))
        } else {
            (PdfZoomMode::FitWidth, 1.0)
        };

        self.ivars().last_emitted_page.set(target_page);
        self.apply_zoom_mode_on_main(target_mode, target_scale, false);
        if total > 0 {
            let page_obj: *mut AnyObject = msg_send![&*doc, pageAtIndex: target_page - 1];
            if !page_obj.is_null() {
                let _: () = msg_send![&*pv, goToPage: page_obj];
            }
        }
        self.recompute_and_emit_state_on_main(true);
        true
    }

    unsafe fn commit_ink_stroke_on_main(&self, overlay_pts: &[NSPoint], color_name: &str, width: f64) {
        if overlay_pts.len() < 2 {
            return;
        }
        let pv_opt = self.ivars().pdf_view.borrow().clone();
        let Some(pv) = pv_opt else {
            return;
        };
        let overlay_opt = self.ivars().draw_overlay.borrow().clone();
        let Some(overlay) = overlay_opt else {
            return;
        };
        let doc: *mut AnyObject = msg_send![&*pv, document];
        if doc.is_null() {
            return;
        }
        let Some(ann_cls) = AnyClass::get(c"PDFAnnotation") else {
            return;
        };
        let Some(path_cls) = AnyClass::get(c"NSBezierPath") else {
            return;
        };

        // Convert overlay points -> pdf_view coordinates -> page coordinates
        let pv_view: &NSView = &*(Retained::as_ptr(&pv) as *const NSView);
        let first_in_pv = pv_view.convertPoint_fromView(overlay_pts[0], Some(&overlay));
        let page: *mut AnyObject = msg_send![&*pv, pageForPoint: first_in_pv, nearest: Bool::YES];
        if page.is_null() {
            return;
        }

        let mut page_pts: Vec<NSPoint> = Vec::with_capacity(overlay_pts.len());
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;

        for &pt in overlay_pts {
            let in_pv = pv_view.convertPoint_fromView(pt, Some(&overlay));
            let in_page: NSPoint = msg_send![&*pv, convertPoint: in_pv, toPage: page];
            if in_page.x.is_finite() && in_page.y.is_finite() {
                min_x = min_x.min(in_page.x);
                min_y = min_y.min(in_page.y);
                max_x = max_x.max(in_page.x);
                max_y = max_y.max(in_page.y);
                page_pts.push(in_page);
            }
        }
        if page_pts.len() < 2 || !min_x.is_finite() {
            return;
        }

        let scale: f64 = msg_send![&*pv, scaleFactor];
        let page_line_w = (width / scale.max(0.25)).clamp(1.0, 18.0);
        let pad = page_line_w * 2.0 + 4.0;
        let bounds = NSRect::new(
            NSPoint::new(min_x - pad, min_y - pad),
            NSSize::new(
                (max_x - min_x + pad * 2.0).max(8.0),
                (max_y - min_y + pad * 2.0).max(8.0),
            ),
        );

        let bezier: *mut AnyObject = msg_send![path_cls, bezierPath];
        if bezier.is_null() {
            return;
        }
        let _: () = msg_send![bezier, setLineWidth: page_line_w];
        let _: () = msg_send![bezier, setLineCapStyle: 1usize];
        let _: () = msg_send![bezier, setLineJoinStyle: 1usize];

        let p0 = NSPoint::new(page_pts[0].x - bounds.origin.x, page_pts[0].y - bounds.origin.y);
        let _: () = msg_send![bezier, moveToPoint: p0];
        for &pt in &page_pts[1..] {
            let local = NSPoint::new(pt.x - bounds.origin.x, pt.y - bounds.origin.y);
            let _: () = msg_send![bezier, lineToPoint: local];
        }

        let subtype = NSString::from_str("Ink");
        let ann: *mut AnyObject = msg_send![ann_cls, alloc];
        let ann: *mut AnyObject = msg_send![
            ann,
            initWithBounds: bounds,
            forType: &*subtype,
            withProperties: std::ptr::null::<AnyObject>()
        ];
        if ann.is_null() {
            return;
        }
        let (r, g, b, a) = color_rgba_for_name(color_name, 0.92);
        let ns_color = NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a);
        let _: () = msg_send![ann, setColor: &*ns_color];
        if let Some(border_cls) = AnyClass::get(c"PDFBorder") {
            let border: *mut AnyObject = msg_send![border_cls, new];
            if !border.is_null() {
                let _: () = msg_send![border, setLineWidth: page_line_w];
                let _: () = msg_send![ann, setBorder: border];
                let _: () = msg_send![border, release];
            }
        }
        let _: () = msg_send![ann, addBezierPath: bezier];
        let _: () = msg_send![page, addAnnotation: ann];
        let _: () = msg_send![ann, release];

        // Persist mutated PDF to a staging file and notify backend to commit a revision
        let tmp = std::env::temp_dir().join(format!(
            "navigator_pdf_ink_{}_{}.pdf",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        let ns_out = NSString::from_str(&tmp.to_string_lossy());
        let out_url = NSURL::fileURLWithPath(&ns_out);
        let ok: Bool = msg_send![doc, writeToURL: &*out_url];
        if ok.as_bool() {
            emit_pdf_view_event(PdfViewEvent::DocumentMutated {
                win_id: self.ivars().win_id.borrow().clone(),
                tab_id: self.ivars().tab_id.borrow().clone(),
                output_path: tmp,
            });
        }
    }

    unsafe fn highlight_current_selection_on_main(&self, color_name: &str) -> Option<(usize, PathBuf)> {
        let pv_opt = self.ivars().pdf_view.borrow().clone()?;
        let doc: *mut AnyObject = msg_send![&*pv_opt, document];
        if doc.is_null() {
            return None;
        }
        let sel_obj: *mut AnyObject = msg_send![&*pv_opt, currentSelection];
        if sel_obj.is_null() {
            return Some((0, PathBuf::new()));
        }
        let ann_cls = AnyClass::get(c"PDFAnnotation")?;
        let lines: *mut AnyObject = msg_send![sel_obj, selectionsByLine];
        if lines.is_null() {
            return Some((0, PathBuf::new()));
        }
        let (r, g, b, a) = color_rgba_for_name(color_name, 0.42);
        let ns_color = NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a);
        let subtype = NSString::from_str("Highlight");

        let lcount: usize = msg_send![lines, count];
        let mut added = 0usize;
        for i in 0..lcount {
            let line_sel: *mut AnyObject = msg_send![lines, objectAtIndex: i];
            if line_sel.is_null() {
                continue;
            }
            let pages: *mut AnyObject = msg_send![line_sel, pages];
            if pages.is_null() {
                continue;
            }
            let pcount: usize = msg_send![pages, count];
            if pcount == 0 {
                continue;
            }
            let page: *mut AnyObject = msg_send![pages, objectAtIndex: 0usize];
            if page.is_null() {
                continue;
            }
            let rect: NSRect = msg_send![line_sel, boundsForPage: page];
            if rect.size.width < 1.0 || rect.size.height < 1.0 {
                continue;
            }
            let ann: *mut AnyObject = msg_send![ann_cls, alloc];
            let ann: *mut AnyObject = msg_send![
                ann,
                initWithBounds: rect,
                forType: &*subtype,
                withProperties: std::ptr::null::<AnyObject>()
            ];
            if !ann.is_null() {
                let _: () = msg_send![ann, setColor: &*ns_color];
                let _: () = msg_send![page, addAnnotation: ann];
                let _: () = msg_send![ann, release];
                added += 1;
            }
        }
        if added == 0 {
            return Some((0, PathBuf::new()));
        }
        let _: () = msg_send![&*pv_opt, clearSelection];

        let tmp = std::env::temp_dir().join(format!(
            "navigator_pdf_hl_{}_{}.pdf",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        let ns_out = NSString::from_str(&tmp.to_string_lossy());
        let out_url = NSURL::fileURLWithPath(&ns_out);
        let ok: Bool = msg_send![doc, writeToURL: &*out_url];
        if ok.as_bool() {
            Some((added, tmp))
        } else {
            None
        }
    }

    unsafe fn find_in_document_on_main(&self, query: &str) -> (usize, usize, Option<usize>) {
        let pv_opt = self.ivars().pdf_view.borrow().clone();
        let Some(pv) = pv_opt else {
            return (0, 0, None);
        };
        let doc: *mut AnyObject = msg_send![&*pv, document];
        if doc.is_null() {
            return (0, 0, None);
        }
        let q = query.trim();
        *self.ivars().search_query.borrow_mut() = q.to_string();
        self.ivars().search_selections.borrow_mut().clear();
        self.ivars().search_active_idx.set(0);

        if q.is_empty() {
            let _: () = msg_send![&*pv, setHighlightedSelections: std::ptr::null::<AnyObject>()];
            let _: () = msg_send![&*pv, clearSelection];
            return (0, 0, None);
        }

        let ns_q = NSString::from_str(q);
        // NSCaseInsensitiveSearch = 1
        let arr: *mut AnyObject = msg_send![doc, findString: &*ns_q, withOptions: 1usize];
        if arr.is_null() {
            let _: () = msg_send![&*pv, setHighlightedSelections: std::ptr::null::<AnyObject>()];
            let _: () = msg_send![&*pv, clearSelection];
            return (0, 0, None);
        }
        let count: usize = msg_send![arr, count];
        if count == 0 {
            let _: () = msg_send![&*pv, setHighlightedSelections: std::ptr::null::<AnyObject>()];
            let _: () = msg_send![&*pv, clearSelection];
            return (0, 0, None);
        }

        let mut list = Vec::with_capacity(count.min(500));
        for i in 0..count.min(500) {
            let s: *mut AnyObject = msg_send![arr, objectAtIndex: i];
            if let Some(ret) = Retained::retain(s) {
                list.push(ret);
            }
        }
        let total = list.len();
        let _: () = msg_send![&*pv, setHighlightedSelections: arr];
        *self.ivars().search_selections.borrow_mut() = list;

        let page = self.focus_search_index_on_main(0);
        (total, if total > 0 { 1 } else { 0 }, page)
    }

    unsafe fn step_search_on_main(&self, delta: i32) -> (usize, usize, Option<usize>) {
        let total = self.ivars().search_selections.borrow().len();
        if total == 0 {
            return (0, 0, None);
        }
        let cur = self.ivars().search_active_idx.get();
        let next = if delta < 0 {
            (cur + total - 1) % total
        } else {
            (cur + 1) % total
        };
        let page = self.focus_search_index_on_main(next);
        (total, next + 1, page)
    }

    unsafe fn focus_search_index_on_main(&self, idx: usize) -> Option<usize> {
        let pv_opt = self.ivars().pdf_view.borrow().clone()?;
        let doc: *mut AnyObject = msg_send![&*pv_opt, document];
        if doc.is_null() {
            return None;
        }
        let sel_opt = self.ivars().search_selections.borrow().get(idx).cloned()?;
        self.ivars().search_active_idx.set(idx);
        let _: () = msg_send![&*pv_opt, setCurrentSelection: &*sel_opt, animate: Bool::YES];
        let _: () = msg_send![&*pv_opt, goToSelection: &*sel_opt];

        let mut match_page: Option<usize> = None;
        let pages: *mut AnyObject = msg_send![&*sel_opt, pages];
        if !pages.is_null() {
            let pcount: usize = msg_send![pages, count];
            if pcount > 0 {
                let first: *mut AnyObject = msg_send![pages, objectAtIndex: 0usize];
                if !first.is_null() {
                    let pidx: usize = msg_send![doc, indexForPage: first];
                    let total: usize = msg_send![doc, pageCount];
                    if pidx < total {
                        match_page = Some(pidx + 1);
                    }
                }
            }
        }
        self.recompute_and_emit_state_on_main(true);
        match_page
    }

    unsafe fn print_on_main(&self) -> bool {
        let pv_opt = self.ivars().pdf_view.borrow().clone();
        let Some(pv) = pv_opt else {
            return false;
        };
        let Some(pi_cls) = AnyClass::get(c"NSPrintInfo") else {
            return false;
        };
        let shared: *mut AnyObject = msg_send![pi_cls, sharedPrintInfo];
        if shared.is_null() {
            return false;
        }
        let supports: bool =
            msg_send![&*pv, respondsToSelector: sel!(printWithInfo:autoRotate:pageScaling:)];
        if supports {
            // kPDFPrintPageScaleToFit = 1
            let _: () = msg_send![
                &*pv,
                printWithInfo: shared,
                autoRotate: Bool::YES,
                pageScaling: 1isize
            ];
            return true;
        }
        let _: () = msg_send![&*pv, print: std::ptr::null::<AnyObject>()];
        true
    }
}

thread_local! {
    static PDF_HOST_VIEWS: RefCell<HashMap<String, Retained<WbPdfHostView>>> =
        RefCell::new(HashMap::new());
}

// ── Native Zoom Menu Target ──────────────────────────────────────────────────

struct PdfZoomMenuTargetIvars {
    picked: RefCell<Option<isize>>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "WbPdfZoomMenuTarget"]
    #[ivars = PdfZoomMenuTargetIvars]
    struct WbPdfZoomMenuTarget;

    impl WbPdfZoomMenuTarget {
        #[unsafe(method(wbPickPdfZoomItem:))]
        unsafe fn wb_pick_pdf_zoom_item(&self, sender: *mut AnyObject) {
            if !sender.is_null() {
                let tag: isize = msg_send![sender, tag];
                *self.ivars().picked.borrow_mut() = Some(tag);
            }
        }
    }
);

impl WbPdfZoomMenuTarget {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let alloc = mtm.alloc::<Self>().set_ivars(PdfZoomMenuTargetIvars {
            picked: RefCell::new(None),
        });
        unsafe { msg_send![super(alloc), init] }
    }
}

// ── Public Native API ────────────────────────────────────────────────────────

pub fn sync_native_pdf_view(
    window: &tauri::Window,
    win_id: &str,
    tab_id: &str,
    pdf_path: Option<PathBuf>,
    frame: (f64, f64, f64, f64),
    is_light: bool,
    restore_page: Option<usize>,
    restore_zoom: Option<(PdfZoomMode, f64)>,
    force_reload_preserve: bool,
) {
    let win_c = window.clone();
    let wid = win_id.to_string();
    let tid = tab_id.to_string();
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

        let Some(path) = pdf_path else {
            PDF_HOST_VIEWS.with(|cell| {
                if let Some(host) = cell.borrow().get(&wid) {
                    host.setHidden(true);
                }
            });
            return;
        };

        let host: Option<Retained<WbPdfHostView>> = PDF_HOST_VIEWS.with(|cell| {
            let mut map = cell.borrow_mut();
            if let Some(existing) = map.get(&wid) {
                return Some(existing.clone());
            }
            let created = WbPdfHostView::new(mtm, wid.clone(), is_light)?;
            content_view.addSubview(&created);
            map.insert(wid.clone(), created.clone());
            Some(created)
        });
        let Some(host) = host else {
            return;
        };

        if host.superview().is_none() {
            content_view.addSubview(&host);
        }
        host.apply_theme_on_main(is_light);

        let (x, y, w, h) = frame;
        let content_bounds = content_view.bounds();
        let ns_y = (content_bounds.size.height - y - h).max(0.0);
        let ns_rect = NSRect::new(NSPoint::new(x, ns_y), NSSize::new(w.max(120.0), h.max(80.0)));
        host.setFrame(ns_rect);
        host.setHidden(false);

        // Keep PDFView directly inside the content rect without covering floating popovers
        let needs_load = force_reload_preserve
            || host.ivars().loaded_path.borrow().as_deref() != Some(path.as_path())
            || *host.ivars().tab_id.borrow() != tid;

        if needs_load {
            let same_tab = *host.ivars().tab_id.borrow() == tid;
            let preserve = force_reload_preserve && same_tab;
            let _ = host.load_document_on_main(
                &tid,
                &path,
                restore_page,
                restore_zoom,
                preserve,
            );
        } else {
            let mode = host.ivars().zoom_mode.get();
            if matches!(mode, PdfZoomMode::FitWidth | PdfZoomMode::FitPage) {
                host.apply_zoom_mode_on_main(mode, host.ivars().custom_scale.get(), false);
            } else {
                host.recompute_and_emit_state_on_main(false);
            }
        }
    });
}

pub fn hide_native_pdf_view(app: &tauri::AppHandle, win_id: &str) {
    let wid = win_id.to_string();
    let _ = app.run_on_main_thread(move || {
        PDF_HOST_VIEWS.with(|cell| {
            if let Some(host) = cell.borrow().get(&wid) {
                host.setHidden(true);
            }
        });
    });
}

pub fn cleanup_native_pdf_view(app: &tauri::AppHandle, win_id: &str) {
    let wid = win_id.to_string();
    let _ = app.run_on_main_thread(move || unsafe {
        PDF_HOST_VIEWS.with(|cell| {
            if let Some(host) = cell.borrow_mut().remove(&wid) {
                host.remove_observers_on_main();
                host.removeFromSuperview();
            }
        });
    });
}

pub fn native_pdf_go_to_page(app: &tauri::AppHandle, win_id: &str, page_1based: usize) {
    let wid = win_id.to_string();
    let _ = app.run_on_main_thread(move || unsafe {
        PDF_HOST_VIEWS.with(|cell| {
            if let Some(host) = cell.borrow().get(&wid) {
                host.go_to_page_on_main(page_1based);
            }
        });
    });
}

pub fn native_pdf_set_zoom(
    app: &tauri::AppHandle,
    win_id: &str,
    mode: PdfZoomMode,
    scale: Option<f64>,
) {
    let wid = win_id.to_string();
    let _ = app.run_on_main_thread(move || unsafe {
        PDF_HOST_VIEWS.with(|cell| {
            if let Some(host) = cell.borrow().get(&wid) {
                let s = scale.unwrap_or_else(|| host.ivars().last_emitted_zoom.get());
                host.apply_zoom_mode_on_main(mode, s, true);
            }
        });
    });
}

pub fn native_pdf_step_zoom(app: &tauri::AppHandle, win_id: &str, delta: i32) {
    let wid = win_id.to_string();
    let _ = app.run_on_main_thread(move || unsafe {
        PDF_HOST_VIEWS.with(|cell| {
            if let Some(host) = cell.borrow().get(&wid) {
                let cur = host.ivars().last_emitted_zoom.get();
                let next = step_pdf_zoom(cur, delta);
                host.apply_zoom_mode_on_main(PdfZoomMode::Custom, next, true);
            }
        });
    });
}

pub fn native_pdf_set_editing_mode(app: &tauri::AppHandle, win_id: &str, editing: bool) {
    let wid = win_id.to_string();
    let _ = app.run_on_main_thread(move || {
        PDF_HOST_VIEWS.with(|cell| {
            if let Some(host) = cell.borrow().get(&wid) {
                host.ivars().editing.set(editing);
                if !editing {
                    if let Some(ref ov) = *host.ivars().draw_overlay.borrow() {
                        ov.setHidden(true);
                    }
                }
            }
        });
    });
}

pub fn native_pdf_set_draw_mode(
    app: &tauri::AppHandle,
    win_id: &str,
    enabled: bool,
    color_name: String,
    stroke_width: f64,
) {
    let wid = win_id.to_string();
    let _ = app.run_on_main_thread(move || unsafe {
        PDF_HOST_VIEWS.with(|cell| {
            if let Some(host) = cell.borrow().get(&wid) {
                if let Some(ref ov) = *host.ivars().draw_overlay.borrow() {
                    *ov.ivars().color_name.borrow_mut() = color_name;
                    ov.ivars().stroke_width.set(stroke_width.clamp(1.0, 14.0));
                    ov.setHidden(!enabled);
                    if let Some(win) = ov.window() {
                        let _: () = msg_send![&*win, invalidateCursorRectsForView: &**ov];
                    }
                }
            }
        });
    });
}

pub fn native_pdf_highlight_selection(
    app: &tauri::AppHandle,
    win_id: &str,
    color_name: String,
) -> tokio::sync::oneshot::Receiver<Option<(usize, PathBuf)>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fb = tx_cell.clone();
    let wid = win_id.to_string();
    let scheduled = app.run_on_main_thread(move || unsafe {
        let res = PDF_HOST_VIEWS.with(|cell| {
            cell.borrow()
                .get(&wid)
                .and_then(|host| host.highlight_current_selection_on_main(&color_name))
        });
        if let Some(s) = tx_cell.lock().unwrap().take() {
            let _ = s.send(res);
        }
    });
    if scheduled.is_err() {
        if let Some(s) = tx_fb.lock().unwrap().take() {
            let _ = s.send(None);
        }
    }
    rx
}

pub fn native_pdf_find(
    app: &tauri::AppHandle,
    win_id: &str,
    query: String,
) -> tokio::sync::oneshot::Receiver<(usize, usize, Option<usize>)> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fb = tx_cell.clone();
    let wid = win_id.to_string();
    let scheduled = app.run_on_main_thread(move || unsafe {
        let res = PDF_HOST_VIEWS.with(|cell| {
            cell.borrow()
                .get(&wid)
                .map(|host| host.find_in_document_on_main(&query))
                .unwrap_or((0, 0, None))
        });
        if let Some(s) = tx_cell.lock().unwrap().take() {
            let _ = s.send(res);
        }
    });
    if scheduled.is_err() {
        if let Some(s) = tx_fb.lock().unwrap().take() {
            let _ = s.send((0, 0, None));
        }
    }
    rx
}

pub fn native_pdf_find_step(
    app: &tauri::AppHandle,
    win_id: &str,
    delta: i32,
) -> tokio::sync::oneshot::Receiver<(usize, usize, Option<usize>)> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fb = tx_cell.clone();
    let wid = win_id.to_string();
    let scheduled = app.run_on_main_thread(move || unsafe {
        let res = PDF_HOST_VIEWS.with(|cell| {
            cell.borrow()
                .get(&wid)
                .map(|host| host.step_search_on_main(delta))
                .unwrap_or((0, 0, None))
        });
        if let Some(s) = tx_cell.lock().unwrap().take() {
            let _ = s.send(res);
        }
    });
    if scheduled.is_err() {
        if let Some(s) = tx_fb.lock().unwrap().take() {
            let _ = s.send((0, 0, None));
        }
    }
    rx
}

pub fn native_pdf_get_state(
    app: &tauri::AppHandle,
    win_id: &str,
) -> tokio::sync::oneshot::Receiver<Option<(usize, usize, f64, String)>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fb = tx_cell.clone();
    let wid = win_id.to_string();
    let scheduled = app.run_on_main_thread(move || unsafe {
        let res = PDF_HOST_VIEWS.with(|cell| {
            cell.borrow().get(&wid).and_then(|host| {
                let pv_opt = host.ivars().pdf_view.borrow().clone()?;
                let (page, total) =
                    compute_page_from_pdf_view_on_main(Retained::as_ptr(&pv_opt) as *mut AnyObject)?;
                let zoom: f64 = msg_send![&*pv_opt, scaleFactor];
                let mode = zoom_mode_to_str(host.ivars().zoom_mode.get()).to_string();
                Some((page, total, zoom.clamp(PDF_MIN_ZOOM, PDF_MAX_ZOOM), mode))
            })
        });
        if let Some(s) = tx_cell.lock().unwrap().take() {
            let _ = s.send(res);
        }
    });
    if scheduled.is_err() {
        if let Some(s) = tx_fb.lock().unwrap().take() {
            let _ = s.send(None);
        }
    }
    rx
}

pub fn native_pdf_print(app: &tauri::AppHandle, win_id: &str) -> tokio::sync::oneshot::Receiver<bool> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fb = tx_cell.clone();
    let wid = win_id.to_string();
    let scheduled = app.run_on_main_thread(move || unsafe {
        let ok = PDF_HOST_VIEWS.with(|cell| {
            cell.borrow()
                .get(&wid)
                .map(|host| host.print_on_main())
                .unwrap_or(false)
        });
        if let Some(s) = tx_cell.lock().unwrap().take() {
            let _ = s.send(ok);
        }
    });
    if scheduled.is_err() {
        if let Some(s) = tx_fb.lock().unwrap().take() {
            let _ = s.send(false);
        }
    }
    rx
}

/// Show a native macOS zoom menu anchored at the cursor inside `bar_webview` with
/// Fit Width, Fit Page, Actual Size, and 50%–300% presets.
pub fn show_pdf_zoom_menu_native(
    bar_webview: &tauri::Webview,
    current_mode: String,
    current_zoom: f64,
) -> tokio::sync::oneshot::Receiver<Option<(PdfZoomMode, Option<f64>)>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = Arc::new(Mutex::new(Some(tx)));
    let tx_fb = tx_cell.clone();
    let scheduled = bar_webview.with_webview(move |pv| unsafe {
        let mut out = None;
        if let Some(mtm) = MainThreadMarker::new() {
            let ns_view = pv.inner() as *const NSView;
            if !ns_view.is_null() {
                let view_ref = &*ns_view;
                if let Some(window) = view_ref.window() {
                    if let (Some(menu_cls), Some(item_cls)) =
                        (AnyClass::get(c"NSMenu"), AnyClass::get(c"NSMenuItem"))
                    {
                        let target = WbPdfZoomMenuTarget::new(mtm);
                        let menu: *mut AnyObject = msg_send![menu_cls, alloc];
                        let empty = NSString::from_str("");
                        let menu: *mut AnyObject = msg_send![menu, initWithTitle: &*empty];
                        let _: () = msg_send![menu, setAutoenablesItems: Bool::NO];

                        let mode_enum = zoom_mode_from_str(&current_mode);
                        let cur_pct = (current_zoom * 100.0).round() as i32;

                        let add_item = |title: &str, tag: isize, checked: bool, key: &str, mask: usize| {
                            let item: *mut AnyObject = msg_send![item_cls, alloc];
                            let ns_t = NSString::from_str(title);
                            let ns_k = NSString::from_str(key);
                            let item: *mut AnyObject = msg_send![
                                item,
                                initWithTitle: &*ns_t,
                                action: sel!(wbPickPdfZoomItem:),
                                keyEquivalent: &*ns_k
                            ];
                            if mask != 0 {
                                let _: () = msg_send![item, setKeyEquivalentModifierMask: mask];
                            }
                            let _: () = msg_send![item, setTarget: &*target];
                            let _: () = msg_send![item, setTag: tag];
                            let _: () = msg_send![item, setState: if checked { 1isize } else { 0isize }];
                            let _: () = msg_send![menu, addItem: item];
                            let _: () = msg_send![item, release];
                        };

                        const CMD_MASK: usize = 1 << 20;
                        add_item("Fit Width", 1, mode_enum == PdfZoomMode::FitWidth, "", 0);
                        add_item("Fit Page", 2, mode_enum == PdfZoomMode::FitPage, "", 0);
                        add_item(
                            "Actual Size (100%)",
                            3,
                            mode_enum == PdfZoomMode::Actual,
                            "0",
                            CMD_MASK,
                        );
                        let sep: *mut AnyObject = msg_send![item_cls, separatorItem];
                        let _: () = msg_send![menu, addItem: sep];

                        let presets: &[(i32, isize)] = &[
                            (50, 50),
                            (75, 75),
                            (100, 100),
                            (125, 125),
                            (150, 150),
                            (200, 200),
                            (300, 300),
                        ];
                        for &(pct, tag) in presets {
                            let checked = mode_enum == PdfZoomMode::Custom && (cur_pct - pct).abs() <= 1;
                            add_item(&format!("{pct}%"), tag, checked, "", 0);
                        }

                        let win_pt = window.mouseLocationOutsideOfEventStream();
                        let local_pt = view_ref.convertPoint_fromView(win_pt, None);
                        let _: Bool = msg_send![
                            menu,
                            popUpMenuPositioningItem: std::ptr::null::<AnyObject>(),
                            atLocation: local_pt,
                            inView: view_ref
                        ];
                        let _: () = msg_send![menu, release];

                        out = match *target.ivars().picked.borrow() {
                            Some(1) => Some((PdfZoomMode::FitWidth, None)),
                            Some(2) => Some((PdfZoomMode::FitPage, None)),
                            Some(3) => Some((PdfZoomMode::Actual, Some(1.0))),
                            Some(p) if (50..=300).contains(&p) => {
                                Some((PdfZoomMode::Custom, Some((p as f64) / 100.0)))
                            }
                            _ => None,
                        };
                    }
                }
            }
        }
        if let Some(s) = tx_cell.lock().unwrap().take() {
            let _ = s.send(out);
        }
    });
    if scheduled.is_err() {
        if let Some(s) = tx_fb.lock().unwrap().take() {
            let _ = s.send(None);
        }
    }
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Helper: simulate a vertical stack of pages with arbitrary `(width, height)` sizes and
    /// `gap` points between pages, scaled by `zoom`, viewed through a `(vp_w, vp_h)` viewport
    /// scrolled to `scroll_y` from top.
    fn simulate_stack(
        page_sizes: &[(f64, f64)],
        zoom: f64,
        vp_w: f64,
        vp_h: f64,
        scroll_y: f64,
    ) -> usize {
        let gap = 10.0 * zoom;
        let pad = 12.0 * zoom;
        let mut y = pad;
        let mut rects = Vec::with_capacity(page_sizes.len());
        for (i, &(w, h)) in page_sizes.iter().enumerate() {
            let sw = w * zoom;
            let sh = h * zoom;
            let x = ((vp_w - sw) * 0.5).max(0.0);
            rects.push((i + 1, x, y, sw, sh));
            y += sh + gap;
        }
        let doc_h = y - gap + pad;
        let max_scroll = (doc_h - vp_h).max(0.0);
        let scrollable = doc_h > vp_h + 2.0;
        let clamped_scroll = scroll_y.clamp(0.0, max_scroll);
        let at_bottom = scrollable && (max_scroll - clamped_scroll) <= 2.5;
        // Convert to viewport-local coordinates
        let local_rects: Vec<(usize, f64, f64, f64, f64)> = rects
            .into_iter()
            .map(|(p, x, ry, w, h)| (p, x, ry - clamped_scroll, w, h))
            .collect();
        compute_current_pdf_page(&local_rects, (0.0, 0.0, vp_w, vp_h), at_bottom, page_sizes.len())
    }

    #[test]
    fn single_page_always_reports_page_1_across_zoom_50_to_300() {
        let sizes = [(612.0, 792.0)];
        for zoom in [0.5, 0.75, 1.0, 1.5, 2.0, 3.0] {
            for scroll_y in [0.0, 200.0, 9999.0] {
                assert_eq!(simulate_stack(&sizes, zoom, 900.0, 700.0, scroll_y), 1);
            }
        }
    }

    #[test]
    fn two_page_pdf_switches_precisely_at_majority_visible_area() {
        // Two equal Letter pages (612x792) at 100% zoom in a 700pt tall viewport
        let sizes = [(612.0, 792.0), (612.0, 792.0)];
        // Top of doc -> Page 1
        assert_eq!(simulate_stack(&sizes, 1.0, 900.0, 700.0, 0.0), 1);
        // Page 1 occupies y=12..804, Page 2 occupies y=814..1606.
        // At scroll_y = 450: Page 1 visible = 804-450 = 354pt, Page 2 visible = (450+700)-814 = 336pt -> Page 1
        assert_eq!(simulate_stack(&sizes, 1.0, 900.0, 700.0, 450.0), 1);
        // At scroll_y = 470: Page 1 visible = 804-470 = 334pt, Page 2 visible = (470+700)-814 = 356pt -> Page 2!
        // (The old 35% probe stayed stuck on Page 1 all the way to scroll_y = 560+!)
        assert_eq!(simulate_stack(&sizes, 1.0, 900.0, 700.0, 470.0), 2);
        // Very bottom -> Page 2
        assert_eq!(simulate_stack(&sizes, 1.0, 900.0, 700.0, 9999.0), 2);
    }

    #[test]
    fn short_last_page_reports_last_page_at_bottom_across_zooms() {
        // Tall Page 1 (612x1100) + very short Page 2 (612x180)
        let sizes = [(612.0, 1100.0), (612.0, 180.0)];
        for zoom in [0.75, 1.0, 1.5, 2.0, 3.0] {
            // Even though Page 1 still covers ~70% of the viewport when scrolled to the bottom,
            // the bottom-of-document rule MUST report Page 2.
            assert_eq!(
                simulate_stack(&sizes, zoom, 900.0, 700.0, 99_999.0),
                2,
                "failed at zoom={zoom}"
            );
        }
    }

    #[test]
    fn hundred_plus_page_mixed_sizes_across_50_to_300_zoom() {
        // 120 pages alternating Portrait Letter, Landscape, Tall Legal, and ending with a short receipt
        let mut sizes = Vec::with_capacity(120);
        for i in 0..119 {
            match i % 3 {
                0 => sizes.push((612.0, 792.0)),  // Portrait Letter
                1 => sizes.push((792.0, 612.0)),  // Landscape
                _ => sizes.push((612.0, 1008.0)), // Tall Legal
            }
        }
        sizes.push((612.0, 210.0)); // Short page 120

        for zoom in [0.5, 0.75, 1.0, 1.5, 2.0, 3.0] {
            // Top -> page 1
            assert_eq!(simulate_stack(&sizes, zoom, 1000.0, 720.0, 0.0), 1);
            // Very bottom -> page 120 (short last page!)
            assert_eq!(simulate_stack(&sizes, zoom, 1000.0, 720.0, 9_999_999.0), 120);

            // Center viewport on page 60 (0-based 59) -> must report page 60
            let gap = 10.0 * zoom;
            let mut y = 12.0 * zoom;
            for &( _, h) in &sizes[..59] {
                y += h * zoom + gap;
            }
            let p60_h = sizes[59].1 * zoom;
            let scroll_to_60 = (y + p60_h * 0.5 - 360.0).max(0.0);
            assert_eq!(
                simulate_stack(&sizes, zoom, 1000.0, 720.0, scroll_to_60),
                60,
                "expected page 60 at zoom={zoom}"
            );
        }
    }

    #[test]
    fn fit_scale_respects_rotation_and_bounds() {
        // Portrait 612x792 rotated 90 deg becomes 792x612
        let w_unrot = compute_fit_scale(PdfZoomMode::FitWidth, 612.0, 792.0, 0, 828.0, 700.0, 1.0);
        let w_rot90 = compute_fit_scale(PdfZoomMode::FitWidth, 612.0, 792.0, 90, 828.0, 700.0, 1.0);
        assert!((w_unrot - (800.0 / 612.0)).abs() < 0.001);
        assert!((w_rot90 - (800.0 / 792.0)).abs() < 0.001);
        // Clamped to 50%..300%
        assert_eq!(
            compute_fit_scale(PdfZoomMode::FitWidth, 2000.0, 2000.0, 0, 500.0, 500.0, 1.0),
            0.5
        );
        assert_eq!(
            compute_fit_scale(PdfZoomMode::FitWidth, 100.0, 100.0, 0, 2000.0, 2000.0, 1.0),
            3.0
        );
    }

    #[test]
    fn real_pdfkit_documents_1_2_and_120_mixed_pages_inspect_and_rotate() {
        unsafe {
            let doc_cls = AnyClass::get(c"PDFDocument").expect("PDFDocument");
            let page_cls = AnyClass::get(c"PDFPage").expect("PDFPage");

            let build_pdf = |sizes: &[(f64, f64)], name: &str| -> PathBuf {
                let doc: *mut AnyObject = msg_send![doc_cls, new];
                for (i, &(w, h)) in sizes.iter().enumerate() {
                    let page: *mut AnyObject = msg_send![page_cls, new];
                    let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(w, h));
                    // kPDFDisplayBoxMediaBox = 0, kPDFDisplayBoxCropBox = 1
                    let _: () = msg_send![page, setBounds: rect, forBox: 0isize];
                    let _: () = msg_send![page, setBounds: rect, forBox: 1isize];
                    let _: () = msg_send![doc, insertPage: page, atIndex: i];
                    let _: () = msg_send![page, release];
                }
                let out = std::env::temp_dir().join(format!(
                    "navigator_pdf_test_{}_{name}.pdf",
                    std::process::id()
                ));
                let ns_out = NSString::from_str(&out.to_string_lossy());
                let ns_url = NSURL::fileURLWithPath(&ns_out);
                let ok: Bool = msg_send![doc, writeToURL: &*ns_url];
                assert!(ok.as_bool(), "write {name}");
                let _: () = msg_send![doc, release];
                out
            };

            let p1 = build_pdf(&[(612.0, 792.0)], "one");
            let p2 = build_pdf(&[(612.0, 1008.0), (612.0, 220.0)], "two_mixed");
            let mixed_120: Vec<(f64, f64)> = (0..120)
                .map(|i| match i % 4 {
                    0 => (612.0, 792.0),
                    1 => (792.0, 612.0),
                    2 => (612.0, 1008.0),
                    _ => (420.0, 260.0),
                })
                .collect();
            let p120 = build_pdf(&mixed_120, "mixed_120");

            assert_eq!(super::super::pdf_tools::inspect_pdf_file_native(&p1).unwrap().page_count, 1);
            assert_eq!(super::super::pdf_tools::inspect_pdf_file_native(&p2).unwrap().page_count, 2);
            assert_eq!(super::super::pdf_tools::inspect_pdf_file_native(&p120).unwrap().page_count, 120);

            // Rotate p2 90° and verify page count preserved
            let p2_rot = std::env::temp_dir().join(format!(
                "navigator_pdf_test_{}_two_rot.pdf",
                std::process::id()
            ));
            super::super::pdf_tools::rotate_pdf_pages_native(&p2, &p2_rot, None, 90).unwrap();
            assert_eq!(
                super::super::pdf_tools::inspect_pdf_file_native(&p2_rot)
                    .unwrap()
                    .page_count,
                2
            );

            for p in [p1, p2, p2_rot, p120] {
                let _ = std::fs::remove_file(p);
            }
        }
    }
}
