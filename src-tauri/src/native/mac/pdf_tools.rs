use base64::Engine;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{msg_send, sel};
use objc2_foundation::{NSData, NSPoint, NSRect, NSSize, NSString, NSURL};
use serde::Serialize;
use std::path::Path;

#[link(name = "PDFKit", kind = "framework")]
extern "C" {}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PdfOutlineNode {
    pub title: String,
    pub page: usize, // 1-based page number
    pub children: Vec<PdfOutlineNode>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PdfSearchMatch {
    pub page: usize, // 1-based page number
    pub snippet: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PdfDocumentSummary {
    pub title: String,
    pub author: String,
    pub page_count: usize,
    pub outline: Vec<PdfOutlineNode>,
}

unsafe fn nsstring_to_rust(ptr: *mut AnyObject) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let utf8: *const std::ffi::c_char = msg_send![ptr, UTF8String];
    if utf8.is_null() {
        return String::new();
    }
    std::ffi::CStr::from_ptr(utf8)
        .to_string_lossy()
        .into_owned()
}

unsafe fn load_pdf_document(path: &Path) -> Option<*mut AnyObject> {
    let doc_cls = AnyClass::get(c"PDFDocument")?;
    let path_str = path.to_string_lossy();
    let ns_path = NSString::from_str(&path_str);
    let ns_url = NSURL::fileURLWithPath(&ns_path);
    let doc: *mut AnyObject = msg_send![doc_cls, alloc];
    let doc: *mut AnyObject = msg_send![doc, initWithURL: &*ns_url];
    if doc.is_null() {
        None
    } else {
        Some(doc)
    }
}

unsafe fn extract_outline_node(
    doc: *mut AnyObject,
    node: *mut AnyObject,
    depth: usize,
) -> Option<PdfOutlineNode> {
    if node.is_null() || depth > 5 {
        return None;
    }
    let label_obj: *mut AnyObject = msg_send![node, label];
    let title = nsstring_to_rust(label_obj).trim().to_string();

    let mut page_num = 1usize;
    let dest: *mut AnyObject = msg_send![node, destination];
    if !dest.is_null() {
        let page: *mut AnyObject = msg_send![dest, page];
        if !page.is_null() {
            let idx: usize = msg_send![doc, indexForPage: page];
            if idx < 100_000 {
                page_num = idx + 1;
            }
        }
    }

    let child_count: usize = msg_send![node, numberOfChildren];
    let mut children = Vec::new();
    for i in 0..child_count.min(120) {
        let child: *mut AnyObject = msg_send![node, childAtIndex: i];
        if let Some(c) = extract_outline_node(doc, child, depth + 1) {
            children.push(c);
        }
    }

    if title.is_empty() && children.is_empty() {
        return None;
    }
    Some(PdfOutlineNode {
        title: if title.is_empty() {
            format!("Page {page_num}")
        } else {
            title
        },
        page: page_num,
        children,
    })
}

/// Inspect a PDF file using native macOS PDFKit and return metadata, page count, and outline.
pub fn inspect_pdf_file_native(path: &Path) -> Result<PdfDocumentSummary, String> {
    unsafe {
        let Some(doc) = load_pdf_document(path) else {
            return Err("Could not open PDF document.".to_string());
        };
        let page_count: usize = msg_send![doc, pageCount];

        let mut title = String::new();
        let mut author = String::new();
        let attrs: *mut AnyObject = msg_send![doc, documentAttributes];
        if !attrs.is_null() {
            let k_title = NSString::from_str("Title");
            let v_title: *mut AnyObject = msg_send![attrs, objectForKey: &*k_title];
            if !v_title.is_null() {
                title = nsstring_to_rust(v_title).trim().to_string();
            }
            let k_author = NSString::from_str("Author");
            let v_author: *mut AnyObject = msg_send![attrs, objectForKey: &*k_author];
            if !v_author.is_null() {
                author = nsstring_to_rust(v_author).trim().to_string();
            }
        }
        if title.is_empty() {
            title = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("PDF Document")
                .to_string();
        }

        let mut outline = Vec::new();
        let root: *mut AnyObject = msg_send![doc, outlineRoot];
        if !root.is_null() {
            let child_count: usize = msg_send![root, numberOfChildren];
            for i in 0..child_count.min(200) {
                let child: *mut AnyObject = msg_send![root, childAtIndex: i];
                if let Some(node) = extract_outline_node(doc, child, 0) {
                    outline.push(node);
                }
            }
        }

        let _: () = msg_send![doc, release];
        Ok(PdfDocumentSummary {
            title,
            author,
            page_count,
            outline,
        })
    }
}

/// Render crisp PNG thumbnails (`data:image/png;base64,...`) for a page range using PDFKit.
pub fn render_pdf_thumbnails_native(
    path: &Path,
    start_page: usize, // 1-based inclusive
    max_pages: usize,
    thumb_width: f64,
) -> Result<Vec<(usize, String)>, String> {
    unsafe {
        let Some(doc) = load_pdf_document(path) else {
            return Err("Could not open PDF document.".to_string());
        };
        let page_count: usize = msg_send![doc, pageCount];
        let start_idx = start_page.saturating_sub(1);
        let end_idx = (start_idx + max_pages.clamp(1, 30)).min(page_count);
        let bitmap_cls = AnyClass::get(c"NSBitmapImageRep");

        let mut out = Vec::new();
        for idx in start_idx..end_idx {
            let page: *mut AnyObject = msg_send![doc, pageAtIndex: idx];
            if page.is_null() {
                continue;
            }
            // kPDFDisplayBoxCropBox = 1
            let bounds: NSRect = msg_send![page, boundsForBox: 1isize];
            let aspect = if bounds.size.width > 1.0 && bounds.size.height > 1.0 {
                bounds.size.height / bounds.size.width
            } else {
                1.294
            };
            let w = thumb_width.clamp(80.0, 260.0);
            let h = (w * aspect).clamp(80.0, 360.0);
            let img: *mut AnyObject =
                msg_send![page, thumbnailOfSize: NSSize::new(w, h), forBox: 1isize];
            if img.is_null() {
                continue;
            }
            let tiff_data: *mut AnyObject = msg_send![img, TIFFRepresentation];
            if tiff_data.is_null() {
                continue;
            }
            if let Some(bm_cls) = bitmap_cls {
                let rep: *mut AnyObject = msg_send![bm_cls, imageRepWithData: tiff_data];
                if !rep.is_null() {
                    // NSBitmapImageFileTypePNG = 4
                    let png_data: *mut NSData = msg_send![
                        rep,
                        representationUsingType: 4usize,
                        properties: std::ptr::null::<AnyObject>()
                    ];
                    if !png_data.is_null() {
                        let bytes = (&*png_data).to_vec();
                        if !bytes.is_empty() {
                            let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
                            out.push((idx + 1, format!("data:image/png;base64,{b64}")));
                        }
                    }
                }
            }
        }
        let _: () = msg_send![doc, release];
        Ok(out)
    }
}

/// Full-text case-insensitive search inside a PDF using PDFKit.
pub fn search_pdf_text_native(
    path: &Path,
    query: &str,
    max_results: usize,
) -> Result<Vec<PdfSearchMatch>, String> {
    let q = query.trim();
    if q.is_empty() {
        return Ok(Vec::new());
    }
    unsafe {
        let Some(doc) = load_pdf_document(path) else {
            return Err("Could not open PDF document.".to_string());
        };
        let ns_q = NSString::from_str(q);
        // NSCaseInsensitiveSearch = 1
        let selections: *mut AnyObject = msg_send![doc, findString: &*ns_q, withOptions: 1usize];
        let mut results = Vec::new();
        if !selections.is_null() {
            let count: usize = msg_send![selections, count];
            for i in 0..count.min(max_results.clamp(1, 100)) {
                let sel_obj: *mut AnyObject = msg_send![selections, objectAtIndex: i];
                if sel_obj.is_null() {
                    continue;
                }
                let pages: *mut AnyObject = msg_send![sel_obj, pages];
                let page_num = if !pages.is_null() {
                    let pcount: usize = msg_send![pages, count];
                    if pcount > 0 {
                        let first_page: *mut AnyObject = msg_send![pages, objectAtIndex: 0usize];
                        let idx: usize = msg_send![doc, indexForPage: first_page];
                        idx + 1
                    } else {
                        1
                    }
                } else {
                    1
                };
                // Extend selection slightly for context snippet
                let copy_sel: *mut AnyObject = msg_send![sel_obj, copy];
                let snippet = if !copy_sel.is_null() {
                    let _: () = msg_send![copy_sel, extendSelectionAtStart: 24isize];
                    let _: () = msg_send![copy_sel, extendSelectionAtEnd: 40isize];
                    let s_obj: *mut AnyObject = msg_send![copy_sel, string];
                    let text = nsstring_to_rust(s_obj)
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                    let _: () = msg_send![copy_sel, release];
                    text
                } else {
                    q.to_string()
                };
                results.push(PdfSearchMatch {
                    page: page_num,
                    snippet: if snippet.is_empty() {
                        q.to_string()
                    } else {
                        snippet
                    },
                });
            }
        }
        let _: () = msg_send![doc, release];
        Ok(results)
    }
}

/// Rotate either a single 1-based page or all pages (`page == None`) by `delta_deg` (90 / -90)
/// and write the updated PDF to `output_path`.
pub fn rotate_pdf_pages_native(
    input_path: &Path,
    output_path: &Path,
    page_1based: Option<usize>,
    delta_deg: i32,
) -> Result<(), String> {
    unsafe {
        let Some(doc) = load_pdf_document(input_path) else {
            return Err("Could not open PDF document.".to_string());
        };
        let page_count: usize = msg_send![doc, pageCount];
        let range = match page_1based {
            Some(p) if p >= 1 && p <= page_count => (p - 1)..p,
            _ => 0..page_count,
        };
        for idx in range {
            let page: *mut AnyObject = msg_send![doc, pageAtIndex: idx];
            if page.is_null() {
                continue;
            }
            let cur: isize = msg_send![page, rotation];
            let next = ((cur as i32 + delta_deg).rem_euclid(360)) as isize;
            let _: () = msg_send![page, setRotation: next];
        }
        let out_str = output_path.to_string_lossy();
        let ns_out = NSString::from_str(&out_str);
        let ns_url = NSURL::fileURLWithPath(&ns_out);
        let ok: Bool = msg_send![doc, writeToURL: &*ns_url];
        let _: () = msg_send![doc, release];
        if ok.as_bool() {
            Ok(())
        } else {
            Err("Failed to save rotated PDF.".to_string())
        }
    }
}

/// Highlight all occurrences of `phrase` on `page_1based` (or across the document if `None`)
/// with native `PDFAnnotation` highlights and write the annotated PDF to `output_path`.
pub fn highlight_pdf_text_native(
    input_path: &Path,
    output_path: &Path,
    phrase: &str,
    color_name: &str,
    page_1based: Option<usize>,
) -> Result<usize, String> {
    let q = phrase.trim();
    if q.is_empty() {
        return Err("Enter text to highlight.".to_string());
    }
    unsafe {
        let Some(doc) = load_pdf_document(input_path) else {
            return Err("Could not open PDF document.".to_string());
        };
        let Some(ann_cls) = AnyClass::get(c"PDFAnnotation") else {
            let _: () = msg_send![doc, release];
            return Err("PDFKit annotation class unavailable.".to_string());
        };
        let (r, g, b, a) = match color_name {
            "pink" | "coral" => (0.95_f64, 0.45_f64, 0.52_f64, 0.42_f64),
            "green" | "mint" => (0.28_f64, 0.82_f64, 0.54_f64, 0.38_f64),
            "blue" | "sky" => (0.36_f64, 0.68_f64, 0.98_f64, 0.38_f64),
            _ => (0.99_f64, 0.86_f64, 0.24_f64, 0.46_f64), // warm yellow default
        };
        let ns_color = objc2_app_kit::NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, a);
        let subtype = NSString::from_str("Highlight");

        let ns_q = NSString::from_str(q);
        let selections: *mut AnyObject = msg_send![doc, findString: &*ns_q, withOptions: 1usize];
        let mut added = 0usize;

        if !selections.is_null() {
            let count: usize = msg_send![selections, count];
            for i in 0..count.min(200) {
                let sel_obj: *mut AnyObject = msg_send![selections, objectAtIndex: i];
                if sel_obj.is_null() {
                    continue;
                }
                let lines: *mut AnyObject = msg_send![sel_obj, selectionsByLine];
                if lines.is_null() {
                    continue;
                }
                let lcount: usize = msg_send![lines, count];
                for li in 0..lcount {
                    let line_sel: *mut AnyObject = msg_send![lines, objectAtIndex: li];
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
                    if let Some(target_p) = page_1based {
                        let idx: usize = msg_send![doc, indexForPage: page];
                        if idx + 1 != target_p {
                            continue;
                        }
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
            }
        }

        if added == 0 {
            let _: () = msg_send![doc, release];
            return Ok(0);
        }

        let out_str = output_path.to_string_lossy();
        let ns_out = NSString::from_str(&out_str);
        let ns_url = NSURL::fileURLWithPath(&ns_out);
        let ok: Bool = msg_send![doc, writeToURL: &*ns_url];
        let _: () = msg_send![doc, release];
        if ok.as_bool() {
            Ok(added)
        } else {
            Err("Failed to save highlighted PDF.".to_string())
        }
    }
}

/// Add a sticky text note annotation at the top-right corner of `page_1based` and save.
pub fn add_pdf_note_native(
    input_path: &Path,
    output_path: &Path,
    page_1based: usize,
    note_text: &str,
) -> Result<(), String> {
    let text = note_text.trim();
    if text.is_empty() {
        return Err("Enter note text.".to_string());
    }
    unsafe {
        let Some(doc) = load_pdf_document(input_path) else {
            return Err("Could not open PDF document.".to_string());
        };
        let page_count: usize = msg_send![doc, pageCount];
        if page_1based == 0 || page_1based > page_count {
            let _: () = msg_send![doc, release];
            return Err("Page number out of range.".to_string());
        }
        let Some(ann_cls) = AnyClass::get(c"PDFAnnotation") else {
            let _: () = msg_send![doc, release];
            return Err("PDFKit annotation class unavailable.".to_string());
        };
        let page: *mut AnyObject = msg_send![doc, pageAtIndex: page_1based - 1];
        if page.is_null() {
            let _: () = msg_send![doc, release];
            return Err("PDF page unavailable.".to_string());
        }
        let bounds: NSRect = msg_send![page, boundsForBox: 1isize];
        let note_rect = NSRect::new(
            NSPoint::new(
                (bounds.origin.x + bounds.size.width - 42.0).max(bounds.origin.x + 12.0),
                (bounds.origin.y + bounds.size.height - 42.0).max(bounds.origin.y + 12.0),
            ),
            NSSize::new(24.0, 24.0),
        );
        let subtype = NSString::from_str("Text");
        let ann: *mut AnyObject = msg_send![ann_cls, alloc];
        let ann: *mut AnyObject = msg_send![
            ann,
            initWithBounds: note_rect,
            forType: &*subtype,
            withProperties: std::ptr::null::<AnyObject>()
        ];
        if !ann.is_null() {
            let ns_contents = NSString::from_str(text);
            let ns_color =
                objc2_app_kit::NSColor::colorWithSRGBRed_green_blue_alpha(0.99, 0.84, 0.24, 1.0);
            let _: () = msg_send![ann, setContents: &*ns_contents];
            let _: () = msg_send![ann, setColor: &*ns_color];
            let can_icon: bool = msg_send![ann, respondsToSelector: sel!(setIconType:)];
            if can_icon {
                // kPDFTextAnnotationIconNote = 2
                let _: () = msg_send![ann, setIconType: 2isize];
            }
            let _: () = msg_send![page, addAnnotation: ann];
            let _: () = msg_send![ann, release];
        }

        let out_str = output_path.to_string_lossy();
        let ns_out = NSString::from_str(&out_str);
        let ns_url = NSURL::fileURLWithPath(&ns_out);
        let ok: Bool = msg_send![doc, writeToURL: &*ns_url];
        let _: () = msg_send![doc, release];
        if ok.as_bool() {
            Ok(())
        } else {
            Err("Failed to save PDF note.".to_string())
        }
    }
}


/// Scroll a WKWebView displaying a PDF directly to `page_1based` (out of `total_pages`).
/// Checks for an embedded `PDFView` first, then falls back to scrolling the PDF `NSScrollView`
/// proportionally, and finally falls back to `#page=N` hash navigation.
pub fn scroll_pdf_webview_to_page_native(
    webview: &tauri::Webview,
    page_1based: usize,
    total_pages: usize,
) {
    let target_idx = page_1based.saturating_sub(1);
    let total = total_pages.max(1);
    let _ = webview.with_webview(move |pv| unsafe {
        let root = pv.inner() as *mut AnyObject;
        if root.is_null() {
            return;
        }
        unsafe fn try_scroll_pdf_view(view: *mut AnyObject, target_idx: usize, depth: usize) -> bool {
            if view.is_null() || depth > 7 {
                return false;
            }
            let has_doc: bool = msg_send![view, respondsToSelector: sel!(document)];
            let has_goto: bool = msg_send![view, respondsToSelector: sel!(goToPage:)];
            if has_doc && has_goto {
                let doc: *mut AnyObject = msg_send![view, document];
                if !doc.is_null() {
                    let count: usize = msg_send![doc, pageCount];
                    if count > 0 {
                        let clamped = target_idx.min(count - 1);
                        let page: *mut AnyObject = msg_send![doc, pageAtIndex: clamped];
                        if !page.is_null() {
                            let _: () = msg_send![view, goToPage: page];
                            return true;
                        }
                    }
                }
            }
            let subviews: *mut AnyObject = msg_send![view, subviews];
            if !subviews.is_null() {
                let n: usize = msg_send![subviews, count];
                for i in 0..n {
                    let child: *mut AnyObject = msg_send![subviews, objectAtIndex: i];
                    if try_scroll_pdf_view(child, target_idx, depth + 1) {
                        return true;
                    }
                }
            }
            false
        }

        unsafe fn try_scroll_ns_scrollview(
            view: *mut AnyObject,
            target_idx: usize,
            total: usize,
            depth: usize,
        ) -> bool {
            if view.is_null() || depth > 7 {
                return false;
            }
            let has_doc_view: bool = msg_send![view, respondsToSelector: sel!(documentView)];
            let has_content_view: bool = msg_send![view, respondsToSelector: sel!(contentView)];
            if has_doc_view && has_content_view {
                let doc_view: *mut AnyObject = msg_send![view, documentView];
                let content_view: *mut AnyObject = msg_send![view, contentView];
                if !doc_view.is_null() && !content_view.is_null() {
                    let doc_frame: NSRect = msg_send![doc_view, frame];
                    let clip_bounds: NSRect = msg_send![content_view, bounds];
                    if doc_frame.size.height > clip_bounds.size.height + 20.0 {
                        let ratio = (target_idx as f64) / (total as f64);
                        let flipped: bool = msg_send![doc_view, isFlipped];
                        let max_y = (doc_frame.size.height - clip_bounds.size.height).max(0.0);
                        let y = if flipped {
                            (doc_frame.size.height * ratio).clamp(0.0, max_y)
                        } else {
                            (max_y - doc_frame.size.height * ratio).clamp(0.0, max_y)
                        };
                        let _: () = msg_send![content_view, scrollToPoint: NSPoint::new(0.0, y)];
                        let _: () = msg_send![view, reflectScrolledClipView: content_view];
                        return true;
                    }
                }
            }
            let subviews: *mut AnyObject = msg_send![view, subviews];
            if !subviews.is_null() {
                let n: usize = msg_send![subviews, count];
                for i in 0..n {
                    let child: *mut AnyObject = msg_send![subviews, objectAtIndex: i];
                    if try_scroll_ns_scrollview(child, target_idx, total, depth + 1) {
                        return true;
                    }
                }
            }
            false
        }

        if !try_scroll_pdf_view(root, target_idx, 0) {
            let _ = try_scroll_ns_scrollview(root, target_idx, total, 0);
        }
    });
}


/// Remove `Highlight` annotations matching `phrase` (or all highlights on `page_1based` / document
/// when `phrase` is `None` or empty) and write the updated PDF to `output_path`.
pub fn remove_pdf_highlights_native(
    input_path: &Path,
    output_path: &Path,
    phrase: Option<&str>,
    page_1based: Option<usize>,
) -> Result<usize, String> {
    let q = phrase.map(|s| s.trim()).filter(|s| !s.is_empty());
    unsafe {
        let Some(doc) = load_pdf_document(input_path) else {
            return Err("Could not open PDF document.".to_string());
        };
        let page_count: usize = msg_send![doc, pageCount];

        // If a phrase is provided, collect its bounding rects per 0-based page index.
        let mut target_rects: std::collections::HashMap<usize, Vec<NSRect>> =
            std::collections::HashMap::new();
        if let Some(needle) = q {
            let ns_q = NSString::from_str(needle);
            let selections: *mut AnyObject =
                msg_send![doc, findString: &*ns_q, withOptions: 1usize];
            if !selections.is_null() {
                let count: usize = msg_send![selections, count];
                for i in 0..count.min(200) {
                    let sel_obj: *mut AnyObject = msg_send![selections, objectAtIndex: i];
                    if sel_obj.is_null() {
                        continue;
                    }
                    let lines: *mut AnyObject = msg_send![sel_obj, selectionsByLine];
                    if lines.is_null() {
                        continue;
                    }
                    let lcount: usize = msg_send![lines, count];
                    for li in 0..lcount {
                        let line_sel: *mut AnyObject = msg_send![lines, objectAtIndex: li];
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
                        let idx: usize = msg_send![doc, indexForPage: page];
                        if let Some(tp) = page_1based {
                            if idx + 1 != tp {
                                continue;
                            }
                        }
                        let rect: NSRect = msg_send![line_sel, boundsForPage: page];
                        if rect.size.width >= 1.0 && rect.size.height >= 1.0 {
                            target_rects.entry(idx).or_default().push(rect);
                        }
                    }
                }
            }
        }

        fn rects_overlap(a: NSRect, b: NSRect) -> bool {
            let ax1 = a.origin.x - 2.0;
            let ay1 = a.origin.y - 2.0;
            let ax2 = a.origin.x + a.size.width + 2.0;
            let ay2 = a.origin.y + a.size.height + 2.0;
            let bx1 = b.origin.x;
            let by1 = b.origin.y;
            let bx2 = b.origin.x + b.size.width;
            let by2 = b.origin.y + b.size.height;
            ax1 <= bx2 && ax2 >= bx1 && ay1 <= by2 && ay2 >= by1
        }

        let range = match page_1based {
            Some(p) if p >= 1 && p <= page_count => (p - 1)..p,
            _ => 0..page_count,
        };
        let mut removed = 0usize;
        for idx in range {
            if q.is_some() && !target_rects.contains_key(&idx) {
                continue;
            }
            let page: *mut AnyObject = msg_send![doc, pageAtIndex: idx];
            if page.is_null() {
                continue;
            }
            let anns: *mut AnyObject = msg_send![page, annotations];
            if anns.is_null() {
                continue;
            }
            let count: usize = msg_send![anns, count];
            let mut to_remove: Vec<*mut AnyObject> = Vec::new();
            for i in 0..count {
                let ann: *mut AnyObject = msg_send![anns, objectAtIndex: i];
                if ann.is_null() {
                    continue;
                }
                let kind_obj: *mut AnyObject = msg_send![ann, type];
                let kind = nsstring_to_rust(kind_obj);
                if kind != "Highlight" {
                    continue;
                }
                if let Some(rects) = target_rects.get(&idx) {
                    let ann_bounds: NSRect = msg_send![ann, bounds];
                    if rects.iter().any(|r| rects_overlap(ann_bounds, *r)) {
                        to_remove.push(ann);
                    }
                } else {
                    to_remove.push(ann);
                }
            }
            for ann in to_remove {
                let _: () = msg_send![page, removeAnnotation: ann];
                removed += 1;
            }
        }

        if removed == 0 {
            let _: () = msg_send![doc, release];
            return Ok(0);
        }

        let out_str = output_path.to_string_lossy();
        let ns_out = NSString::from_str(&out_str);
        let ns_url = NSURL::fileURLWithPath(&ns_out);
        let ok: Bool = msg_send![doc, writeToURL: &*ns_url];
        let _: () = msg_send![doc, release];
        if ok.as_bool() {
            Ok(removed)
        } else {
            Err("Failed to save updated PDF.".to_string())
        }
    }
}

/// Native WebKit `-[WKWebView findString:withConfiguration:completionHandler:]` (macOS 11+).
/// Works directly on native PDF views rendered inside WKWebView: highlights the matched word/letter
/// temporarily (non-destructive) and scrolls straight to its exact location.
pub fn find_in_pdf_webview_native(
    webview: &tauri::Webview,
    query: String,
    backwards: bool,
) -> tokio::sync::oneshot::Receiver<bool> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = std::sync::Arc::new(std::sync::Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let scheduled = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *mut AnyObject;
        if wk.is_null() {
            if let Some(s) = tx_cell.lock().unwrap().take() {
                let _ = s.send(false);
            }
            return;
        }
        let supports_find: bool =
            msg_send![wk, respondsToSelector: sel!(findString:withConfiguration:completionHandler:)];
        let cfg_cls = AnyClass::get(c"WKFindConfiguration");
        if !supports_find || cfg_cls.is_none() {
            if let Some(s) = tx_cell.lock().unwrap().take() {
                let _ = s.send(false);
            }
            return;
        }
        let cfg: *mut AnyObject = msg_send![cfg_cls.unwrap(), new];
        if !cfg.is_null() {
            let _: () = msg_send![cfg, setBackwards: Bool::new(backwards)];
            let _: () = msg_send![cfg, setCaseSensitive: Bool::new(false)];
            let _: () = msg_send![cfg, setWraps: Bool::new(true)];
        }
        let ns_q = NSString::from_str(&query);
        let tx_cb = tx_cell.clone();
        let handler = block2::RcBlock::new(move |res: *mut AnyObject| {
            let found = if !res.is_null() {
                let b: Bool = msg_send![res, matchFound];
                b.as_bool()
            } else {
                false
            };
            if let Some(s) = tx_cb.lock().unwrap().take() {
                let _ = s.send(found);
            }
        });
        let _: () = msg_send![
            wk,
            findString: &*ns_q,
            withConfiguration: cfg,
            completionHandler: &*handler
        ];
        if !cfg.is_null() {
            let _: () = msg_send![cfg, release];
        }
    });
    if scheduled.is_err() {
        if let Some(s) = tx_fallback.lock().unwrap().take() {
            let _ = s.send(false);
        }
    }
    rx
}

/// Read the currently visible 1-based page number from a WKWebView displaying a PDF.
/// Prefers `PDFView.currentPage` when available, otherwise inspects the tallest `NSScrollView`
/// inside the webview hierarchy to derive the live page from the scroll offset.
pub fn read_pdf_webview_current_page_native(
    webview: &tauri::Webview,
    total_pages: usize,
) -> tokio::sync::oneshot::Receiver<Option<usize>> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    let tx_cell = std::sync::Arc::new(std::sync::Mutex::new(Some(tx)));
    let tx_fallback = tx_cell.clone();
    let total = total_pages.max(1);
    let scheduled = webview.with_webview(move |pv| unsafe {
        let root = pv.inner() as *mut AnyObject;
        let mut page_out: Option<usize> = None;
        if !root.is_null() {
            unsafe fn find_pdf_view_page(view: *mut AnyObject, depth: usize) -> Option<usize> {
                if view.is_null() || depth > 7 {
                    return None;
                }
                let has_cur: bool = msg_send![view, respondsToSelector: sel!(currentPage)];
                let has_doc: bool = msg_send![view, respondsToSelector: sel!(document)];
                if has_cur && has_doc {
                    if let Some((page, _)) =
                        super::pdf_view::compute_page_from_pdf_view_on_main(view)
                    {
                        return Some(page);
                    }
                }
                let subviews: *mut AnyObject = msg_send![view, subviews];
                if !subviews.is_null() {
                    let n: usize = msg_send![subviews, count];
                    for i in 0..n {
                        let child: *mut AnyObject = msg_send![subviews, objectAtIndex: i];
                        if let Some(p) = find_pdf_view_page(child, depth + 1) {
                            return Some(p);
                        }
                    }
                }
                None
            }

            unsafe fn find_best_scrollview(
                view: *mut AnyObject,
                depth: usize,
                best: &mut Option<(f64, usize)>,
                total: usize,
            ) {
                if view.is_null() || depth > 7 {
                    return;
                }
                let has_doc_view: bool = msg_send![view, respondsToSelector: sel!(documentView)];
                let has_content_view: bool = msg_send![view, respondsToSelector: sel!(contentView)];
                if has_doc_view && has_content_view {
                    let doc_view: *mut AnyObject = msg_send![view, documentView];
                    let content_view: *mut AnyObject = msg_send![view, contentView];
                    if !doc_view.is_null() && !content_view.is_null() {
                        let doc_frame: NSRect = msg_send![doc_view, frame];
                        let clip_bounds: NSRect = msg_send![content_view, bounds];
                        let doc_h = doc_frame.size.height;
                        if doc_h > clip_bounds.size.height + 2.0 && doc_h > 100.0 {
                            let flipped: bool = msg_send![doc_view, isFlipped];
                            let max_y = (doc_h - clip_bounds.size.height).max(0.0);
                            let dist_from_top = if flipped {
                                clip_bounds.origin.y
                            } else {
                                max_y - clip_bounds.origin.y
                            };
                            let dist_from_bottom = (max_y - dist_from_top).max(0.0);
                            let at_bottom = dist_from_bottom <= 2.5;
                            let page_h = doc_h / (total as f64);
                            let rects: Vec<(usize, f64, f64, f64, f64)> = (0..total)
                                .map(|i| {
                                    (
                                        i + 1,
                                        0.0,
                                        (i as f64) * page_h - dist_from_top,
                                        clip_bounds.size.width.max(100.0),
                                        page_h,
                                    )
                                })
                                .collect();
                            let page = super::pdf_view::compute_current_pdf_page(
                                &rects,
                                (
                                    0.0,
                                    0.0,
                                    clip_bounds.size.width.max(100.0),
                                    clip_bounds.size.height,
                                ),
                                at_bottom,
                                total,
                            );
                            if best.map(|(h, _)| doc_h > h).unwrap_or(true) {
                                *best = Some((doc_h, page));
                            }
                        }
                    }
                }
                let subviews: *mut AnyObject = msg_send![view, subviews];
                if !subviews.is_null() {
                    let n: usize = msg_send![subviews, count];
                    for i in 0..n {
                        let child: *mut AnyObject = msg_send![subviews, objectAtIndex: i];
                        find_best_scrollview(child, depth + 1, best, total);
                    }
                }
            }

            page_out = find_pdf_view_page(root, 0);
            if page_out.is_none() {
                let mut best: Option<(f64, usize)> = None;
                find_best_scrollview(root, 0, &mut best, total);
                page_out = best.map(|(_, p)| p);
            }
        }
        if let Some(s) = tx_cell.lock().unwrap().take() {
            let _ = s.send(page_out);
        }
    });
    if scheduled.is_err() {
        if let Some(s) = tx_fallback.lock().unwrap().take() {
            let _ = s.send(None);
        }
    }
    rx
}
