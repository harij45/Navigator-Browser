use super::WK_LABELS;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
use objc2::{msg_send, sel, ClassType};
use objc2_foundation::{NSString, NSURL};
use objc2_web_kit::WKWebView;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

type FileDropCb = Arc<dyn Fn(Option<String>, Vec<PathBuf>) + Send + Sync>;

static FILE_DROP_CB: Mutex<Option<FileDropCb>> = Mutex::new(None);

#[derive(Clone, Copy)]
struct DragSuperImps {
    entered: usize,
    updated: usize,
    perform: usize,
}

static HOOKED_DRAG_CLASSES: OnceLock<Mutex<HashMap<usize, DragSuperImps>>> = OnceLock::new();

pub fn register_file_drop_callback<F>(cb: F)
where
    F: Fn(Option<String>, Vec<PathBuf>) + Send + Sync + 'static,
{
    *FILE_DROP_CB.lock().unwrap() = Some(Arc::new(cb));
}

fn is_supported_drop_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    matches!(
        ext.as_str(),
        "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "svg"
            | "bmp"
            | "ico"
            | "avif"
            | "tif"
            | "tiff"
            | "heic"
            | "heif"
            | "jfif"
            | "pdf"
    )
}

unsafe fn extract_supported_dropped_files(dragging_info: *mut AnyObject) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if dragging_info.is_null() {
        return out;
    }
    let pb: *mut AnyObject = msg_send![dragging_info, draggingPasteboard];
    if pb.is_null() {
        return out;
    }
    let items: *mut AnyObject = msg_send![pb, pasteboardItems];
    if items.is_null() {
        return out;
    }
    let count: usize = msg_send![items, count];
    if count == 0 {
        return out;
    }
    let file_url_type = NSString::from_str("public.file-url");
    for i in 0..count {
        let item: *mut AnyObject = msg_send![items, objectAtIndex: i];
        if item.is_null() {
            continue;
        }
        let url_str: Option<Retained<NSString>> =
            msg_send![item, stringForType: &*file_url_type];
        let Some(url_ns) = url_str else {
            continue;
        };
        let Some(ns_url) = NSURL::URLWithString(&url_ns) else {
            continue;
        };
        // Resolve macOS Finder file-reference URLs (file:///.file/id=...) to real paths.
        let resolved: Option<Retained<NSURL>> = msg_send![&*ns_url, filePathURL];
        let final_url = resolved.unwrap_or(ns_url);
        let Some(path_ns) = final_url.path() else {
            continue;
        };
        let path = PathBuf::from(path_ns.to_string());
        if is_supported_drop_file(&path) && !out.contains(&path) {
            out.push(path);
        }
    }
    out
}

unsafe extern "C-unwind" fn wb_dragging_entered(
    this: *mut AnyObject,
    cmd: Sel,
    sender: *mut AnyObject,
) -> usize {
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if this.is_null() || sender.is_null() {
            return 0usize;
        }
        if !extract_supported_dropped_files(sender).is_empty() {
            // NSDragOperationCopy = 1
            return 1usize;
        }
        let cls = objc2::ffi::object_getClass(this.cast());
        let super_imp = HOOKED_DRAG_CLASSES
            .get()
            .and_then(|m| m.lock().unwrap().get(&(cls as usize)).map(|s| s.entered))
            .unwrap_or(0);
        if super_imp != 0 {
            let f: unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize =
                std::mem::transmute(super_imp);
            return f(this, cmd, sender);
        }
        0usize
    }));
    res.unwrap_or(0usize)
}

unsafe extern "C-unwind" fn wb_dragging_updated(
    this: *mut AnyObject,
    cmd: Sel,
    sender: *mut AnyObject,
) -> usize {
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if this.is_null() || sender.is_null() {
            return 0usize;
        }
        if !extract_supported_dropped_files(sender).is_empty() {
            // NSDragOperationCopy = 1
            return 1usize;
        }
        let cls = objc2::ffi::object_getClass(this.cast());
        let super_imp = HOOKED_DRAG_CLASSES
            .get()
            .and_then(|m| m.lock().unwrap().get(&(cls as usize)).map(|s| s.updated))
            .unwrap_or(0);
        if super_imp != 0 {
            let f: unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize =
                std::mem::transmute(super_imp);
            return f(this, cmd, sender);
        }
        0usize
    }));
    res.unwrap_or(0usize)
}

unsafe extern "C-unwind" fn wb_perform_drag_operation(
    this: *mut AnyObject,
    cmd: Sel,
    sender: *mut AnyObject,
) -> Bool {
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if this.is_null() || sender.is_null() {
            return Bool::NO;
        }
        let files = extract_supported_dropped_files(sender);
        if !files.is_empty() {
            let label = WK_LABELS
                .get()
                .and_then(|m| m.lock().unwrap().get(&(this as usize)).cloned());
            if let Some(cb) = FILE_DROP_CB.lock().unwrap().clone() {
                cb(label, files);
                return Bool::YES;
            }
        }
        let cls = objc2::ffi::object_getClass(this.cast());
        let super_imp = HOOKED_DRAG_CLASSES
            .get()
            .and_then(|m| m.lock().unwrap().get(&(cls as usize)).map(|s| s.perform))
            .unwrap_or(0);
        if super_imp != 0 {
            let f: unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> Bool =
                std::mem::transmute(super_imp);
            return f(this, cmd, sender);
        }
        Bool::NO
    }));
    res.unwrap_or(Bool::NO)
}

unsafe fn install_drag_method(
    cls: *const AnyClass,
    super_cls: *const AnyClass,
    sel_name: Sel,
    new_imp: Imp,
) -> usize {
    let super_method = objc2::ffi::class_getInstanceMethod(super_cls, sel_name);
    let super_addr = if !super_method.is_null() {
        objc2::ffi::method_getImplementation(super_method)
            .map(|f| f as usize)
            .unwrap_or(0)
    } else {
        0
    };
    let method = objc2::ffi::class_getInstanceMethod(cls.cast(), sel_name);
    let types = if !method.is_null() {
        objc2::ffi::method_getTypeEncoding(method)
    } else if !super_method.is_null() {
        objc2::ffi::method_getTypeEncoding(super_method)
    } else {
        std::ptr::null()
    };
    if types.is_null() {
        return super_addr;
    }
    let added = objc2::ffi::class_addMethod(
        cls as *mut AnyClass as *mut _,
        sel_name,
        new_imp,
        types,
    );
    if !added.as_bool() && !method.is_null() {
        let _ = objc2::ffi::method_setImplementation(method as *mut _, new_imp);
    }
    super_addr
}

pub unsafe fn install_drag_drop_hook_on_wk(wk: &WKWebView, label: &str) {
    let wk_ptr = wk as *const WKWebView as usize;
    WK_LABELS
        .get_or_init(|| Mutex::new(HashMap::new()))
        .lock()
        .unwrap()
        .insert(wk_ptr, label.to_string());

    let obj_ptr = (wk as *const WKWebView as *mut WKWebView).cast();
    let cls = objc2::ffi::object_getClass(obj_ptr);
    if cls.is_null() {
        return;
    }
    let cls_key = cls as usize;
    let hooked = HOOKED_DRAG_CLASSES.get_or_init(|| Mutex::new(HashMap::new()));
    if hooked.lock().unwrap().contains_key(&cls_key) {
        return;
    }
    let super_cls = objc2::ffi::class_getSuperclass(cls);
    if super_cls.is_null() {
        return;
    }

    let entered_imp: Imp = std::mem::transmute(
        wb_dragging_entered
            as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize,
    );
    let updated_imp: Imp = std::mem::transmute(
        wb_dragging_updated
            as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize,
    );
    let perform_imp: Imp = std::mem::transmute(
        wb_perform_drag_operation
            as unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> Bool,
    );

    let entered = install_drag_method(cls, super_cls, sel!(draggingEntered:), entered_imp);
    let updated = install_drag_method(cls, super_cls, sel!(draggingUpdated:), updated_imp);
    let perform = install_drag_method(cls, super_cls, sel!(performDragOperation:), perform_imp);

    hooked.lock().unwrap().insert(
        cls_key,
        DragSuperImps {
            entered,
            updated,
            perform,
        },
    );
}

pub fn install_webview_drag_drop_hook(webview: &tauri::Webview) {
    let label = webview.label().to_string();
    let _ = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        if !wk.is_null() {
            install_drag_drop_hook_on_wk(&*wk, &label);
        }
    });
}

pub fn load_file_url_native(webview: &tauri::Webview, path: &Path) {
    let file_path = path.to_path_buf();
    let _ = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const WKWebView;
        if wk.is_null() {
            return;
        }
        let file_ns = NSString::from_str(&file_path.to_string_lossy());
        let file_url = NSURL::fileURLWithPath_isDirectory(&file_ns, false);
        let dir_path = file_path.parent().unwrap_or(&file_path);
        let dir_ns = NSString::from_str(&dir_path.to_string_lossy());
        let dir_url = NSURL::fileURLWithPath_isDirectory(&dir_ns, true);
        let _ = (&*wk).loadFileURL_allowingReadAccessToURL(&file_url, &dir_url);
    });
}

objc2::define_class!(
    #[unsafe(super(objc2::runtime::NSObject))]
    #[name = "WbFileDragSource"]
    struct WbFileDragSource;

    impl WbFileDragSource {
        #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
        fn dragging_session_source_operation_mask(
            &self,
            _session: *mut AnyObject,
            _context: isize,
        ) -> usize {
            // NSDragOperationCopy = 1
            1
        }
    }
);

static FILE_DRAG_SOURCE: OnceLock<usize> = OnceLock::new();

pub fn start_file_drag_native(webview: &tauri::Webview, path: PathBuf) -> bool {
    if !path.exists() {
        return false;
    }
    let started = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let started_cb = started.clone();
    let ok = webview.with_webview(move |pv| unsafe {
        let wk = pv.inner() as *const AnyObject;
        if wk.is_null() {
            return;
        }
        let Some(ns_app_cls) = AnyClass::get(c"NSApplication") else {
            return;
        };
        let ns_app: *mut AnyObject = msg_send![ns_app_cls, sharedApplication];
        if ns_app.is_null() {
            return;
        }
        let event: *mut AnyObject = msg_send![ns_app, currentEvent];
        if event.is_null() {
            return;
        }
        let Some(drag_item_cls) = AnyClass::get(c"NSDraggingItem") else {
            return;
        };
        let Some(array_cls) = AnyClass::get(c"NSArray") else {
            return;
        };
        let file_ns = NSString::from_str(&path.to_string_lossy());
        let file_url = NSURL::fileURLWithPath_isDirectory(&file_ns, false);

        let alloc: *mut AnyObject = msg_send![drag_item_cls, alloc];
        let drag_item: *mut AnyObject = msg_send![alloc, initWithPasteboardWriter: &*file_url];
        if drag_item.is_null() {
            return;
        }

        let ws = objc2_app_kit::NSWorkspace::sharedWorkspace();
        let icon = ws.iconForFile(&file_ns);
        let win_pt: objc2_foundation::NSPoint = msg_send![event, locationInWindow];
        let view_pt: objc2_foundation::NSPoint =
            msg_send![wk, convertPoint: win_pt, fromView: std::ptr::null::<AnyObject>()];
        let frame = objc2_foundation::NSRect::new(
            objc2_foundation::NSPoint::new(view_pt.x - 20.0, view_pt.y - 20.0),
            objc2_foundation::NSSize::new(40.0, 40.0),
        );
        let _: () = msg_send![drag_item, setDraggingFrame: frame, contents: &*icon];

        let items: *mut AnyObject = msg_send![array_cls, arrayWithObject: drag_item];
        let source = *FILE_DRAG_SOURCE.get_or_init(|| {
            let source_alloc: *mut WbFileDragSource = msg_send![WbFileDragSource::class(), alloc];
            let s: *mut WbFileDragSource = msg_send![source_alloc, init];
            s as usize
        }) as *mut WbFileDragSource;
        if !source.is_null() {
            let _: *mut AnyObject = msg_send![
                wk,
                beginDraggingSessionWithItems: items,
                event: event,
                source: source
            ];
            started_cb.store(true, std::sync::atomic::Ordering::SeqCst);
        }
        let _: () = msg_send![drag_item, release];
    });
    ok.is_ok() && started.load(std::sync::atomic::Ordering::SeqCst)
}
